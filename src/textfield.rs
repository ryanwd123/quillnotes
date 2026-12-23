//! The one-line text field behind every input outside the document: find and
//! replace, the palettes, the link editor and the status bar prompts. Holds the
//! text, selection and undo history; `App` feeds it keys and `render` draws it.

use std::cell::Cell;
use std::ops::Range;

use crate::doc;

/// Undo steps kept per field.
const UNDO_MAX: usize = 100;

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Type,
    Delete,
    Other,
}

/// Text and selection, as saved for undo.
type State = (String, usize, usize);

#[derive(Default)]
pub struct TextField {
    text: String,
    /// Selection start and caret, as byte offsets.
    anchor: usize,
    cur: usize,
    undo: Vec<State>,
    redo: Vec<State>,
    /// The kind of the last edit, while another like it joins its undo step.
    last: Option<Edit>,
    /// How far the text is scrolled left, kept by the painter.
    pub scroll: Cell<f32>,
}

/// Where the caret moves.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

impl TextField {
    /// A field holding `text`, with the caret at its end.
    pub fn new(text: impl Into<String>) -> Self {
        let text = one_line(&text.into());
        TextField {
            anchor: text.len(),
            cur: text.len(),
            text,
            ..Default::default()
        }
    }

    /// A field holding `text`, all selected so typing replaces it.
    pub fn selected(text: impl Into<String>) -> Self {
        let mut f = TextField::new(text);
        f.select_all();
        f
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.cur
    }

    pub fn anchor(&self) -> usize {
        self.anchor
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cur)..self.anchor.max(self.cur)
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    pub fn select(&mut self, anchor: usize, cur: usize) {
        self.anchor = self.clamp(anchor);
        self.cur = self.clamp(cur);
        self.last = None;
    }

    pub fn select_all(&mut self) {
        self.select(0, self.text.len());
    }

    /// The nearest character boundary at or before `i`.
    fn clamp(&self, i: usize) -> usize {
        self.text.floor_char_boundary(i)
    }

    /// The caret's destination, without the selection rule in [`TextField::go`].
    fn target(&self, m: Move) -> usize {
        match m {
            Move::Left => doc::prev_boundary(&self.text, self.cur),
            Move::Right => doc::next_boundary(&self.text, self.cur),
            Move::WordLeft => doc::prev_word(&self.text, self.cur),
            Move::WordRight => doc::next_word(&self.text, self.cur),
            Move::Home => 0,
            Move::End => self.text.len(),
        }
    }

    /// Moves the caret, extending the selection or dropping it. Left and Right
    /// without `extend` go to the selection's edge first, as in the document.
    pub fn go(&mut self, m: Move, extend: bool) {
        let sel = self.selection();
        let to = match m {
            Move::Left if !extend && !sel.is_empty() => sel.start,
            Move::Right if !extend && !sel.is_empty() => sel.end,
            _ => self.target(m),
        };
        self.select(if extend { self.anchor } else { to }, to);
    }

    /// Selects from the word range `from` (where a drag began; empty for a plain
    /// drag) to `at`, by whole words when `from` is one.
    pub fn drag(&mut self, from: Range<usize>, at: usize) {
        let at = self.clamp(at);
        let (s, e) = if from.is_empty() {
            (at, at)
        } else {
            doc::word_at(&self.text, at)
        };
        if at < from.start {
            self.select(from.end, s);
        } else {
            self.select(from.start, e.max(from.end));
        }
    }

    /// The word at `at`, for a double click.
    pub fn word(&self, at: usize) -> Range<usize> {
        let (s, e) = doc::word_at(&self.text, self.clamp(at));
        s..e
    }

