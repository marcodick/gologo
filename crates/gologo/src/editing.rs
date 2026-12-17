//! Indentation in the code editors. Enter continues the current indentation,
//! and Tab / Shift+Tab indent or dedent by two spaces.
//!
//! Positions are *character* indices into the text, as in egui.

use std::{any::TypeId, ops::Range};

use eframe::egui::{self, Event, Key, Modifiers, TextBuffer, text::CharIndex};
use gologo_core::lexer::{Tok, tokenize};

/// One indent level.
pub const INDENT: &str = "  ";
const INDENT_LEN: usize = 2;

/// Extends egui's newline insertion so the indent is part of the same edit.
pub struct CodeBuffer<'a> {
    text: &'a mut String,
    auto_indent: bool,
}

impl<'a> CodeBuffer<'a> {
    pub fn new(ctx: &egui::Context, text: &'a mut String) -> Self {
        let auto_indent = ctx.input(|i| {
            i.events.iter().any(|event| {
                matches!(event, Event::Key { key: Key::Enter, pressed: true, modifiers, .. }
                    if modifiers.matches_logically(Modifiers::NONE))
            })
        });
        Self { text, auto_indent }
    }
}

impl TextBuffer for CodeBuffer<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        self.text.as_str()
    }

    fn insert_text(&mut self, text: &str, char_index: CharIndex) -> usize {
        if self.auto_indent && text == "\n" {
            let pos = self.text.byte_index_from_char_index(char_index).0;
            let indent = next_line_indent(&self.text[..pos]);
            let newline = format!("\n{}", " ".repeat(indent));
            self.text.insert_str(pos, &newline);
            1 + indent
        } else {
            self.text.insert_text(text, char_index)
        }
    }

    fn delete_char_range(&mut self, char_range: Range<CharIndex>) {
        self.text.delete_char_range(char_range);
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<CodeBuffer<'static>>()
    }
}

fn next_line_indent(before_cursor: &str) -> usize {
    let line = before_cursor.rsplit('\n').next().unwrap_or_default();
    let indent = line.bytes().take_while(|&byte| byte == b' ').count();
    // The lexer distinguishes a block colon from colons inside strings or comments.
    let opens_block = line.contains(':')
        && tokenize(line).is_ok_and(|tokens| {
            tokens
                .iter()
                .take_while(|token| token.tok != Tok::Newline)
                .last()
                .is_some_and(|token| token.tok == Tok::Colon)
        });
    indent + if opens_block { INDENT_LEN } else { 0 }
}

/// Result of an edit: the new text and the new `(primary, secondary)` cursor
/// positions (the moving end and the anchored end of the selection).
#[derive(Debug, PartialEq)]
pub struct Edit {
    pub text: String,
    pub primary: usize,
    pub secondary: usize,
}

/// Character index of the start of every line.
fn line_starts(chars: &[char]) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, &c) in chars.iter().enumerate() {
        if c == '\n' {
            starts.push(i + 1);
        }
    }
    starts
}

/// The lines touched by the selection `lo..hi`, as indices into `line_starts`.
/// A selection that ends at column 0 of a line doesn't include that line.
fn covered_lines(starts: &[usize], lo: usize, hi: usize) -> std::ops::RangeInclusive<usize> {
    let line_of = |pos: usize| starts.partition_point(|&s| s <= pos) - 1;
    let first = line_of(lo);
    let mut last = line_of(hi);
    if hi > lo && starts[last] == hi && last > first {
        last -= 1;
    }
    first..=last
}

/// Tab: with no selection, insert two spaces at the cursor; with a selection,
/// indent every selected line.
pub fn indent(text: &str, primary: usize, secondary: usize) -> Edit {
    let mut chars: Vec<char> = text.chars().collect();
    let (lo, hi) = (primary.min(secondary), primary.max(secondary));

    if lo == hi {
        let at = lo.min(chars.len());
        chars.splice(at..at, INDENT.chars());
        return Edit {
            text: chars.into_iter().collect(),
            primary: at + INDENT_LEN,
            secondary: at + INDENT_LEN,
        };
    }

    let starts = line_starts(&chars);
    let lines = covered_lines(&starts, lo, hi);
    let inserted: Vec<usize> = lines.map(|l| starts[l]).collect();
    // A position moves right by two for every insertion strictly before it.
    let map = |p: usize| p + INDENT_LEN * inserted.iter().filter(|&&s| s < p).count();
    let (primary, secondary) = (map(primary), map(secondary));
    for &s in inserted.iter().rev() {
        chars.splice(s..s, INDENT.chars());
    }
    Edit {
        text: chars.into_iter().collect(),
        primary,
        secondary,
    }
}

