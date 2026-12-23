//! Keys, mouse and clipboard for the text fields outside the document (see
//! [`TextField`]), so they all edit the same way.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

use super::{App, Drag, PromptKind};
use crate::platform::{self, MenuItem};
use crate::render::FieldId;
use crate::textfield::{Move, TextField};

/// The byte offset of UTF-16 index `i`.
fn byte_at(s: &str, i: u32) -> usize {
    let mut n = 0;
    for (b, c) in s.char_indices() {
        if n >= i {
            return b;
        }
        n += c.len_utf16() as u32;
    }
    s.len()
}

impl App {
    /// The field with the keyboard, if one has it.
    pub(super) fn active_field(&self) -> Option<FieldId> {
        if self.palette.is_some() {
            return Some(FieldId::Palette);
        }
        if let Some(e) = &self.link_edit {
            return Some(e.active());
        }
        let p = self.prompt.as_ref().filter(|p| p.focused)?;
        Some(match (p.kind.finds(), p.in_replace) {
            (true, true) => FieldId::Replace,
            (true, false) => FieldId::Find,
            _ => FieldId::Status,
        })
    }

    pub(super) fn field_mut(&mut self, id: FieldId) -> Option<&mut TextField> {
        match id {
            FieldId::Palette => self.palette.as_mut().map(|p| &mut p.input),
            FieldId::LinkText => self.link_edit.as_mut().map(|e| &mut e.text),
            FieldId::LinkUrl => self.link_edit.as_mut().map(|e| &mut e.url),
            FieldId::Status => self
                .prompt
                .as_mut()
                .filter(|p| !p.kind.finds())
                .map(|p| &mut p.input),
            FieldId::Find | FieldId::Replace => {
                self.prompt.as_mut().filter(|p| p.kind.finds()).map(|p| {
                    if p.in_replace == (id == FieldId::Replace) {
                        &mut p.input
                    } else {
                        &mut p.other
                    }
                })
            }
        }
    }

    /// Reacts to the text of `id` having changed.
    pub(super) fn field_edited(&mut self, id: FieldId) {
        match id {
            FieldId::Palette => {
                if let Some(p) = &mut self.palette {
                    p.edited();
                }
                self.palette_changed();
                // A new query shows where the editor was until a result is picked again.
                self.show_search_origin();
            }
            FieldId::LinkText | FieldId::LinkUrl => {}
            FieldId::Find | FieldId::Replace | FieldId::Status => self.prompt_changed(),
        }
        self.show_caret();
    }

    /// Restarts the blink with the caret showing, after it moved.
    pub(super) fn show_caret(&mut self) {
        self.caret_on = true;
        self.restart_blink();
        self.invalidate();
    }