    fn edit(&mut self, kind: Edit, r: Range<usize>, with: &str) -> bool {
        if r.is_empty() && with.is_empty() {
            return false;
        }
        // Typing over a selection starts a step of its own.
        if kind == Edit::Other || self.last != Some(kind) || self.anchor != self.cur {
            self.undo.push((self.text.clone(), self.anchor, self.cur));
            if self.undo.len() > UNDO_MAX {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.text.replace_range(r.clone(), with);
        self.cur = r.start + with.len();
        self.anchor = self.cur;
        self.last = Some(kind);
        true
    }

    /// Replaces the selection with typed text. Like the other edits, returns
    /// whether the text changed.
    pub fn insert(&mut self, s: &str) -> bool {
        self.edit(Edit::Type, self.selection(), &one_line(s))
    }

    /// Replaces the selection with pasted text: its first line, or nothing at all.
    pub fn paste(&mut self, s: &str) -> bool {
        let s = one_line(s.lines().next().unwrap_or(""));
        !s.is_empty() && self.edit(Edit::Other, self.selection(), &s)
    }

    /// Replaces everything, as one undo step.
    pub fn set(&mut self, s: &str) -> bool {
        self.edit(Edit::Other, 0..self.text.len(), &one_line(s))
    }

    pub fn delete_selection(&mut self) -> bool {
        self.edit(Edit::Other, self.selection(), "")
    }

    /// Deletes the selection, or from the caret to where `m` would take it.
    pub fn delete(&mut self, m: Move) -> bool {
        if self.anchor != self.cur {
            return self.delete_selection();
        }
        let to = self.target(m);
        self.edit(Edit::Delete, self.cur.min(to)..self.cur.max(to), "")
    }

    pub fn undo(&mut self) -> bool {
        self.restore(true)
    }

    pub fn redo(&mut self) -> bool {
        self.restore(false)
    }

    fn restore(&mut self, undo: bool) -> bool {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some((text, anchor, cur)) = from.pop() else {
            return false;
        };
        to.push((
            std::mem::replace(&mut self.text, text),
            std::mem::replace(&mut self.anchor, anchor),
            std::mem::replace(&mut self.cur, cur),
        ));
        self.last = None;
        true
    }
}

fn one_line(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(f: &TextField) -> (&str, Range<usize>, usize) {
        (f.text(), f.selection(), f.caret())
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut f = TextField::selected("old query");
        assert!(f.insert("n"));
        assert!(f.insert("ew"));
        assert_eq!(state(&f), ("new", 3..3, 3));
        // The replaced text comes back in one step, still selected.
        assert!(f.undo());
        assert_eq!(state(&f), ("old query", 0..9, 9));
        assert!(!f.undo());
        assert!(f.redo());
        assert_eq!(f.text(), "new");
        assert!(!f.redo());
    }

    #[test]
    fn moves_and_extends() {
        let mut f = TextField::new("one two é");
        f.go(Move::WordLeft, true);
        assert_eq!(f.selected_text(), "é");
        f.go(Move::WordLeft, true);
        assert_eq!(f.selected_text(), "two é");
        // Without Shift, an arrow goes to the edge of the selection.
        f.go(Move::Left, false);
        assert_eq!(state(&f), ("one two é", 4..4, 4));
        f.go(Move::End, true);
        f.go(Move::Right, false);
        assert_eq!(f.caret(), f.text().len());
        f.go(Move::Home, true);
        assert_eq!(f.selected_text(), "one two é");
    }

    #[test]
    fn deletes_by_character_word_and_selection() {
        let mut f = TextField::new("one two three");
        assert!(f.delete(Move::WordLeft));
        assert_eq!(f.text(), "one two ");
        assert!(f.delete(Move::Left));
        assert_eq!(f.text(), "one two");
        f.select(0, 4);
        assert!(f.delete(Move::Right));
        assert_eq!(f.text(), "two");
        assert!(!f.delete(Move::Left));
        // Deletes in a row are one step; the selection was its own.
        f.undo();
        assert_eq!(f.text(), "one two");
        f.undo();
        assert_eq!(f.text(), "one two three");
    }

    #[test]
    fn pastes_one_line() {
        let mut f = TextField::selected("x");
        assert!(!f.paste("\nsecond"));
        assert_eq!(f.text(), "x");
        assert!(f.paste("a\tb\r\nc"));
        assert_eq!(f.text(), "ab");
    }

    #[test]
    fn drags_by_character_and_word() {
        let mut f = TextField::new("one two three");
        f.drag(5..5, 9);
        assert_eq!(f.selection(), 5..9);
        f.drag(5..5, 2);
        assert_eq!((f.selection(), f.caret()), (2..5, 2));
        let w = f.word(5);
        f.drag(w.clone(), 9);
        assert_eq!(f.selected_text(), "two three");
        f.drag(w.clone(), 1);
        assert_eq!((f.selected_text(), f.caret()), ("one two", 0));
        f.drag(w, 5);
        assert_eq!(f.selected_text(), "two");
    }
}