/// Shift+Tab: remove up to two leading spaces from the cursor's line, or from
/// every selected line.
pub fn dedent(text: &str, primary: usize, secondary: usize) -> Edit {
    let mut chars: Vec<char> = text.chars().collect();
    let (lo, hi) = (primary.min(secondary), primary.max(secondary));
    let starts = line_starts(&chars);
    let lines = covered_lines(&starts, lo, hi);

    // (start of line, how many spaces to remove from it)
    let mut removals: Vec<(usize, usize)> = Vec::new();
    for l in lines {
        let s = starts[l];
        let spaces = chars[s..]
            .iter()
            .take(INDENT_LEN)
            .take_while(|&&c| c == ' ')
            .count();
        if spaces > 0 {
            removals.push((s, spaces));
        }
    }
    let map = |p: usize| {
        p - removals
            .iter()
            .map(|&(s, k)| p.saturating_sub(s).min(k))
            .sum::<usize>()
    };
    let (primary, secondary) = (map(primary), map(secondary));
    for &(s, k) in removals.iter().rev() {
        chars.drain(s..s + k);
    }
    Edit {
        text: chars.into_iter().collect(),
        primary,
        secondary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_without_selection_inserts_two_spaces() {
        let e = indent("fd 1", 2, 2);
        assert_eq!(
            e,
            Edit {
                text: "fd   1".into(),
                primary: 4,
                secondary: 4
            }
        );
        let e = indent("", 0, 0);
        assert_eq!(e.text, "  ");
        assert_eq!(e.primary, 2);
    }

    #[test]
    fn tab_with_selection_indents_every_selected_line() {
        let text = "a\nb\nc\nd";
        let e = indent(text, 0, 5); // selects "a\nb\nc": lines 0..=2
        assert_eq!(e.text, "  a\n  b\n  c\nd");
        // the start (column 0) stays; the end moves right by 3 indents
        assert_eq!((e.primary, e.secondary), (0, 11));
    }

    #[test]
    fn selection_ending_at_column_zero_leaves_that_line_alone() {
        let text = "a\nb\nc";
        let e = indent(text, 0, 4); // ends at start of 'c'
        assert_eq!(e.text, "  a\n  b\nc");
        assert_eq!(e.secondary, 8); // still at the start of 'c'
    }

    #[test]
    fn selection_keeps_its_direction() {
        let e = indent("ab\ncd", 4, 1); // primary at 'd', anchored inside 'a b'
        assert_eq!(e.text, "  ab\n  cd");
        assert!(e.primary > e.secondary);
    }

    #[test]
    fn shift_tab_removes_up_to_two_spaces() {
        let e = dedent("    fd 1", 6, 6);
        assert_eq!(
            e,
            Edit {
                text: "  fd 1".into(),
                primary: 4,
                secondary: 4
            }
        );
        let e = dedent(" fd 1", 3, 3); // only one space to remove
        assert_eq!(e.text, "fd 1");
        assert_eq!(e.primary, 2);
        let e = dedent("fd 1", 2, 2); // nothing to remove
        assert_eq!(
            e,
            Edit {
                text: "fd 1".into(),
                primary: 2,
                secondary: 2
            }
        );
    }

    #[test]
    fn shift_tab_with_selection_dedents_all_selected_lines() {
        let text = "  a\n    b\nc";
        let e = dedent(text, 0, 9); // lines 0 and 1 (selection ends at the start of 'c')
        assert_eq!(e.text, "a\n  b\nc");
        assert_eq!(e.primary, 0);
        assert_eq!(e.secondary, 5);
    }

    #[test]
    fn works_with_non_ascii_text() {
        let e = indent("é\nü", 0, 3);
        assert_eq!(e.text, "  é\n  ü");
    }

    #[test]
    fn indent_then_dedent_round_trips() {
        let text = "repeat 4:\n  fd 1\n  rt 90\n";
        let a = indent(text, 0, 20);
        let b = dedent(&a.text, a.primary, a.secondary);
        assert_eq!(b.text, text);
    }
}
