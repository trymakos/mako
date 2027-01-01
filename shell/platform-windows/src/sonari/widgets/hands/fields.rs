//! The panel's fields: what is typed in them, and what a slider or a colour is put to.

use super::*;

/// The step of `count` nearest `x` along `rail`.
pub(super) fn step_at(rail: RectF, x: f32, count: usize) -> usize {
    let t = ((x - rail.x) / rail.width.max(1.0)).clamp(0.0, 1.0);
    (t * count.saturating_sub(1) as f32).round() as usize
}

impl SonariApp {
    /// Puts the caret of what is written at `x`, or chooses words up to there.
    pub(super) fn word_at(&mut self, x: f32, extend: bool) {
        let style = field_style(&self.palette(), self.scale);
        let s = self.scale;
        let Some(editing) = &mut self.editing else {
            return;
        };
        let searching = editing.typing.is_none();
        let row = match &editing.typing {
            Some(typing) => editing.row_of(typing.field),
            None => editing.row_of(Field::Search),
        };
        let Some(rect) = row.and_then(|row| editing.geom.part(&editing.rows, row, 0, s)) else {
            return;
        };
        let rect = if searching { search_text_rect(rect, !editing.search.is_empty(), s) } else { RectF::new(rect.x + 6.0 * s, rect.y, rect.width - 12.0 * s, rect.height) };
        if let Some(text) = editing.field() {
            let at = text.index_at(&mut self.scene.text, rect, x, &style);
            text.move_to(at, extend);
        }
        self.mark_editing();
    }

    /// Begins to write what `field` holds.
    pub(in crate::sonari::widgets) fn begin_typing(&mut self, field: Field) {
        let (lang, t) = (self.lang, self.strings());
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.searching = false;
        let mut text = TextField::new(&rows::text_of(&editing.edit, field, lang, t), 2048);
        text.select_all();
        editing.typing = Some(Typing { field, text, before: editing.edit.pages.clone() });
        self.live.weather.search = Search::Nothing;
        self.mark_editing();
    }

    /// What was being written is done: it is kept as it is.
    pub(in crate::sonari) fn commit_typing(&mut self, window: &MakoAppWindow) {
        let Some(typing) = self.editing.as_mut().and_then(|e| e.typing.take()) else {
            return;
        };
        let lang = self.lang;
        if typing.field == Field::Address {
            // As in the address field: what is not an address is looked for.
            let address = Some(typing.text.text().trim()).filter(|t| !t.is_empty()).map(|t| self.settings().resolve_typed(t).unwrap_or_else(|| t.to_string()));
            if let Some(editing) = &mut self.editing {
                rows::put(&mut editing.edit, Field::Address, &Value::Said(address.as_deref().unwrap_or_default()), lang, today());
            }
        }
        if typing.field == Field::City {
            self.live.weather.search = Search::Nothing;
        }
        let changed = self.editing.as_mut().is_some_and(|e| e.edit.changed_since(typing.before));
        self.arranged(window, changed);
    }

    /// What was written in the panel changed.
    pub(super) fn typed_in_panel(&mut self) {
        let lang = self.lang;
        let Some(editing) = &mut self.editing else {
            return;
        };
        match &editing.typing {
            Some(typing) if matches!(typing.field, Field::Address) => {}
            Some(typing) if typing.field == Field::City => {
                // What was found was for something else.
                self.live.weather.search = Search::Nothing;
            }
            Some(typing) => {
                rows::put(&mut editing.edit, typing.field, &Value::Said(typing.text.text()), lang, today());
                if matches!(typing.field, Field::Top | Field::Foot) {
                    self.forget_source();
                }
            }
            None => editing.scroll.jump_to(0.0),
        }
        self.mark_editing();
    }

    /// The slider of `field`, held, is at `x`.
    pub(super) fn slide_field(&mut self, field: Field, x: f32) {
        let (s, lang) = (self.scale, self.lang);
        let wide = (self.layout.page.width / s) as i32;
        let Some(editing) = &self.editing else {
            return;
        };
        let Some((at, steps, rail)) = editing.row_of(field).and_then(|n| match (&editing.rows[n], editing.geom.rows.get(n)) {
            (row @ Row::Slider { at, steps, .. }, Some(rect)) => Some((*at, *steps, row.rail(*rect, s))),
            _ => None,
        }) else {
            return;
        };
        let to = step_at(rail, x, steps);
        if to != at {
            self.set_step(field, to, wide, lang);
        }
        self.mark_editing();
    }

    /// Sets a slider's step, as part of a change that goes on.
    pub(super) fn set_step(&mut self, field: Field, to: usize, wide: i32, lang: shell_core::i18n::Language) {
        let _ = self.with_edit(|edit, shown, _| {
            rows::put(edit, field, &Value::At(to), lang, today());
            if field == Field::Margin {
                edit.refit(wide, shown);
            }
        });
        self.mark_editing();
    }

    pub(super) fn set_color(&mut self, window: &MakoAppWindow, field: Field, rgb: Option<u32>) {
        self.set_field(window, field, &Value::Color(rgb));
        if matches!(field, Field::Top | Field::Foot) {
            self.forget_source();
        }
    }
}
