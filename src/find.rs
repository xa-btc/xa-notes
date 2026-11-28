use crate::{library::Page, paragraph};
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
};
use regex::RegexBuilder;
use std::ops::Range;

#[derive(Default)]
pub struct Find {
    open: bool,
    replace: bool,
    focus: bool,
    needle: String,
    replacement: String,
    case_sensitive: bool,
    owner: Option<egui::Id>,
    active: Option<Range<usize>>,
    message: String,
    pub reveal: bool,
}

fn byte_at(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(b, _)| b)
}
fn char_range(text: &str, r: Range<usize>) -> CCursorRange {
    let start = text[..r.start].chars().count();
    CCursorRange::two(
        CCursor::new(start),
        CCursor::new(start + text[r].chars().count()),
    )
}
#[derive(Copy, Clone, PartialEq)]
enum Command {
    Next,
    Previous,
    Replace,
    All,
}

impl Find {
    pub fn show_for(&mut self, ctx: &egui::Context, id: egui::Id, text: &str, replace: bool) {
        self.open = true;
        self.replace = replace;
        self.focus = true;
        self.active = None;
        self.message.clear();
        self.owner = Some(id);
        if let Some(range) = egui::TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range())
        {
            let [lo, hi] = range.sorted();
            if hi.index > lo.index {
                self.needle = text[byte_at(text, lo.index)..byte_at(text, hi.index)].into();
            }
        }
    }

    pub fn highlight(&self, text: &str) -> Option<CCursorRange> {
        let r = self.active.clone()?;
        (self.open && text.get(r.clone()).is_some()).then(|| char_range(text, r))
    }

    fn run(&mut self, ctx: &egui::Context, id: egui::Id, page: &mut Page, cmd: Command) -> bool {
        if self.needle.is_empty() {
            return false;
        }
        let Ok(pattern) = RegexBuilder::new(&regex::escape(&self.needle))
            .case_insensitive(!self.case_sensitive)
            .build()
        else {
            self.message = "Search text is too long".into();
            return false;
        };
        let ranges: Vec<_> = pattern.find_iter(&page.body).map(|m| m.range()).collect();
        if ranges.is_empty() {
            self.message = "No matches".into();
            self.active = None;
            return false;
        }
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let old_cursor = state.cursor.char_range().unwrap_or_default();
        let anchor = byte_at(&page.body, old_cursor.sorted()[0].index);
        let current = self.active.as_ref().and_then(|r| {
            ranges
                .binary_search_by_key(&r.start, |m| m.start)
                .ok()
                .filter(|&i| &ranges[i] == r)
        });
        let index = match cmd {
            Command::Previous => current
                .unwrap_or_else(|| ranges.partition_point(|r| r.start < anchor))
                .checked_sub(1)
                .unwrap_or(ranges.len() - 1),
            Command::Next => current
                .map(|i| (i + 1) % ranges.len())
                .unwrap_or_else(|| ranges.partition_point(|r| r.start < anchor) % ranges.len()),
            _ => current
                .unwrap_or_else(|| ranges.partition_point(|r| r.start < anchor) % ranges.len()),
        };
        let mut matched = ranges[index].clone();
        let changing = matches!(cmd, Command::Replace | Command::All);
        if changing {
            let before = page.body.clone();
            if cmd == Command::All {
                page.body = pattern
                    .replace_all(&before, regex::NoExpand(&self.replacement))
                    .into_owned();
                matched = ranges[0].clone();
                self.message = format!("Replaced {} matches", ranges.len());
            } else {
                page.body.replace_range(matched.clone(), &self.replacement);
                self.message = "Replaced one match".into();
            }
            matched.end = matched.start + self.replacement.len();
            paragraph::adjust_alignment(&mut page.alignments, &before, &page.body);
            let mut undo = state.undoer();
            undo.add_undo(&(old_cursor, before));
            undo.add_undo(&(
                char_range(&page.body, matched.end..matched.end),
                page.body.clone(),
            ));
            state.set_undoer(undo);
            if let Some(link) = &mut page.link {
                link.pending = true;
            }
            matched.start = matched.end;
            self.active = None;
        } else {
            self.message = format!("{} of {}", index + 1, ranges.len());
            self.active = Some(matched.clone());
        }
        state
            .cursor
            .set_char_range(Some(char_range(&page.body, matched)));
        state.store(ctx, id);
        self.reveal = true;
        changing
    }

    pub fn window(&mut self, ctx: &egui::Context, id: egui::Id, page: &mut Page) -> bool {
        if !self.open {
            return false;
        }
        if self.owner != Some(id) {
            self.owner = Some(id);
            self.active = None;
            self.message.clear();
        }
        let mut open = true;
        let mut cmd = None;
        egui::Window::new(if self.replace {
            "Replace in page"
        } else {
            "Find in page"
        })
        .id("find window".into())
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .default_pos(egui::pos2(380., 85.))
        .show(ctx, |ui| {
            ui.label(page.display_title());
            let field = ui.add(egui::TextEdit::singleline(&mut self.needle).hint_text("Find text"));
            if self.focus {
                field.request_focus();
                self.focus = false;
            }
            if field.changed() {
                self.active = None;
                self.message.clear();
            }
            let mut enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if self.replace {
                let replacement = ui.add(
                    egui::TextEdit::singleline(&mut self.replacement).hint_text("Replace with"),
                );
                enter |= replacement.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            }
            if ui
                .checkbox(&mut self.case_sensitive, "Match case")
                .changed()
            {
                self.active = None;
                self.message.clear();
            }
            ui.add_enabled_ui(!self.needle.is_empty(), |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Previous").clicked() {
                        cmd = Some(Command::Previous);
                    }
                    if ui.button("Next").clicked() || enter {
                        cmd = Some(Command::Next);
                    }
                    if self.replace {
                        if ui.button("Replace").clicked() {
                            cmd = Some(Command::Replace);
                        }
                        if ui.button("Replace all").clicked() {
                            cmd = Some(Command::All);
                        }
                    }
                })
            });
            if enter {
                field.request_focus();
            }
            if !self.message.is_empty() {
                ui.small(&self.message);
            }
        });
        self.open =
            open && !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if !self.open {
            ctx.memory_mut(|m| m.request_focus(id));
            self.active = None;
            return false;
        }
        cmd.is_some_and(|c| self.run(ctx, id, page, c))
    }

    pub fn edited(&mut self) {
        self.active = None;
        self.message.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replace_all_in_a_linked_page_is_literal_and_undoable() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.json");
        std::fs::write(&file, "{\r\n  X.x x.X\r\n}").unwrap();
        let mut page = crate::files::open(&file).unwrap();
        let before = page.body.clone();
        let ctx = egui::Context::default();
        let id = "editor".into();
        let mut find = Find {
            needle: "x.x".into(),
            replacement: "$1".into(),
            ..Default::default()
        };
        assert!(find.run(&ctx, id, &mut page, Command::All));
        assert_eq!(page.body, "{\n  $1 $1\n}");
        let state = egui::TextEdit::load_state(&ctx, id).unwrap();
        assert_eq!(
            state
                .undoer()
                .undo(&(state.cursor.char_range().unwrap(), page.body.clone()))
                .unwrap()
                .1,
            before
        );
        crate::files::flush(&mut page).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"{\r\n  $1 $1\r\n}");
    }
}
