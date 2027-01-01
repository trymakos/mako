//! Platform-agnostic single-line text field: caret, keyboard & pointer selection, word motion,
//! and clipboard trait (zero Win32 dependencies, zero idle cost).

use std::cell::Cell;

use crate::canvas::Canvas;
use crate::color::with_alpha;
use crate::geom::RectF;
use crate::icons::{ToolbarIconAtlas, ToolbarIconKind, blit_toolbar_icon};
use crate::script;
use crate::text::{Edges, FontFace, TextEngine};
use crate::tokens::{CornerRadius, ThemeTokens, Typography};
use crate::widgets::state::{Key, Modifiers};

/// Where copied text goes and pasted text comes from.
pub trait Clipboard {
    fn text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: &str);
}

/// What a key or character did to the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldEvent {
    /// Not the field's: the app handles it (Enter, Escape, Tab, its own shortcuts).
    Ignored,
    /// The field's, with nothing to redraw (Left at the start, a copy).
    Kept,
    /// The caret or the selection moved.
    Moved,
    /// The text changed.
    Edited,
}

/// How a field's text is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldStyle {
    pub face: FontFace,
    pub size_px: f32,
    pub text: u32,
    pub placeholder: u32,
    pub selection: u32,
    pub caret: u32,
}

/// The text engine's inset of editable text from its rectangle, in pixels.
const TEXT_INSET: f32 = 4.0;

/// What each letter of a hidden text (a password) is drawn as.
const DOT: &str = "\u{2022}";

/// How fast the words come from under an end of the field while the pointer is held past it:
/// pixels a second for each pixel it is past, and the slowest and the fastest of it.
const PULL: f32 = 8.0;
const PULL_RANGE: (f32, f32) = (90.0, 2400.0);

/// Where a field's words were drawn the last time, which is where the pointer finds them.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// The room of the words.
    left: f32,
    width: f32,
    face: FontFace,
    size_px: f32,
    hidden: bool,
    /// How far they are scrolled: kept from one frame to the next, so that they stay still under
    /// the pointer.
    scroll: f32,
}

/// It is of the view and not of what is written: two fields that say the same are equal.
#[derive(Clone, Debug, Default)]
struct View(Cell<Option<Seen>>);

impl PartialEq for View {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for View {}

impl View {
    fn hidden(&self) -> bool {
        self.0.get().is_some_and(|seen| seen.hidden)
    }

    fn scroll(&self) -> f32 {
        self.0.get().map_or(0.0, |seen| seen.scroll)
    }
}

/// Words being chosen with the pointer, its button held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choosing {
    /// What the press itself chose, which stays chosen wherever the pointer goes.
    from: (usize, usize),
    by_word: bool,
    /// How far past the words in sight the pointer is, with more of them there: less than nothing
    /// on the left.
    past: f32,
}

impl Choosing {
    /// Whether words are coming from under an end of the field, a step at a time.
    pub fn pulls(&self) -> bool {
        self.past != 0.0
    }
}

/// The letter's edge nearest to `at`, of those in sight.
fn nearest(edges: &Edges, at: f32, seen: &Seen) -> usize {
    let sight = seen.scroll - 0.5..=seen.scroll + seen.width + 0.5;
    if let Some(end) = edges.past(at) {
        return end;
    }
    let stops = edges.stops().filter(|(_, edge)| sight.contains(edge));
    let near = stops.min_by(|a, b| (a.1 - at).abs().total_cmp(&(b.1 - at).abs()));
    near.map_or_else(|| edges.nearest(at), |(index, _)| index)
}

/// How many changes can be undone.
const UNDO_MOST: usize = 100;

/// What a field was before a change.
#[derive(Clone, Debug)]
struct Was {
    text: String,
    cursor: usize,
    anchor: usize,
}

/// Changes of a kind that go on one from the other are undone as one; a word is, as it is typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Typing,
    Erasing,
    /// By itself: a cut, a paste.
    Whole,
}

/// What Undo and Redo go back to. As the view, it is not of what is written.
#[derive(Clone, Debug, Default)]
struct Past {
    undo: Vec<Was>,
    redo: Vec<Was>,
    /// The last change, and where it left the caret: the next one like it goes on from there.
    last: Option<(Change, usize)>,
}

