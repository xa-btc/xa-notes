use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Dash,
    Quote,
    Bullets,
    Numbers,
    Indent,
    Outdent,
    Enter,
}

struct Edit {
    bytes: Range<usize>,
    text: String,
    cursor: CCursorRange,
}

fn marker(line: &str) -> (Option<Action>, &str) {
    for (prefix, kind) in [
        ("• ", Action::Bullets),
        ("- ", Action::Dash),
        ("* ", Action::Bullets),
        ("> ", Action::Quote),
    ] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return (Some(kind), rest);
        }
    }
    if let Some((digits, rest)) = line.split_once(". ")
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        return (Some(Action::Numbers), rest);
    }
    (None, line)
}

fn paragraph_edit(body: &str, selection: CCursorRange, action: Action) -> Option<Edit> {
    let [lo, hi] = selection.sorted();
    let byte_at = |i| {
        body.char_indices()
            .nth(i)
            .map_or(body.len(), |(pos, _)| pos)
    };
    let start = byte_at(lo.index);
    let end = byte_at(hi.index);
    let first = body[..start].rfind('\n').map_or(0, |i| i + 1);
    // A selection ending at column zero excludes that final paragraph.
    let last = if start < end && body[..end].ends_with('\n') {
        end - 1
    } else {
        body[end..].find('\n').map_or(body.len(), |i| end + i)
    };
    let last = if last > first && body.as_bytes()[last - 1] == b'\r' {
        last - 1
    } else {
        last
    };
    let block = &body[first..last];
    let char_start = body[..first].chars().count();
    if action == Action::Enter {
        if start != end {
            return None;
        }
        let trimmed = block.trim_start_matches([' ', '\t']);
        let indent = &block[..block.len() - trimmed.len()];
        let (kind, rest) = marker(trimmed);
        let kind = kind?;
        if start < first + block.len() - rest.len() {
            return None;
        }
        let (bytes, text, caret) = if rest.trim().is_empty() {
            (first..last, String::new(), char_start)
        } else {
            let next = if kind == Action::Numbers {
                format!(
                    "{}. ",
                    trimmed
                        .split_once('.')?
                        .0
                        .parse::<u64>()
                        .ok()?
                        .checked_add(1)?
                )
            } else {
                trimmed[..trimmed.len() - rest.len()].to_owned()
            };
            let newline = if body[last..].starts_with("\r\n")
                || (last == body.len() && body[..first].ends_with("\r\n"))
            {
                "\r\n"
            } else {
                "\n"
            };
            let text = format!("{newline}{indent}{next}");
            let caret = lo.index + text.chars().count();
            (start..start, text, caret)
        };
        return Some(Edit {
            bytes,
            text,
            cursor: CCursorRange::one(CCursor::new(caret)),
        });
    }
    let remove = block
        .split('\n')
        .all(|line| marker(line.trim_start_matches([' ', '\t'])).0 == Some(action));
    let mut output = String::new();
    for (index, line) in block.split('\n').enumerate() {
        if index > 0 {
            output.push('\n');
        }
        let trimmed = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - trimmed.len()];
        match action {
            Action::Indent => {
                output.push_str("    ");
                output.push_str(line);
            }
            Action::Outdent => {
                let skip = if line.starts_with('\t') {
                    1
                } else {
                    line.bytes().take(4).take_while(|&b| b == b' ').count()
                };
                output.push_str(&line[skip..]);
            }
            Action::Bullets | Action::Dash | Action::Quote | Action::Numbers => {
                output.push_str(indent);
                if !remove {
                    if action == Action::Dash {
                        output.push_str("- ");
                    } else if action == Action::Quote {
                        output.push_str("> ");
                    } else if action == Action::Bullets {
                        output.push_str("• ");
                    } else {
                        output.push_str(&format!("{}. ", index + 1));
                    }
                }
                output.push_str(marker(trimmed).1);
            }
            Action::Enter => unreachable!(),
        }
    }
    if output == block {
        return None;
    }
    let len = output.chars().count();
    let cursor = if start == end {
        let old_len = block.chars().count();
        let relative = lo.index.saturating_sub(char_start);
        CCursorRange::one(CCursor::new(
            char_start + (relative + len).saturating_sub(old_len).min(len),
        ))
    } else {
        CCursorRange::two(CCursor::new(char_start), CCursor::new(char_start + len))
    };
    Some(Edit {
        bytes: first..last,
        text: output,
        cursor,
    })
}

