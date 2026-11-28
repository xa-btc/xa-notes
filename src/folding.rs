use eframe::egui::{self, text::CCursor};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Default)]
pub struct Folds {
    owner: Option<egui::Id>,
    lua: bool,
    text: String,
    blocks: BTreeMap<usize, usize>,
    closed: BTreeSet<usize>,
}
#[derive(Copy, Clone, PartialEq)]
enum Terminator {
    Brace,
    End,
    Until,
}

fn lua_delimiter(bytes: &[u8]) -> Option<usize> {
    if bytes.first() != Some(&b'[') {
        return None;
    }
    let n = bytes[1..].iter().take_while(|&&b| b == b'=').count();
    (bytes.get(n + 1) == Some(&b'[')).then_some(n)
}
fn blocks(text: &str, lua: bool) -> BTreeMap<usize, usize> {
    let mut found = BTreeMap::new();
    let mut stack = Vec::new();
    let mut quote = None;
    let mut block_comment = false;
    let mut long = None;
    for (line_no, line) in text.lines().enumerate() {
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let rest = &bytes[i..];
            let c = rest[0];
            if let Some(n) = long {
                if c == b']'
                    && rest
                        .get(1..1 + n)
                        .is_some_and(|s| s.iter().all(|&b| b == b'='))
                    && rest.get(1 + n) == Some(&b']')
                {
                    long = None;
                    i += n + 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if block_comment {
                if rest.starts_with(b"*/") {
                    block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if let Some(q) = quote {
                if c == b'\\' {
                    i += 2;
                    continue;
                }
                if c == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if lua && rest.starts_with(b"--") {
                if let Some(n) = lua_delimiter(&rest[2..]) {
                    long = Some(n);
                    i += n + 4;
                    continue;
                }
                break;
            }
            if lua && let Some(n) = lua_delimiter(rest) {
                long = Some(n);
                i += n + 2;
                continue;
            }
            if !lua && rest.starts_with(b"//") {
                break;
            }
            if !lua && rest.starts_with(b"/*") {
                block_comment = true;
                i += 2;
                continue;
            }
            if matches!(c, b'"' | b'\'' | b'`') {
                quote = Some(c);
                i += 1;
                continue;
            }
            let mut close = None;
            if c == b'{' {
                stack.push((Terminator::Brace, line_no));
            } else if c == b'}' {
                close = Some(Terminator::Brace);
            } else if lua && (c.is_ascii_alphanumeric() || c == b'_') {
                let n = rest
                    .iter()
                    .take_while(|&&b| b.is_ascii_alphanumeric() || b == b'_')
                    .count();
                match &rest[..n] {
                    b"function" | b"if" | b"do" => stack.push((Terminator::End, line_no)),
                    b"repeat" => stack.push((Terminator::Until, line_no)),
                    b"end" => close = Some(Terminator::End),
                    b"until" => close = Some(Terminator::Until),
                    _ => {}
                }
                i += n - 1;
            }
            if let Some(end) = close
                && stack.last().is_some_and(|(e, _)| *e == end)
            {
                let (_, start) = stack.pop().unwrap();
                if start < line_no {
                    found.insert(start, line_no);
                }
            }
            i += 1;
        }
        if quote != Some(b'`') && !line.ends_with('\\') {
            quote = None;
        }
    }
    found
}

impl Folds {
    pub fn text_for_layout(&self) -> &str {
        &self.text
    }
    pub fn refresh(&mut self, id: egui::Id, body: &str, language: &str) {
        let lua = language == "lua";
        if self.owner != Some(id) || self.text != body || self.lua != lua {
            let next = blocks(body, lua);
            if self.owner == Some(id) && self.lua == lua && !self.closed.is_empty() {
                let prefix = self
                    .text
                    .lines()
                    .zip(body.lines())
                    .take_while(|(a, b)| a == b)
                    .count();
                let old_count = self.text.lines().count();
                let new_count = body.lines().count();
                let suffix = self
                    .text
                    .lines()
                    .rev()
                    .zip(body.lines().rev())
                    .take(old_count.min(new_count) - prefix)
                    .take_while(|(a, b)| a == b)
                    .count();
                self.closed = self
                    .closed
                    .iter()
                    .filter_map(|&start| {
                        let end = self.blocks[&start];
                        let mapped = if end < prefix {
                            start
                        } else if start >= old_count - suffix {
                            new_count - (old_count - start)
                        } else {
                            return None;
                        };
                        (next.get(&mapped) == Some(&(mapped + (end - start)))).then_some(mapped)
                    })
                    .collect();
            } else {
                self.closed.clear();
            }
            self.owner = Some(id);
            self.lua = lua;
            self.text.clear();
            self.text.push_str(body);
            self.blocks = next;
        }
    }
    pub fn expand(&mut self) {
        self.closed.clear();
    }
    fn hidden(&self, line: usize) -> bool {
        self.closed.range(..line).any(|s| line <= self.blocks[s])
    }
    pub fn compress(&self, galley: &mut Arc<egui::Galley>) {
        if self.closed.is_empty() {
            return;
        }
        let g = Arc::make_mut(galley);
        let mut line = 0;
        let mut removed = 0.;
        g.mesh_bounds = egui::Rect::NOTHING;
        for row in &mut g.rows {
            let offset = egui::vec2(0., -removed);
            row.rect = row.rect.translate(offset);
            for glyph in &mut row.glyphs {
                glyph.pos += offset;
            }
            if self.hidden(line) {
                removed += row.rect.height();
                row.rect.max.y = row.rect.min.y;
                row.visuals = Default::default();
            } else {
                row.visuals.mesh.translate(offset);
                row.visuals.mesh_bounds = row.visuals.mesh_bounds.translate(offset);
                g.mesh_bounds = g.mesh_bounds.union(row.visuals.mesh_bounds);
            }
            line += usize::from(row.ends_with_newline);
        }
        g.rect.max.y -= removed;
    }

    pub fn gutter(&mut self, ui: &mut egui::Ui, left: f32, out: &egui::text_edit::TextEditOutput) {
        let mut line = 0;
        let mut head = true;
        let mut index = 0;
        for row in &out.galley.rows {
            if head && self.blocks.contains_key(&line) && !self.hidden(line) {
                let center = egui::pos2(left + 8., out.galley_pos.y + row.rect.center().y);
                let rect = egui::Rect::from_center_size(
                    center,
                    egui::vec2(15., row.rect.height().min(16.)),
                );
                if ui.is_rect_visible(rect) {
                    let response = ui.interact(
                        rect,
                        out.response.id.with(("fold", line)),
                        egui::Sense::click(),
                    );
                    let closed = self.closed.contains(&line);
                    let stroke = ui.style().interact(&response).fg_stroke;
                    ui.painter()
                        .rect_stroke(rect.shrink(1.), 2., stroke, egui::StrokeKind::Inside);
                    ui.painter()
                        .hline(center.x - 3.5..=center.x + 3.5, center.y, stroke);
                    if closed {
                        ui.painter()
                            .vline(center.x, center.y - 3.5..=center.y + 3.5, stroke);
                    }
                    if response
                        .on_hover_text(if closed {
                            "Expand block"
                        } else {
                            "Collapse block"
                        })
                        .clicked()
                    {
                        if closed {
                            self.closed.remove(&line);
                        } else {
                            self.closed.insert(line);
                            let mut state = out.state.clone();
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::one(CCursor::new(
                                    index,
                                ))));
                            state.store(ui.ctx(), out.response.id);
                        }
                        ui.ctx().request_repaint();
                        break;
                    }
                }
            }
            head = row.ends_with_newline;
            line += usize::from(head);
            index += row.glyphs.len() + usize::from(head);
        }
        // Keyboard navigation into a folded range reveals the destination.
        if out.response.has_focus()
            && let Some(cursor) = out.cursor_range
            && self.hidden(cursor.primary.pcursor.paragraph)
            && ui.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
            })
        {
            self.closed.retain(|s| {
                !(cursor.primary.pcursor.paragraph > *s
                    && cursor.primary.pcursor.paragraph <= self.blocks[s])
            });
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignores_literals_and_comments_and_pairs_nested_blocks() {
        assert_eq!(
            blocks("{\n\"test\": \"{\", // }\n\"inner\": {\n}\n}", false),
            [(0, 4), (2, 3)].into()
        );
        assert_eq!(
            blocks(
                "local function f()\n--[[end]]\nif x then\nprint([=[end {]=])\nend\nend",
                true
            ),
            [(0, 5), (2, 4)].into()
        );
    }
}