    /// A key in the field with the keyboard. Returns whether it is an editing key.
    pub(super) fn field_key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let Some(id) = self.active_field() else {
            return false;
        };
        if (ctrl && matches!(key, VK_C | VK_X | VK_INSERT)) || (shift && key == VK_DELETE) {
            self.field_copy(id, !matches!(key, VK_C | VK_INSERT));
            return true;
        }
        if (ctrl && key == VK_V) || (shift && key == VK_INSERT) {
            self.field_paste(id);
            return true;
        }
        let Some(f) = self.field_mut(id) else {
            return false;
        };
        let edited = match key {
            VK_A if ctrl => {
                f.select_all();
                false
            }
            VK_Z if ctrl && shift => f.redo(),
            VK_Z if ctrl => f.undo(),
            VK_Y if ctrl => f.redo(),
            VK_BACK => f.delete(if ctrl { Move::WordLeft } else { Move::Left }),
            VK_DELETE => f.delete(if ctrl { Move::WordRight } else { Move::Right }),
            VK_LEFT | VK_RIGHT | VK_HOME | VK_END => {
                let m = match key {
                    VK_LEFT if ctrl => Move::WordLeft,
                    VK_LEFT => Move::Left,
                    VK_RIGHT if ctrl => Move::WordRight,
                    VK_RIGHT => Move::Right,
                    VK_HOME => Move::Home,
                    _ => Move::End,
                };
                f.go(m, shift);
                false
            }
            _ => return false,
        };
        if edited {
            self.field_edited(id);
        } else {
            self.show_caret();
        }
        true
    }

    /// Copies or cuts the selected text; with none, leaves the clipboard alone.
    fn field_copy(&mut self, id: FieldId, cut: bool) {
        let hwnd = self.hwnd;
        let Some(f) = self.field_mut(id) else { return };
        if f.selection().is_empty() {
            return;
        }
        platform::set_clipboard(hwnd, f.selected_text());
        if cut && f.delete_selection() {
            self.field_edited(id);
        }
    }

    fn field_paste(&mut self, id: FieldId) {
        let Some(text) = platform::get_clipboard(self.hwnd) else {
            return;
        };
        let text = match id {
            FieldId::LinkText | FieldId::LinkUrl => text.trim(),
            _ => &text,
        };
        if self.field_mut(id).is_some_and(|f| f.paste(text)) {
            self.field_edited(id);
        }
    }

    /// The offset in field `id` nearest to window x (DIPs), as last painted.
    fn field_offset(&mut self, id: FieldId, x: f32) -> Option<usize> {
        let i = self.view.field_hit(id, x)?;
        self.field_mut(id).map(|f| byte_at(f.text(), i))
    }

    /// A press on field `id` at (x, y) in DIPs: places the caret, extends the
    /// selection with Shift, or selects a word or everything on a second or third
    /// click. A drag then selects.
    pub(super) fn field_click(&mut self, id: FieldId, x: f32, y: f32) {
        let Some(at) = self.field_offset(id, x) else {
            return;
        };
        let k = self.view.dpi / 96.0;
        let count = self.click_count((x * k) as i32, (y * k) as i32);
        let shift = super::shift_down();
        let Some(f) = self.field_mut(id) else { return };
        let from = match count {
            1 if shift => f.anchor()..f.anchor(),
            1 => at..at,
            2 => f.word(at),
            _ => 0..f.text().len(),
        };
        f.drag(from.clone(), at);
        self.drag = Drag::Field(id, from.start, from.end);
        unsafe {
            SetCapture(self.hwnd);
        }
        self.show_caret();
    }

    /// The mouse moved to window x while selecting in field `id`.
    pub(super) fn field_drag(&mut self, id: FieldId, from: std::ops::Range<usize>, x: f32) {
        if let Some(at) = self.field_offset(id, x)
            && let Some(f) = self.field_mut(id)
        {
            f.drag(from, at);
            self.show_caret();
        }
    }

    /// The right-click menu of field `id`, at client pixel (px, py).
    pub(super) fn field_menu(&mut self, id: FieldId, x: f32, px: i32, py: i32) {
        if let Some(at) = self.field_offset(id, x)
            && let Some(f) = self.field_mut(id)
            && !(f.selection().contains(&at) || f.selection().end == at)
        {
            f.select(at, at);
        }
        let Some(f) = self.field_mut(id) else { return };
        let (some, any) = (!f.selection().is_empty(), !f.text().is_empty());
        self.show_caret();
        let paste = platform::clipboard_has_text();
        match platform::popup_menu(self.hwnd, &edit_menu(some, some, paste, any), px, py) {
            Some(MENU_CUT) => self.field_copy(id, true),
            Some(MENU_COPY) => self.field_copy(id, false),
            Some(MENU_PASTE) => self.field_paste(id),
            Some(MENU_ALL) => {
                if let Some(f) = self.field_mut(id) {
                    f.select_all();
                }
                self.show_caret();
            }
            _ => {}
        }
    }

    /// Puts the keyboard in the find widget's or status bar's field `id`.
    pub(super) fn focus_prompt_field(&mut self, id: FieldId) {
        let origin = (self.anchor, self.cursor, self.scroll);
        let Some(p) = &mut self.prompt else { return };
        if !p.focused {
            // Searching resumes from wherever the caret is now.
            p.focused = true;
            p.origin = origin;
        }
        if p.kind == PromptKind::Replace && p.in_replace != (id == FieldId::Replace) {
            p.switch_field();
        }
    }
}

pub(super) const MENU_CUT: u32 = 1;
pub(super) const MENU_COPY: u32 = 2;
pub(super) const MENU_PASTE: u32 = 3;
pub(super) const MENU_ALL: u32 = 4;