pub fn adjust_alignment(styles: &mut Vec<crate::library::Alignment>, before: &str, after: &str) {
    if styles.is_empty() || before == after {
        return;
    }
    let prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let old = &before.as_bytes()[prefix..];
    let new = &after.as_bytes()[prefix..];
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let breaks = |bytes: &[u8]| bytes.iter().filter(|&&b| b == b'\n').count();
    let line = breaks(&before.as_bytes()[..prefix]);
    if line >= styles.len() {
        return;
    }
    let removed = breaks(&old[..old.len() - suffix]);
    let inserted = breaks(&new[..new.len() - suffix]);
    let end = (line + 1 + removed).min(styles.len());
    let style = styles[line];
    styles.splice(line + 1..end, std::iter::repeat_n(style, inserted));
}

pub fn apply(
    ui: &mut egui::Ui,
    id: egui::Id,
    body: &mut String,
    mut action: Option<Action>,
    continue_list: bool,
) -> bool {
    if continue_list
        && action.is_none()
        && ui.memory(|m| m.has_focus(id))
        && ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::Enter))
    {
        action = Some(Action::Enter);
    }
    let Some(action) = action else { return false };
    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let before = state.cursor.char_range().unwrap_or_default();
    let Some(edit) = paragraph_edit(body, before, action) else {
        return false;
    };
    if action == Action::Enter {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    }
    let mut undo = state.undoer();
    undo.add_undo(&(before, body.clone()));
    body.replace_range(edit.bytes, &edit.text);
    undo.add_undo(&(edit.cursor, body.clone()));
    state.set_undoer(undo);
    state.cursor.set_char_range(Some(edit.cursor));
    state.store(ui.ctx(), id);
    ui.memory_mut(|m| m.request_focus(id));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &mut String, start: usize, end: usize, action: Action) -> CCursorRange {
        let range = CCursorRange::two(CCursor::new(start), CCursor::new(end));
        let edit = paragraph_edit(text, range, action).unwrap();
        text.replace_range(edit.bytes, &edit.text);
        edit.cursor
    }

    #[test]
    fn lists_toggle_and_switch_without_touching_the_next_line_or_crlf() {
        let mut text = String::from("écho\r\n  雪\r\nend");
        let selected = apply(&mut text, 0, 11, Action::Bullets);
        assert_eq!(text, "• écho\r\n  • 雪\r\nend");
        let [a, b] = selected.sorted();
        let selected = apply(&mut text, a.index, b.index, Action::Numbers);
        assert_eq!(text, "1. écho\r\n  2. 雪\r\nend");
        let [a, b] = selected.sorted();
        apply(&mut text, a.index, b.index, Action::Numbers);
        assert_eq!(text, "écho\r\n  雪\r\nend");
    }

    #[test]
    fn enter_continues_and_exits_numbered_list() {
        let mut text = String::from("  9. first\r\nnext");
        let selection = apply(&mut text, 10, 10, Action::Enter);
        assert_eq!(text, "  9. first\r\n  10. \r\nnext");
        apply(
            &mut text,
            selection.primary.index,
            selection.primary.index,
            Action::Enter,
        );
        assert_eq!(text, "  9. first\r\n\r\nnext");
    }

    #[test]
    fn empty_page_and_indent_roundtrip() {
        let mut text = String::new();
        assert_eq!(apply(&mut text, 0, 0, Action::Bullets).primary.index, 2);
        apply(&mut text, 2, 2, Action::Indent);
        assert_eq!(text, "    • ");
        apply(&mut text, 6, 6, Action::Outdent);
        assert_eq!(text, "• ");
    }
}