impl PartialEq for Past {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Past {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Space,
    Word,
    Other,
}

fn class_of(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Space
    } else if ch.is_alphanumeric() || ch == '_' || script::is_inside(ch) {
        CharClass::Word
    } else {
        CharClass::Other
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextField {
    text: String,
    cursor: usize,
    anchor: usize,
    max_chars: usize,
    view: View,
    past: Past,
}

impl TextField {
    pub fn new(text: &str, max_chars: usize) -> Self {
        let mut field = Self {
            max_chars,
            ..Self::default()
        };
        field.set_text(text);
        field
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// What is written is another thing from now on: there is nothing to undo in it.
    pub fn set_text(&mut self, text: &str) {
        self.put(text);
        self.past = Past::default();
    }

    /// Writes `text` in the place of all there is, which Undo brings back.
    pub fn rewrite(&mut self, text: &str) {
        let was = self.was();
        self.put(text);
        self.keep(was, Change::Whole);
    }

    fn put(&mut self, text: &str) {
        self.text = clean(text).collect();
        if self.max_chars > 0 {
            self.text = self.text.chars().take(self.max_chars).collect();
        }
        self.cursor = self.len();
        self.anchor = self.cursor;
    }

    fn was(&self) -> Was {
        Was { text: self.text.clone(), cursor: self.cursor, anchor: self.anchor }
    }

    /// The text changed: Undo brings back what it `was`. A hidden text is not kept anywhere.
    fn keep(&mut self, was: Was, change: Change) {
        if self.view.hidden() || was.text == self.text {
            return;
        }
        let goes_on = change != Change::Whole && was.cursor == was.anchor && self.past.last == Some((change, was.cursor));
        if !goes_on {
            self.past.undo.push(was);
            if self.past.undo.len() > UNDO_MOST {
                self.past.undo.remove(0);
            }
        }
        self.past.redo.clear();
        self.past.last = Some((change, self.cursor));
    }

    pub fn can_undo(&self) -> bool {
        !self.past.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.past.redo.is_empty()
    }

    /// Goes back one change. Whether there was one.
    pub fn undo(&mut self) -> bool {
        let Some(was) = self.past.undo.pop() else {
            return false;
        };
        let now = self.go_back_to(was);
        self.past.redo.push(now);
        true
    }

    /// Makes again the change last undone. Whether there was one.
    pub fn redo(&mut self) -> bool {
        let Some(was) = self.past.redo.pop() else {
            return false;
        };
        let now = self.go_back_to(was);
        self.past.undo.push(now);
        true
    }

    /// Returns what it was until now.
    fn go_back_to(&mut self, was: Was) -> Was {
        let now = self.was();
        (self.text, self.cursor, self.anchor) = (was.text, was.cursor, was.anchor);
        self.past.last = None;
        now
    }

    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.cursor != self.anchor)
            .then(|| (self.cursor.min(self.anchor), self.cursor.max(self.anchor)))
    }

    pub fn selected_text(&self) -> &str {
        self.selection().map_or("", |(from, to)| {
            &self.text[self.byte_at(from)..self.byte_at(to)]
        })
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.len();
    }

    pub fn select_range(&mut self, from: usize, to: usize) {
        let len = self.len();
        self.anchor = from.min(len);
        self.cursor = to.min(len);
    }

    fn byte_at(&self, index: usize) -> usize {
        self.text
            .char_indices()
            .nth(index)
            .map_or(self.text.len(), |(byte, _)| byte)
    }

    pub fn move_to(&mut self, index: usize, extend: bool) -> bool {
        let before = (self.cursor, self.anchor);
        self.cursor = index.min(self.len());
        if !extend {
            self.anchor = self.cursor;
        }
        (self.cursor, self.anchor) != before
    }

    fn word_before(&self, index: usize) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = index.min(chars.len());
        while i > 0 && class_of(chars[i - 1]) == CharClass::Space {
            i -= 1;
        }
        if i > 0 {
            let class = class_of(chars[i - 1]);
            while i > 0 && class_of(chars[i - 1]) == class {
                i -= 1;
            }
        }
        i
    }