/// Cut, Copy, Paste and Select All, each enabled or not.
pub(super) fn edit_menu(cut: bool, copy: bool, paste: bool, all: bool) -> [MenuItem<'static>; 5] {
    let item = |id, label, enabled| MenuItem::Item {
        id,
        label,
        checked: false,
        enabled,
    };
    [
        item(MENU_CUT, "Cut\tCtrl+X", cut),
        item(MENU_COPY, "Copy\tCtrl+C", copy),
        item(MENU_PASTE, "Paste\tCtrl+V", paste),
        MenuItem::Separator,
        item(MENU_ALL, "Select All\tCtrl+A", all),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::super::*;

    fn typed(a: &mut App, s: &str) {
        for u in s.encode_utf16() {
            a.on_char(u);
        }
    }

    #[test]
    fn find_selects_the_old_query_so_typing_replaces_it() {
        let mut a = app("cat dog");
        a.open_prompt(PromptKind::Find);
        typed(&mut a, "cat");
        a.prompt_key(VK_ESCAPE.0, false, false);
        a.set_sel(Pos::new(0, 0), Pos::new(0, 0));
        a.open_prompt(PromptKind::Find);
        assert_eq!(a.prompt.as_ref().unwrap().input.selected_text(), "cat");
        typed(&mut a, "dog");
        assert_eq!(a.find_query, "dog");
        assert_eq!(a.sel(), (Pos::new(0, 4), Pos::new(0, 7)));
        // Undo in the field brings the old query back and searches for it.
        a.prompt_key(VK_Z.0, true, false);
        assert_eq!(a.find_query, "cat");
        assert_eq!(a.doc.lines, ["cat dog"]);
    }

    #[test]
    fn palette_keys_select_and_delete_words() {
        let mut a = app("");
        a.open_palette(Palette::commands(&a.keymap));
        typed(&mut a, "file open folder");
        a.palette_key(VK_LEFT, true, true);
        assert_eq!(a.palette.as_ref().unwrap().input.selected_text(), "folder");
        typed(&mut a, "rec");
        assert_eq!(a.palette.as_ref().unwrap().query(), "file open rec");
        a.palette_key(VK_BACK, true, false);
        a.palette_key(VK_HOME, false, true);
        a.palette_key(VK_DELETE, false, false);
        assert_eq!(a.palette.as_ref().unwrap().query(), "");
        a.palette_key(VK_Z, true, false);
        assert_eq!(a.palette.as_ref().unwrap().query(), "file open ");
    }

    #[test]
    fn option_values_change_with_arrows_but_the_filter_can_be_selected() {
        let mut a = app("");
        a.open_palette(Palette::options(&a.view.options(), "Code: Font size"));
        let size = |a: &App| {
            a.palette
                .as_ref()
                .unwrap()
                .selected()
                .unwrap()
                .detail
                .clone()
        };
        let before = size(&a);
        a.palette_key(VK_RIGHT, false, false);
        assert_ne!(size(&a), before);
        a.palette_key(VK_LEFT, false, false);
        assert_eq!(size(&a), before);
        // Opened with its filter selected: typing looks for something else.
        typed(&mut a, "bullet");
        assert_eq!(a.palette.as_ref().unwrap().query(), "bullet");
    }

    #[test]
    fn go_to_line_previews_and_escape_returns() {
        let mut a = app("a\nb\ncdef\nd");
        a.set_sel(Pos::new(1, 1), Pos::new(1, 1));
        a.open_prompt(PromptKind::GoTo);
        typed(&mut a, "3:2");
        assert_eq!(a.cursor, Pos::new(2, 1));
        a.prompt_key(VK_BACK.0, true, false);
        a.prompt_key(VK_A.0, true, false);
        a.prompt_key(VK_BACK.0, false, false);
        assert_eq!(a.cursor, Pos::new(1, 1));
        typed(&mut a, "99");
        assert_eq!(a.cursor, Pos::new(3, 0));
        a.prompt_key(VK_ESCAPE.0, false, false);
        assert_eq!(a.cursor, Pos::new(1, 1));
        a.open_prompt(PromptKind::GoTo);
        typed(&mut a, "x");
        a.prompt_key(VK_RETURN.0, false, false);
        assert!(a.prompt.is_none());
        assert_eq!(a.cursor, Pos::new(1, 1));
    }

    #[test]
    fn find_and_panels_fit_narrow_windows() {
        let mut a = app("text");
        a.view.explorer = true;
        a.view.outline = true;
        a.open_prompt(PromptKind::Replace);
        for w in [330.0, 460.0, 624.0, 900.0, 1400.0] {
            (a.view.w, a.view.h) = (w, 500.0);
            assert!(a.view.right() - a.view.inset() >= 100.0, "document at {w}");
            for (part, r) in a.view.find_rects(true) {
                assert!(r.left >= 0.0 && r.right <= w, "{part:?} at {w}");
                assert!(r.right - r.left > 10.0, "{part:?} at {w}");
            }
        }
        // The palette's rows end above the status bar.
        a.view.h = 300.0;
        a.open_palette(Palette::commands(&a.keymap));
        let rows = a.palette.as_ref().unwrap().visible().0.len();
        assert!((3..8).contains(&rows), "{rows} rows");
        a.on_size(1000, 900);
        assert_eq!(a.palette.as_ref().unwrap().visible().0.len(), 10);
        // Dragged edges stay within limits, and the panels give way to the document.
        assert!(a.view.drag_panel(false, 5000.0));
        assert!(!a.view.drag_panel(false, 6000.0));
        assert_eq!(a.view.panel_sizes.0, 600.0);
        assert!(a.view.right() - a.view.inset() >= 200.0);
    }
}
