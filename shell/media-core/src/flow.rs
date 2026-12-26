//! Words in rows as wide as the window.

use std::ops::Range;

use crate::texts::Text;

/// How many letters a tab goes to the next multiple of.
const TAB: f32 = 4.0;

/// How a text falls in rows. Which letters are in one is found again when it is drawn: a long text
/// would take more memory for that than for its words.
#[derive(Debug, Clone, Default)]
pub struct Flow {
    /// The first row of each line, and after them how many there are.
    firsts: Vec<u32>,
    width: f32,
}

impl Flow {
    /// `wide` tells how wide a letter is.
    pub fn new(text: &Text, width: f32, wide: &mut impl FnMut(char) -> f32) -> Self {
        let mut firsts = Vec::with_capacity(text.len() + 1);
        let mut rows = 0u32;
        for i in 0..text.len() {
            firsts.push(rows);
            walk(&text.body[text.line(i)], width, wide, |_| rows += 1);
        }
        firsts.push(rows);
        Self { firsts, width }
    }

    pub const fn width(&self) -> f32 {
        self.width
    }

    /// How many rows there are.
    pub fn len(&self) -> usize {
        self.firsts.last().map_or(0, |&n| n as usize)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The line row `row` is in, and which of its rows it is.
    pub fn line_of(&self, row: usize) -> (usize, usize) {
        let line = self
            .firsts
            .partition_point(|&first| first as usize <= row)
            .saturating_sub(1);
        (line, row - self.firsts.get(line).map_or(0, |&f| f as usize))
    }

    pub fn first_row(&self, line: usize) -> usize {
        self.firsts.get(line).map_or(self.len(), |&f| f as usize)
    }
}

/// The rows of one line, by where each is in it.
pub fn rows(line: &str, width: f32, wide: &mut impl FnMut(char) -> f32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    walk(line, width, wide, |row| rows.push(row));
    rows
}

fn walk(
    line: &str,
    width: f32,
    wide: &mut impl FnMut(char) -> f32,
    mut each: impl FnMut(Range<usize>),
) {
    let mut start = 0;
    let mut x = 0.0f32;
    // Where the row can end after a space, and how far that is.
    let mut breaks: Option<(usize, f32)> = None;
    for (i, ch) in line.char_indices() {
        let step = if ch == '\t' {
            let tab = (wide(' ') * TAB).max(1.0);
            tab - x % tab
        } else {
            wide(ch)
        };
        if x + step > width && i > start {
            if ch.is_whitespace() {
                // It hangs out of the row, where it is not seen.
                breaks = Some((i + ch.len_utf8(), x + step));
                x += step;
                continue;
            }
            let (end, to) = breaks.take().unwrap_or((i, x));
            each(start..end);
            start = end;
            x = (x - to).max(0.0);
        }
        x += step;
        if ch.is_whitespace() || matches!(ch, '-' | '/' | ',' | ';') {
            breaks = Some((i + ch.len_utf8(), x));
        }
    }
    each(start..line.len());
}

/// The pieces of a row between its tabs, and how far from its start each is.
pub fn pieces<'a>(row: &'a str, wide: &mut impl FnMut(char) -> f32) -> Vec<(f32, &'a str)> {
    let tab = (wide(' ') * TAB).max(1.0);
    let mut x = 0.0f32;
    let mut pieces = Vec::new();
    for (i, piece) in row.split('\t').enumerate() {
        if i > 0 {
            x += tab - x % tab;
        }
        if !piece.is_empty() {
            pieces.push((x, piece));
            x += piece.chars().map(&mut *wide).sum::<f32>();
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(line: &str, width: f32) -> Vec<&str> {
        rows(line, width, &mut |_| 1.0)
            .into_iter()
            .map(|r| &line[r])
            .collect()
    }

    #[test]
    fn a_row_ends_between_words_and_a_long_word_where_it_must() {
        assert_eq!(cut("um dois tres", 7.0), ["um dois ", "tres"]);
        assert_eq!(cut("um dois tres", 6.0), ["um ", "dois ", "tres"]);
        assert_eq!(cut("abcdefgh", 3.0), ["abc", "def", "gh"]);
        assert_eq!(cut("", 3.0), [""]);
        assert_eq!(cut("ação", 2.0), ["aç", "ão"]);
        assert_eq!(cut("a/b/cde", 4.0), ["a/b/", "cde"]);
        // No row is narrower than one letter.
        assert_eq!(cut("ab", 0.0), ["a", "b"]);
    }

    #[test]
    fn rows_are_counted_over_all_the_lines() {
        let text = Text::new("um dois\n\ntres".into(), false);
        let flow = Flow::new(&text, 4.0, &mut |_| 1.0);
        assert_eq!(flow.len(), 4);
        let lines: Vec<_> = (0..4).map(|row| flow.line_of(row)).collect();
        assert_eq!(lines, [(0, 0), (0, 1), (1, 0), (2, 0)]);
        assert_eq!((flow.first_row(2), flow.first_row(9)), (3, 4));
    }

    #[test]
    fn tabs_stand_in_columns() {
        assert_eq!(
            pieces("a\tb\t\tc", &mut |_| 1.0),
            [(0.0, "a"), (4.0, "b"), (12.0, "c")]
        );
        assert_eq!(cut("\tab", 5.0), ["\t", "ab"]);
    }
}