    fn word_after(&self, index: usize) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = index.min(chars.len());
        while i < chars.len() && class_of(chars[i]) == CharClass::Space {
            i += 1;
        }
        if i < chars.len() {
            let class = class_of(chars[i]);
            while i < chars.len() && class_of(chars[i]) == class {
                i += 1;
            }
        }
        i
    }

    pub fn select_word(&mut self, index: usize) {
        (self.anchor, self.cursor) = self.word_around(index);
    }

    /// Where the word with the letter `index` begins and ends.
    fn word_around(&self, index: usize) -> (usize, usize) {
        let chars: Vec<char> = self.text.chars().collect();
        if chars.is_empty() {
            return (0, 0);
        }
        let at = index.min(chars.len() - 1);
        let class = class_of(chars[at]);
        let (mut from, mut to) = (at, at + 1);
        while from > 0 && class_of(chars[from - 1]) == class {
            from -= 1;
        }
        while to < chars.len() && class_of(chars[to]) == class {
            to += 1;
        }
        (from, to)
    }

    fn remove(&mut self, from: usize, to: usize) -> bool {
        if from >= to {
            return false;
        }
        let (start, end) = (self.byte_at(from), self.byte_at(to));
        self.text.replace_range(start..end, "");
        self.cursor = from;
        self.anchor = from;
        true
    }

    fn remove_selection(&mut self) -> bool {
        self.selection()
            .is_some_and(|(from, to)| self.remove(from, to))
    }

    pub fn insert(&mut self, text: &str) -> bool {
        let was = self.was();
        let changed = self.write(text);
        // A letter goes on from the one before it, up to the end of its word.
        let mut typed = text.chars();
        let letter = typed.next().filter(|_| typed.next().is_none());
        self.keep(was, if letter.is_some() { Change::Typing } else { Change::Whole });
        if letter.is_some_and(char::is_whitespace) {
            self.past.last = None;
        }
        changed
    }

    fn write(&mut self, text: &str) -> bool {
        let mut changed = self.remove_selection();
        let room = match self.max_chars {
            0 => usize::MAX,
            max => max.saturating_sub(self.len()),
        };
        let typed: String = clean(text).take(room).collect();
        if !typed.is_empty() {
            let at = self.byte_at(self.cursor);
            self.text.insert_str(at, &typed);
            self.cursor += typed.chars().count();
            self.anchor = self.cursor;
            changed = true;
        }
        changed
    }

    /// Takes out what is chosen, which Undo brings back.
    pub fn delete_selection(&mut self) -> bool {
        let was = self.was();
        let changed = self.remove_selection();
        self.keep(was, Change::Whole);
        changed
    }

    pub fn delete_back(&mut self, word: bool) -> bool {
        if self.selection().is_some() {
            return self.delete_selection();
        }
        let was = self.was();
        let from = if word {
            self.word_before(self.cursor)
        } else {
            self.cursor.saturating_sub(1)
        };
        let changed = self.remove(from, self.cursor);
        self.keep(was, if word { Change::Whole } else { Change::Erasing });
        changed
    }

    pub fn delete_forward(&mut self, word: bool) -> bool {
        if self.selection().is_some() {
            return self.delete_selection();
        }
        let was = self.was();
        let to = if word {
            self.word_after(self.cursor)
        } else {
            (self.cursor + 1).min(self.len())
        };
        let changed = self.remove(self.cursor, to);
        self.keep(was, if word { Change::Whole } else { Change::Erasing });
        changed
    }

    fn step(&mut self, forward: bool, extend: bool, word: bool) -> bool {
        if !extend && let Some((from, to)) = self.selection() {
            return self.move_to(if forward { to } else { from }, false);
        }
        let target = match (forward, word) {
            (true, true) => self.word_after(self.cursor),
            (true, false) => self.cursor + 1,
            (false, true) => self.word_before(self.cursor),
            (false, false) => self.cursor.saturating_sub(1),
        };
        self.move_to(target, extend)
    }

    /// Whether what follows is to the left: Left and Right go the way the words are read.
    fn goes_left(&self) -> bool {
        !self.view.hidden() && script::reads_from_right(&self.text)
    }

    /// Processes a platform-agnostic key press while focused.
    pub fn key(
        &mut self,
        key: Key,
        mods: Modifiers,
        clipboard: &mut dyn Clipboard,
    ) -> FieldEvent {
        if mods.alt {
            return FieldEvent::Ignored;
        }
        let moved = |moved: bool| {
            if moved {
                FieldEvent::Moved
            } else {
                FieldEvent::Kept
            }
        };
        let edited = |edited: bool| {
            if edited {
                FieldEvent::Edited
            } else {
                FieldEvent::Kept
            }
        };
        match key {
            Key::Left => moved(self.step(self.goes_left(), mods.shift, mods.ctrl)),
            Key::Right => moved(self.step(!self.goes_left(), mods.shift, mods.ctrl)),
            Key::Home => moved(self.move_to(0, mods.shift)),
            Key::End => moved(self.move_to(usize::MAX, mods.shift)),
            // With both, up to that end of it.
            Key::Backspace if mods.ctrl && mods.shift => edited(self.delete_to(0)),
            Key::Delete if mods.ctrl && mods.shift => edited(self.delete_to(usize::MAX)),
            Key::Backspace => edited(self.delete_back(mods.ctrl)),
            // Windows' older keys for the clipboard, which hands still know.
            Key::Delete if mods.shift => edited(self.cut(clipboard)),
            Key::Insert if mods.shift && !mods.ctrl => edited(self.paste(clipboard)),
            Key::Insert if mods.ctrl && !mods.shift => {
                self.copy(clipboard);
                FieldEvent::Kept
            }
            Key::Delete => edited(self.delete_forward(mods.ctrl)),
            Key::Z if mods.ctrl && !mods.shift => edited(self.undo()),
            Key::Z | Key::Y if mods.ctrl => edited(self.redo()),
            Key::A if mods.ctrl => {
                let before = (self.cursor, self.anchor);
                self.select_all();
                moved((self.cursor, self.anchor) != before)
            }
            Key::C if mods.ctrl => {
                self.copy(clipboard);
                FieldEvent::Kept
            }
            Key::X if mods.ctrl => edited(self.cut(clipboard)),
            Key::V if mods.ctrl => edited(self.paste(clipboard)),
            _ => FieldEvent::Ignored,
        }
    }

    pub fn copy(&self, clipboard: &mut dyn Clipboard) {
        if self.selection().is_some() {
            clipboard.set_text(self.selected_text());
        }
    }

    pub fn cut(&mut self, clipboard: &mut dyn Clipboard) -> bool {
        self.copy(clipboard);
        self.delete_selection()
    }

    pub fn paste(&mut self, clipboard: &mut dyn Clipboard) -> bool {
        let pasted = clipboard.text().unwrap_or_default();
        let was = self.was();
        let changed = self.write(&pasted);
        self.keep(was, Change::Whole);
        changed
    }

    /// Takes out what is between the caret and `end`, or only what is chosen.
    fn delete_to(&mut self, end: usize) -> bool {
        let was = self.was();
        if self.selection().is_none() {
            self.move_to(end, true);
        }
        let changed = self.remove_selection();
        self.keep(was, Change::Whole);
        changed
    }

    pub fn char(&mut self, ch: char) -> FieldEvent {
        if ch.is_control() {
            return FieldEvent::Ignored;
        }
        if self.insert(ch.encode_utf8(&mut [0; 4])) {
            FieldEvent::Edited
        } else {
            FieldEvent::Kept
        }
    }

    /// Where its letters are.
    fn edges(&self, engine: &mut TextEngine, face: FontFace, size_px: f32, hidden: bool) -> Edges {
        if hidden {
            return engine.letter_edges(&DOT.repeat(self.len()), face, size_px);
        }
        engine.letter_edges(&self.text, face, size_px)
    }

    /// The button went down at `x`, in the pixels the field was drawn in: the caret goes there, or
    /// with `extend` what is chosen goes up to there. Two `clicks` choose a word, and three all of
    /// it. What it holds is for [`Self::choose_at`]; nothing when the field was never drawn.
    pub fn press_at(&mut self, engine: &mut TextEngine, x: f32, clicks: u8, extend: bool) -> Option<Choosing> {
        let seen = self.view.0.get()?;
        let edges = self.edges(engine, seen.face, seen.size_px, seen.hidden);
        let at = seen.scroll + x - seen.left;
        match clicks {
            0 | 1 => _ = self.move_to(nearest(&edges, at, &seen), extend),
            2 => (self.anchor, self.cursor) = self.word_at(&edges, at, &seen),
            _ => self.select_all(),
        }
        let from = if clicks < 2 { (self.anchor, self.anchor) } else { (self.anchor, self.cursor) };
        Some(Choosing { from, by_word: clicks == 2, past: 0.0 })
    }

    /// The word under `at`. A hidden text is one: where its words end is nobody's business.
    fn word_at(&self, edges: &Edges, at: f32, seen: &Seen) -> (usize, usize) {
        if seen.hidden {
            return (0, self.len());
        }
        self.word_around(edges.letter_at(at))
    }

    /// The pointer is at `x` with the button held: what is chosen goes up to there. Whether that
    /// changed anything.
    pub fn choose_at(&mut self, engine: &mut TextEngine, x: f32, choosing: &mut Choosing) -> bool {
        let Some(seen) = self.view.0.get() else {
            return false;
        };
        let edges = self.edges(engine, seen.face, seen.size_px, seen.hidden);
        let most = edges.width() - seen.width;
        let within = x - seen.left;
        choosing.past = if within < 0.0 && seen.scroll > 0.0 {
            within
        } else if within > seen.width && seen.scroll < most {
            within - seen.width
        } else {
            0.0
        };
        self.choose_to(&edges, seen.scroll + within.clamp(0.0, seen.width), &seen, choosing)
    }

    fn choose_to(&mut self, edges: &Edges, at: f32, seen: &Seen, choosing: &Choosing) -> bool {
        let before = (self.anchor, self.cursor);
        let (first, last) = if choosing.by_word {
            self.word_at(edges, at, seen)
        } else {
            let index = nearest(edges, at, seen);
            (index, index)
        };
        let len = self.len();
        let from = (choosing.from.0.min(len), choosing.from.1.min(len));
        (self.anchor, self.cursor) = if first < from.0 { (from.1, first) } else { (from.0, last.max(from.1)) };
        (self.anchor, self.cursor) != before
    }

    /// `dt` seconds went by with the pointer held past an end of the field: more words come from
    /// under it, and are chosen. False, and no more of it, once the last of them is there.
    pub fn pull(&mut self, engine: &mut TextEngine, choosing: &mut Choosing, dt: f32) -> bool {
        let Some(mut seen) = self.view.0.get().filter(|_| choosing.pulls()) else {
            choosing.past = 0.0;
            return false;
        };
        let edges = self.edges(engine, seen.face, seen.size_px, seen.hidden);
        let most = (edges.width() - seen.width).max(0.0);
        let by = (choosing.past.abs() * PULL).clamp(PULL_RANGE.0, PULL_RANGE.1) * dt;
        let to = (seen.scroll + by.copysign(choosing.past)).clamp(0.0, most);
        let moved = to != seen.scroll;
        seen.scroll = to;
        self.view.0.set(Some(seen));
        let end = if choosing.past < 0.0 { to } else { to + seen.width };
        self.choose_to(&edges, end, &seen, choosing);
        if to <= 0.0 || to >= most {
            choosing.past = 0.0;
        }
        moved
    }

    /// Whether `x` is past the room of the words, where what clears the field is.
    pub fn is_past(&self, x: f32) -> bool {
        self.view.0.get().is_some_and(|seen| x > seen.left + seen.width + TEXT_INSET)
    }

    /// The letter's edge nearest to `x` of the window, for a field drawn in `rect`.
    pub fn index_at(
        &self,
        engine: &mut TextEngine,
        rect: RectF,
        x: f32,
        style: &FieldStyle,
    ) -> usize {
        let edges = self.edges(engine, style.face, style.size_px, false);
        edges.nearest(x - (rect.x + TEXT_INSET - self.view.scroll()))
    }

    pub fn draw(
        &self,
        engine: &mut TextEngine,
        canvas: &mut Canvas<'_>,
        rect: RectF,
        style: &FieldStyle,
        focused: bool,
        placeholder: &str,
    ) {
        self.draw_as(engine, canvas, rect, style, focused, placeholder, false);
    }

    /// [`Self::draw`] with a dot for each letter, for a password.
    pub fn draw_hidden(
        &self,
        engine: &mut TextEngine,
        canvas: &mut Canvas<'_>,
        rect: RectF,
        style: &FieldStyle,
        focused: bool,
    ) {
        self.draw_as(engine, canvas, rect, style, focused, "", true);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_as(
        &self,
        engine: &mut TextEngine,
        canvas: &mut Canvas<'_>,
        rect: RectF,
        style: &FieldStyle,
        focused: bool,
        placeholder: &str,
        hidden: bool,
    ) {
        let dots = hidden.then(|| DOT.repeat(self.len()));
        let text = dots.as_deref().unwrap_or(&self.text);
        let inner = RectF::new(
            rect.x + TEXT_INSET,
            rect.y,
            (rect.width - TEXT_INSET * 2.0).max(0.0),
            rect.height,
        );
        if self.text.is_empty() {
            engine.draw_text_in_rect(
                canvas,
                placeholder,
                inner,
                style.face,
                style.size_px,
                style.placeholder,
            );
        }
        let mut seen = Seen {
            left: inner.x,
            width: inner.width,
            face: style.face,
            size_px: style.size_px,
            hidden,
            scroll: 0.0,
        };
        if focused {
            let edges = engine.letter_edges(text, style.face, style.size_px);
            let caret = edges.caret(self.cursor);
            let most = (edges.width() - inner.width).max(0.0);
            // No further than it takes to see the caret.
            let scroll = self.view.scroll().max(caret - inner.width).min(caret).clamp(0.0, most);
            seen.scroll = scroll;
            engine.draw_editable_text(
                canvas,
                text,
                rect,
                style.face,
                style.size_px,
                style.text,
                self.selection(),
                style.selection,
                self.cursor,
                style.caret,
                &edges,
                scroll,
            );
        } else {
            engine.draw_text_in_rect(
                canvas,
                text,
                inner,
                style.face,
                style.size_px,
                style.text,
            );
        }
        self.view.0.set(Some(seen));
    }
}

