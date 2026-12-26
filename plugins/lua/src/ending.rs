//! Enter after `function`, `if … then`, `for … do`, `while … do`, `do` and `repeat`
//! writes what closes the block too: `end`, `end)` for a function passed in a call, or
//! `until`.

use daedalus_ui::editor::Editor;
use daedalus_ui::egui::{Event, Key, Modifiers, Ui};
use daedalus_ui::ide::Ide;
use daedalus_ui::platform::text::{Caret, Carets, Edit, EditKind};

use crate::languages::closer;

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// Is the block already closed? Its body is the lines deeper than it; the first line
/// back at its indent (or less) closes it when it is an `end` (or `until`) at the same
/// indent.
fn closed(lines: &[String], at: usize, indent: &str) -> bool {
    for l in lines.iter().skip(at + 1) {
        if l.trim().is_empty() {
            continue;
        }
        let i = indent_of(l);
        if i.len() > indent.len() {
            continue;
        }
        let word = l.trim_start();
        let starts = |w: &str| {
            word == w
                || word
                    .strip_prefix(w)
                    .is_some_and(|rest| rest.starts_with(|c: char| !(c.is_alphanumeric() || c == '_')))
        };
        return i == indent && (starts("end") || starts("until"));
    }
    false
}

/// What to write for Enter at the end of `line`, the caret after the first part:
/// `None` when no `end` is wanted.
pub fn on_enter(lines: &[String], at: usize, unit: &str) -> Option<(String, String)> {
    let line = lines.get(at)?;
    let close = closer(line)?;
    let indent = indent_of(line);
    if closed(lines, at, indent) {
        return None;
    }
    Some((format!("\n{indent}{unit}"), format!("\n{indent}{close}")))
}

/// The lines around the caret, enough to see whether the block is already closed.
fn lines_near(ed: &Editor, line: usize) -> Vec<String> {
    let last = ed.buffer.len_lines().min(line + 200);
    (0..last)
        .map(|i| {
            if i < line {
                String::new()
            } else {
                ed.buffer.line_text(i)
            }
        })
        .collect()
}

pub fn keys(ui: &mut Ui, ed: &mut Editor, ide: &mut Ide) {
    let lua_file = ed.language.as_ref().is_some_and(|l| l.id == "lua");
    if !lua_file || ed.completing.is_some() || ed.carets.count() != 1 {
        return;
    }
    let caret = ed.carets.primary();
    if caret.has_selection() || !ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.is_none()) {
        return;
    }
    // Text typed in the same frame before the Enter is not in the line yet: the editor
    // takes this Enter as usual then, or the text would land after the new lines.
    if ui.input(|i| comes_before_enter(&i.events)) {
        return;
    }
    let (line, col) = ed.buffer.line_col(caret.head);
    let text = ed.buffer.line_text(line);
    // Only at the end of the line: Enter inside it splits it as usual. Columns count
    // characters, not bytes.
    if !text.chars().skip(col).all(char::is_whitespace) {
        return;
    }
    let lines = lines_near(ed, line);
    let unit = match ed.language.as_ref().map_or(4, |l| l.indent) {
        0 => "\t".to_string(),
        n => " ".repeat(n),
    };
    let Some((first, rest)) = on_enter(&lines, line, &unit) else {
        return;
    };
    if !ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        return;
    }
    let at = ed.buffer.pos(line, text.trim_end().chars().count());
    let end_of_line = ed.buffer.pos(line, text.chars().count());
    let to = at + first.chars().count();
    let syntaxes = ide.syntaxes.clone();
    ed.edit(&syntaxes, |b, c, _| {
        b.apply(
            vec![Edit::new(at..end_of_line, format!("{first}{rest}"))],
            c,
            EditKind::Typing,
        );
        *c = Carets::one(Caret::at(to));
    });
}

/// Does text, or another key, come before the first Enter?
fn comes_before_enter(events: &[Event]) -> bool {
    events
        .iter()
        .take_while(|e| {
            !matches!(
                e,
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                }
            )
        })
        .any(|e| matches!(e, Event::Text(_) | Event::Paste(_) | Event::Key { pressed: true, .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn text_before_enter_leaves_the_enter_alone() {
        assert!(!comes_before_enter(&[key(Key::Enter)]));
        assert!(!comes_before_enter(&[key(Key::Enter), Event::Text("0".into())]));
        assert!(comes_before_enter(&[Event::Text("0".into()), key(Key::Enter)]));
        assert!(comes_before_enter(&[key(Key::Backspace), key(Key::Enter)]));
    }

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn an_end_is_written_once() {
        let l = lines("local Cart = {}\nfunction Cart:total()");
        assert_eq!(on_enter(&l, 1, "  "), Some(("\n  ".into(), "\nend".into())));
        let l = lines("function Cart:total()\n  if x then\n  end");
        assert_eq!(on_enter(&l, 0, "  "), Some(("\n  ".into(), "\nend".into())));
        assert_eq!(on_enter(&l, 1, "  "), None);
        let l = lines("for i = 1, 3 do\n  print(i)\nend");
        assert_eq!(on_enter(&l, 0, "  "), None, "its body and end are below");
        let l = lines("describe('Cart', function()\n  it('adds', function()");
        assert_eq!(on_enter(&l, 1, "  "), Some(("\n    ".into(), "\n  end)".into())));
        let l = lines("repeat");
        assert_eq!(on_enter(&l, 0, "  "), Some(("\n  ".into(), "\nuntil ".into())));
        let l = lines("repeat\n  n = n - 1\nuntil n == 0");
        assert_eq!(on_enter(&l, 0, "  "), None);
        let l = lines("x = 1");
        assert_eq!(on_enter(&l, 0, "  "), None);
        let l = lines("if a then\nending = 1");
        assert!(on_enter(&l, 0, "  ").is_some(), "ending is not end");
    }
}