/// Visual state for drawing a standardized Golden Gate capsule search field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchFieldLook {
    pub focused: bool,
    pub clear_hovered: bool,
    pub clear_pressed: bool,
    pub dimmed: bool,
}

/// Draws a Golden Gate search capsule (gradient well, specular rim, focus ring, leading search
/// glyph, editable [`TextField`], and trailing clear button when non-empty).
/// Returns the clear button's hit rectangle when `!field.is_empty()`.
/// Returns the clear (`×`) button rect inside a search field drawn with `draw_search_field`.
pub fn search_clear_rect(rect: RectF, s: f32) -> RectF {
    let side = (rect.height - 6.0 * s).clamp(14.0 * s, 20.0 * s).round();
    RectF::new(
        (rect.right() - side - 4.0 * s).round(),
        (rect.center_y() - side * 0.5).round(),
        side,
        side,
    )
}

/// Returns the editable text box rect inside a search field drawn with `draw_search_field`.
pub fn search_text_rect(rect: RectF, has_text: bool, s: f32) -> RectF {
    let clear_x = has_text.then(|| search_clear_rect(rect, s).x);
    let text_left = rect.x + (24.0 * s).round();
    let text_right = clear_x.map_or(rect.right() - 8.0 * s, |x| x - 2.0 * s);
    RectF::new(
        text_left,
        rect.y,
        (text_right - text_left).max(4.0),
        rect.height,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn draw_search_field(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    icons: &mut ToolbarIconAtlas,
    rect: RectF,
    field: &TextField,
    placeholder: &str,
    look: SearchFieldLook,
    tokens: &ThemeTokens,
    s: f32,
) -> Option<RectF> {
    let radius = rect.height * 0.5;
    canvas.fill_rounded_gradient(rect, radius, tokens.search_top, tokens.search);
    canvas.stroke_rounded_rect_specular(rect, radius, tokens.search_rim, tokens.search_rim_low);
    if !look.dimmed && look.focused {
        canvas.focus_ring(rect, radius, with_alpha(tokens.blue, 0.75), s);
    }
    search_field_contents(canvas, text, icons, rect, field, placeholder, look, tokens, s)
}

/// What a search capsule holds, over whatever surface it has: the leading search glyph, the
/// editable [`TextField`] and, when it holds text, the trailing clear button, whose rectangle
/// it returns.
#[allow(clippy::too_many_arguments)]
pub fn search_field_contents(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    icons: &mut ToolbarIconAtlas,
    rect: RectF,
    field: &TextField,
    placeholder: &str,
    look: SearchFieldLook,
    tokens: &ThemeTokens,
    s: f32,
) -> Option<RectF> {
    let icon_px = (12.0 * s).round().max(10.0) as u32;
    let icon_cx = rect.x + (14.0 * s).round();
    blit_toolbar_icon(
        canvas,
        icons,
        ToolbarIconKind::Search,
        icon_px,
        icon_cx,
        rect.center_y(),
        with_alpha(tokens.primary, if look.dimmed { 0.45 } else { 0.82 }),
    );

    let clear_rect = (!field.is_empty()).then(|| search_clear_rect(rect, s));
    let text_rect = search_text_rect(rect, !field.is_empty(), s);
    let style = FieldStyle {
        face: FontFace::Regular,
        size_px: (Typography::CAPTION * s).round(),
        text: with_alpha(tokens.primary, if look.dimmed { 0.45 } else { 1.0 }),
        placeholder: with_alpha(
            tokens.primary,
            if look.dimmed {
                0.45
            } else if look.focused {
                0.52
            } else {
                0.82
            },
        ),
        selection: with_alpha(tokens.blue, 0.32),
        caret: tokens.blue,
    };
    field.draw(text, canvas, text_rect, &style, look.focused && !look.dimmed, placeholder);

    if let Some(clear) = clear_rect {
        let cr = clear.height * 0.5;
        let bg_alpha = if look.clear_pressed {
            0.24
        } else if look.clear_hovered {
            0.16
        } else {
            0.09
        };
        canvas.fill_rounded_rect(clear, cr, with_alpha(tokens.primary, bg_alpha));
        blit_toolbar_icon(
            canvas,
            icons,
            ToolbarIconKind::CloseSmall,
            (9.0 * s).round().max(8.0) as u32,
            clear.center_x(),
            clear.center_y(),
            with_alpha(tokens.primary, 0.78),
        );
    }
    clear_rect
}

/// Visual state for drawing a standardized Golden Gate form text input well.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInputLook {
    pub focused: bool,
    pub invalid: bool,
    pub dimmed: bool,
    /// Corner radius in DIPs (defaults to [`CornerRadius::ROW_PILL`] = `7.0`).
    pub radius_dip: f32,
}

impl Default for TextInputLook {
    fn default() -> Self {
        Self {
            focused: false,
            invalid: false,
            dimmed: false,
            radius_dip: CornerRadius::ROW_PILL,
        }
    }
}

/// Draws a Golden Gate rounded form text input well with specular rim, focus/error ring, and
/// editable [`TextField`].
#[allow(clippy::too_many_arguments)]
pub fn draw_text_input(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    rect: RectF,
    field: &TextField,
    placeholder: &str,
    look: TextInputLook,
    tokens: &ThemeTokens,
    s: f32,
) {
    let radius = (look.radius_dip * s).round();
    canvas.fill_rounded_rect(rect, radius, tokens.search);
    canvas.stroke_rounded_rect_specular(rect, radius, tokens.search_rim_low, tokens.search_rim);
    if !look.dimmed && (look.focused || look.invalid) {
        let ring = if look.invalid {
            with_alpha(tokens.destructive, 0.85)
        } else {
            with_alpha(tokens.blue, 0.75)
        };
        canvas.focus_ring(rect, radius, ring, s);
    }
    let inner = RectF::new(
        rect.x + 6.0 * s,
        rect.y,
        (rect.width - 12.0 * s).max(4.0),
        rect.height,
    );
    let style = FieldStyle {
        face: FontFace::Regular,
        size_px: (Typography::BODY * s).round(),
        text: with_alpha(tokens.primary, if look.dimmed { 0.45 } else { 1.0 }),
        placeholder: with_alpha(tokens.muted, if look.dimmed { 0.45 } else { 0.9 }),
        selection: with_alpha(tokens.blue, 0.32),
        caret: tokens.blue,
    };
    field.draw(text, canvas, inner, &style, look.focused && !look.dimmed, placeholder);
}

fn clean(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .filter(|&ch| ch != '\r')
        .map(|ch| if matches!(ch, '\n' | '\t') { ' ' } else { ch })
        .filter(|ch| !ch.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeClipboard(Option<String>);

    impl Clipboard for FakeClipboard {
        fn text(&mut self) -> Option<String> {
            self.0.clone()
        }

        fn set_text(&mut self, text: &str) {
            self.0 = Some(text.to_string());
        }
    }

    const NONE: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: false,
    };
    const SHIFT: Modifiers = Modifiers {
        ctrl: false,
        shift: true,
        alt: false,
    };
    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
    };
    const CTRL_SHIFT: Modifiers = Modifiers {
        ctrl: true,
        shift: true,
        alt: false,
    };

    fn press(field: &mut TextField, key: Key, mods: Modifiers) -> FieldEvent {
        field.key(key, mods, &mut FakeClipboard::default())
    }

    #[test]
    fn typing_goes_in_at_the_caret_and_over_the_selection() {
        let mut field = TextField::new("", 0);
        for ch in "Reunião".chars() {
            assert_eq!(field.char(ch), FieldEvent::Edited);
        }
        assert_eq!(field.text(), "Reunião");
        assert_eq!(field.cursor(), 7);
        press(&mut field, Key::Home, NONE);
        field.char('A');
        assert_eq!(field.text(), "AReunião");
        field.select_all();
        field.char('x');
        assert_eq!(field.text(), "x");
        assert_eq!(field.selection(), None);
    }

    #[test]
    fn arrows_word_motion_and_clipboard_work() {
        let mut clipboard = FakeClipboard::default();
        let mut field = TextField::new("almoço com a Ana", 0);
        press(&mut field, Key::Home, SHIFT);
        assert_eq!(field.selected_text(), "almoço com a Ana");
        field.set_text("abcd");
        press(&mut field, Key::Left, SHIFT);
        assert_eq!(field.selected_text(), "d");
        press(&mut field, Key::Home, NONE);
        field.set_text("almoço com a Ana");
        press(&mut field, Key::Left, CTRL);
        assert_eq!(field.cursor(), 13);
        press(&mut field, Key::Home, NONE);
        press(&mut field, Key::Right, CTRL_SHIFT);
        assert_eq!(field.selected_text(), "almoço");
        field.key(Key::C, CTRL, &mut clipboard);
        assert_eq!(clipboard.0.as_deref(), Some("almoço"));
        field.key(Key::X, CTRL, &mut clipboard);
        assert_eq!(field.text(), " com a Ana");
        field.key(Key::V, CTRL, &mut clipboard);
        assert_eq!(field.text(), "almoço com a Ana");
    }

    #[test]
    fn double_click_selects_word_and_limit_holds() {
        let mut field = TextField::new("Ligar para o João", 0);
        field.select_word(7);
        assert_eq!(field.selected_text(), "para");

        let mut bounded = TextField::new("abcdefgh", 5);
        assert_eq!(bounded.text(), "abcde");
        assert_eq!(bounded.char('x'), FieldEvent::Kept);
    }

    fn typed(words: &str) -> TextField {
        let mut field = TextField::new("", 0);
        for ch in words.chars() {
            field.char(ch);
        }
        field
    }

    #[test]
    fn undo_takes_back_a_word_at_a_time_and_redo_puts_it_back() {
        let mut field = typed("casa azul");
        assert_eq!(press(&mut field, Key::Z, CTRL), FieldEvent::Edited);
        assert_eq!(field.text(), "casa ");
        press(&mut field, Key::Z, CTRL);
        assert_eq!(field.text(), "");
        assert_eq!(press(&mut field, Key::Z, CTRL), FieldEvent::Kept, "the field's, with nothing left to undo");
        press(&mut field, Key::Z, CTRL_SHIFT);
        assert_eq!(press(&mut field, Key::Y, CTRL), FieldEvent::Edited);
        assert_eq!((field.text(), field.cursor()), ("casa azul", 9));
        assert!(!field.can_redo());
        // What is typed after an undo is what goes on.
        press(&mut field, Key::Z, CTRL);
        field.char('!');
        assert!(!field.can_redo());
        assert_eq!(field.text(), "casa !");
    }

    #[test]
    fn undo_brings_back_what_was_typed_over_still_chosen() {
        let mut field = TextField::new("https://example.com/", 0);
        field.select_all();
        for ch in "gi".chars() {
            field.char(ch);
        }
        press(&mut field, Key::Z, CTRL);
        assert_eq!((field.text(), field.selection()), ("https://example.com/", Some((0, 20))));
        // Erased letter by letter, they come back together, and not with what was typed before.
        let mut field = typed("abcd");
        for _ in 0..3 {
            press(&mut field, Key::Backspace, NONE);
        }
        press(&mut field, Key::Z, CTRL);
        assert_eq!(field.text(), "abcd");
        // Letters typed after the caret was moved are another change.
        press(&mut field, Key::Home, NONE);
        field.char('x');
        press(&mut field, Key::Z, CTRL);
        assert_eq!((field.text(), field.cursor()), ("abcd", 0));
        // Another text is another thing, and has no past.
        field.set_text("outra");
        assert!(!field.can_undo());
        field.rewrite("mais uma");
        press(&mut field, Key::Z, CTRL);
        assert_eq!(field.text(), "outra");
    }

    #[test]
    fn a_password_leaves_nothing_to_undo() {
        let mut engine = TextEngine::default();
        let mut field = TextField::new("", 0);
        let mut pixels = vec![0u32; 100 * 20];
        let style = FieldStyle { face: FontFace::Regular, size_px: 12.0, text: 0xFF_000000, placeholder: 0, selection: 0, caret: 0 };
        field.draw_hidden(&mut engine, &mut Canvas::new(&mut pixels, 100, 20), RectF::new(0.0, 0.0, 100.0, 20.0), &style, true);
        for ch in "segredo".chars() {
            field.char(ch);
        }
        assert!(!field.can_undo());
    }

    #[test]
    fn the_older_clipboard_keys_and_erasing_to_an_end_work() {
        let mut clipboard = FakeClipboard::default();
        let mut field = TextField::new("um dois", 0);
        press(&mut field, Key::Left, CTRL_SHIFT);
        field.key(Key::Insert, CTRL, &mut clipboard);
        assert_eq!(clipboard.0.as_deref(), Some("dois"));
        field.key(Key::Delete, SHIFT, &mut clipboard);
        assert_eq!(field.text(), "um ");
        field.key(Key::Insert, SHIFT, &mut clipboard);
        assert_eq!(field.text(), "um dois");
        press(&mut field, Key::Left, CTRL);
        press(&mut field, Key::Backspace, CTRL_SHIFT);
        assert_eq!((field.text(), field.cursor()), ("dois", 0));
        press(&mut field, Key::Z, CTRL);
        assert_eq!((field.text(), field.selection()), ("um dois", None));
        press(&mut field, Key::Delete, CTRL_SHIFT);
        assert_eq!(field.text(), "um ");
    }

    /// Draws `field` in a room for ten letters, of six pixels each, that begin at x = 14.
    fn drawn(field: &TextField, engine: &mut TextEngine, focused: bool) -> Vec<u32> {
        let mut pixels = vec![0u32; 100 * 20];
        let mut canvas = Canvas::new(&mut pixels, 100, 20);
        let style = FieldStyle {
            face: FontFace::Regular,
            size_px: 9.0,
            text: !0,
            placeholder: !0,
            selection: 0xFF_0000FF,
            caret: 0xFF_00FF00,
        };
        field.draw(engine, &mut canvas, RectF::new(10.0, 0.0, 68.0, 20.0), &style, focused, "");
        pixels
    }

    #[test]
    fn dragging_chooses_what_the_pointer_goes_over() {
        let (mut engine, mut field) = (TextEngine::default(), TextField::new("abcdefghi", 0));
        assert_eq!(field.press_at(&mut engine, 20.0, 1, false), None, "never seen, it has no place");
        drawn(&field, &mut engine, true);
        let mut held = field.press_at(&mut engine, 14.0 + 6.0 * 3.0, 1, false).expect("a place");
        assert_eq!((field.cursor(), field.selection()), (3, None));
        assert!(field.choose_at(&mut engine, 14.0 + 6.0 * 6.0 + 1.0, &mut held));
        assert_eq!(field.selected_text(), "def");
        assert!(!field.choose_at(&mut engine, 14.0 + 6.0 * 6.0 - 1.0, &mut held), "the same letters");
        // Back over where it began, to the other side of it.
        field.choose_at(&mut engine, 14.0 + 6.0, &mut held);
        assert_eq!((field.selected_text(), field.cursor()), ("bc", 1));
        // Past either end, all there is on that side.
        field.choose_at(&mut engine, -400.0, &mut held);
        assert_eq!(field.selected_text(), "abc");
        field.choose_at(&mut engine, 900.0, &mut held);
        assert_eq!(field.selected_text(), "defghi");
        assert!(!held.pulls(), "it is all in sight");
        // With Shift it goes on from where it began.
        let mut held = field.press_at(&mut engine, 14.0 + 6.0 * 5.0, 1, true).expect("a place");
        assert_eq!(field.selected_text(), "de");
        field.choose_at(&mut engine, 14.0 + 6.0 * 4.0, &mut held);
        assert_eq!(field.selected_text(), "d");
        // What is written meanwhile may leave less than there was.
        field.set_text("ab");
        field.choose_at(&mut engine, 14.0, &mut held);
        assert_eq!(field.selected_text(), "ab");
    }

    #[test]
    fn two_clicks_go_word_by_word_and_three_choose_it_all() {
        let (mut engine, mut field) = (TextEngine::default(), TextField::new("um do tre", 0));
        drawn(&field, &mut engine, true);
        // On the right half of its last letter it is still that word.
        let mut held = field.press_at(&mut engine, 14.0 + 6.0 * 4.9, 2, false).expect("a place");
        assert_eq!(field.selected_text(), "do");
        field.choose_at(&mut engine, 14.0 + 6.0 * 7.2, &mut held);
        assert_eq!(field.selected_text(), "do tre");
        field.choose_at(&mut engine, 14.0 + 3.0, &mut held);
        assert_eq!((field.selected_text(), field.cursor()), ("um do", 0));
        let mut held = field.press_at(&mut engine, 14.0 + 3.0, 3, false).expect("a place");
        field.choose_at(&mut engine, 14.0 + 6.0 * 4.0, &mut held);
        assert_eq!(field.selected_text(), "um do tre");
        assert!(TextField::new("", 0) == TextField::new("", 0) && field != TextField::new("um", 0));
    }

    #[test]
    fn a_long_text_stays_still_under_the_pointer_and_comes_when_it_is_past_the_end() {
        let long = "0123456789".repeat(4);
        let (mut engine, mut field) = (TextEngine::default(), TextField::new(&long, 0));
        // With the caret at its end, the last ten letters are in sight.
        drawn(&field, &mut engine, true);
        let mut held = field.press_at(&mut engine, 14.0 + 6.0 * 4.0, 1, false).expect("a place");
        assert_eq!(field.cursor(), 34);
        drawn(&field, &mut engine, true);
        field.choose_at(&mut engine, 14.0 + 6.0 * 7.0, &mut held);
        assert_eq!(field.selected_text(), "456", "the words did not move with the caret");
        // Past the left end they come, a step at a time, and stop at the first.
        field.choose_at(&mut engine, -10.0, &mut held);
        assert_eq!((field.cursor(), held.pulls()), (30, true));
        let mut last = field.cursor();
        let mut steps = 0;
        while field.pull(&mut engine, &mut held, 1.0 / 60.0) {
            drawn(&field, &mut engine, true);
            assert!(field.cursor() <= last && last - field.cursor() <= 1, "a letter at a time");
            (last, steps) = (field.cursor(), steps + 1);
        }
        assert!((40..120).contains(&steps) && !held.pulls(), "{steps}");
        assert_eq!((field.cursor(), field.selected_text().len()), (0, 34));
        // Not typed in, it is seen from its start again.
        drawn(&field, &mut engine, false);
        field.press_at(&mut engine, 14.0 + 6.0 * 2.0, 1, false);
        assert_eq!(field.cursor(), 2);
    }

    #[test]
    fn a_password_is_chosen_by_its_dots_and_as_one_word() {
        let (mut engine, mut field) = (TextEngine::default(), TextField::new("a b", 0));
        let mut pixels = vec![0u32; 100 * 20];
        let style = FieldStyle {
            face: FontFace::Regular,
            size_px: 9.0,
            text: !0,
            placeholder: !0,
            selection: 0xFF_0000FF,
            caret: 0xFF_00FF00,
        };
        let mut canvas = Canvas::new(&mut pixels, 100, 20);
        field.draw_hidden(&mut engine, &mut canvas, RectF::new(10.0, 0.0, 68.0, 20.0), &style, true);
        field.press_at(&mut engine, 14.0 + 1.0, 2, false);
        assert_eq!(field.selected_text(), "a b");
        field.press_at(&mut engine, 14.0 + 6.0, 1, false);
        assert_eq!(field.cursor(), 1);
    }

    #[test]
    fn search_field_and_text_input_render_cleanly_and_expose_clear_rect() {
        let mut pixels = vec![0xFF_FBFBFBu32; 240 * 80];
        let mut canvas = Canvas::new(&mut pixels, 240, 80);
        let mut text = TextEngine::default();
        let mut icons = ToolbarIconAtlas::new();
        let tokens = ThemeTokens::light();

        let empty = TextField::new("", 0);
        assert!(
            draw_search_field(
                &mut canvas,
                &mut text,
                &mut icons,
                RectF::new(10.0, 8.0, 200.0, 26.0),
                &empty,
                "Search",
                SearchFieldLook::default(),
                &tokens,
                1.0,
            )
            .is_none()
        );

        let filled = TextField::new("Mako", 0);
        let clear = draw_search_field(
            &mut canvas,
            &mut text,
            &mut icons,
            RectF::new(10.0, 8.0, 200.0, 26.0),
            &filled,
            "Search",
            SearchFieldLook {
                focused: true,
                clear_hovered: true,
                ..SearchFieldLook::default()
            },
            &tokens,
            1.0,
        );
        assert!(clear.is_some());

        draw_text_input(
            &mut canvas,
            &mut text,
            RectF::new(10.0, 44.0, 200.0, 26.0),
            &filled,
            "Title",
            TextInputLook {
                focused: true,
                ..TextInputLook::default()
            },
            &tokens,
            1.0,
        );
    }
}
