use crate::{Notes, Page, files, library::Alignment, paragraph::Action};
use eframe::egui;
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Home,
    View,
}

impl Notes {
    pub fn choose_files(&mut self) {
        if let Some(paths) = rfd::FileDialog::new()
            .set_title("Open text files")
            .pick_files()
        {
            for path in paths {
                self.open_file(&path);
            }
        }
    }

    pub fn open_file(&mut self, path: &Path) {
        if self.store.manages(path) {
            self.file_notice="This file belongs to the active XA Notes library. Use Backups to inspect snapshots.".into();
            return;
        }
        let opened = match files::open(path) {
            Ok(page) => page,
            Err(e) => {
                self.file_notice = format!("Could not open {}: {e}", path.display());
                return;
            }
        };
        let canonical = std::fs::canonicalize(path).ok();
        let existing = self.library.books.iter().enumerate().find_map(|(b, book)| {
            book.sections.iter().enumerate().find_map(|(s, section)| {
                section
                    .pages
                    .iter()
                    .position(|p| {
                        p.link.is_some()
                            && p.source_path.as_deref().is_some_and(|other| {
                                other == path
                                    || canonical.as_ref().is_some_and(|c| {
                                        std::fs::canonicalize(other).ok().as_ref() == Some(c)
                                    })
                            })
                    })
                    .map(|p| (b, s, p))
            })
        });
        if let Some((b, s, p)) = existing {
            let page = &mut self.library.books[b].sections[s].pages[p];
            if !page.link.as_ref().unwrap().pending {
                crate::paragraph::adjust_alignment(&mut page.alignments, &page.body, &opened.body);
                page.body = opened.body;
                page.link = opened.link;
            }
            self.location = (b, s, p);
        } else {
            let (b, s, _) = self.location;
            let pages = &mut self.library.books[b].sections[s].pages;
            pages.push(opened);
            self.location = (b, s, pages.len() - 1);
        }
        self.editor_epoch = self.editor_epoch.wrapping_add(1);
        self.selected = [self.location].into();
        self.query.clear();
        self.mark();
    }

    pub fn ribbon_tabs(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("File", |ui| {
            if ui.button("Open files…    Ctrl+O").clicked() {
                ui.close_menu();
                self.choose_files();
            }
            if ui.button("Save    Ctrl+S").clicked() {
                ui.close_menu();
                self.save();
            }
            let (b, s, p) = self.location;
            let page = &mut self.library.books[b].sections[s].pages[p];
            if page.link.is_some() {
                if ui.button("Keep as notebook copy").clicked() {
                    page.link = None;
                    self.mark();
                    self.save();
                    ui.close_menu();
                }
            } else if let Some(path) = page.source_path.clone() {
                if ui.button("Link this page and save to original…").clicked() {
                    ui.close_menu();
                    self.link_current_page(&path);
                }
                if ui.button("Open original for editing").clicked() {
                    ui.close_menu();
                    self.open_file(&path);
                }
            }
            ui.separator();
            if ui.button("Backups and recovery…").clicked() {
                self.open_recovery();
                ui.close_menu();
            }
        });
        for (tab, name) in [(Tab::Home, "Home"), (Tab::View, "View")] {
            let response = ui
                .selectable_label(self.ribbon_tab == tab && !self.library.ribbon_hidden, name)
                .on_hover_text("Double-click to collapse or expand the ribbon");
            if response.double_clicked() {
                self.library.ribbon_hidden = !self.ribbon_was_hidden;
                self.mark();
            } else if response.clicked() {
                self.ribbon_was_hidden = self.library.ribbon_hidden;
                if self.library.ribbon_hidden {
                    self.library.ribbon_hidden = false;
                    self.mark();
                }
            }
            if response.clicked() {
                self.ribbon_tab = tab;
            }
        }
    }

    fn link_current_page(&mut self, path: &Path) {
        if self.store.manages(path) {
            self.file_notice = "This file is managed by the active notebook library.".into();
            return;
        }
        let canonical = path.canonicalize().ok();
        if self
            .library
            .books
            .iter()
            .flat_map(|b| &b.sections)
            .flat_map(|s| &s.pages)
            .any(|p| {
                p.link.is_some()
                    && p.source_path.as_deref().is_some_and(|other| {
                        other == path
                            || canonical.as_ref().is_some_and(|target| {
                                other.canonicalize().ok().as_ref() == Some(target)
                            })
                    })
            })
        {
            self.file_notice = "Another page already edits this file. Use Open original for editing to switch to it.".into();
            return;
        }
        let disk = match files::open(path) {
            Ok(disk) => disk,
            Err(e) => {
                self.file_notice = format!("Could not link {}: {e}", path.display());
                return;
            }
        };
        let (b, s, p) = self.location;
        let page = &mut self.library.books[b].sections[s].pages[p];
        if page.body.replace("\r\n","\n")!=disk.body.replace("\r\n","\n") &&
            rfd::MessageDialog::new().set_title("Save notebook edits to the original file?")
            .set_description(format!("Replace the contents of {} with this page's text? Future edits will autosave to this file.",path.display()))
            .set_buttons(rfd::MessageButtons::YesNo).show()!=rfd::MessageDialogResult::Yes {return;}
        files::link_draft(page, disk);
        self.mark();
        self.save();
    }

    pub fn ribbon(&mut self, ui: &mut egui::Ui) {
        let (b, s, p) = self.location;
        let page = &mut self.library.books[b].sections[s].pages[p];
        let mut changed = false;
        let height = (ui.text_style_height(&egui::TextStyle::Button)
            + 2.0 * ui.spacing().button_padding.y)
            .ceil()
            .max(26.0);
        ui.spacing_mut().interact_size.y = height;
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.horizontal_wrapped(|ui| {
            match self.ribbon_tab {
                Tab::Home => {
                    ui.horizontal(|ui| {
                        if let Some(action) = list_button(ui) {
                            self.format_action = Some(action);
                        }
                        for (increase, action) in [(false, Action::Outdent), (true, Action::Indent)]
                        {
                            if indent_button(ui, increase).clicked() {
                                self.format_action = Some(action);
                            }
                        }
                        ui.separator();
                        let range = egui::TextEdit::load_state(
                            ui.ctx(),
                            egui::Id::new(("body", self.editor_epoch, b, s, p)),
                        )
                        .and_then(|state| state.cursor.char_range())
                        .unwrap_or_default();
                        let [lo, hi] = range.sorted();
                        let first = page
                            .body
                            .chars()
                            .take(lo.index)
                            .filter(|c| *c == '\n')
                            .count();
                        let last = page
                            .body
                            .chars()
                            .take(hi.index.saturating_sub(usize::from(hi.index > lo.index)))
                            .filter(|c| *c == '\n')
                            .count();
                        let current = page.alignments.get(first).copied().unwrap_or_default();
                        for value in [Alignment::Left, Alignment::Center, Alignment::Right] {
                            if alignment_button(ui, value, current == value).clicked() {
                                if page.alignments.len() <= last {
                                    page.alignments.resize(last + 1, Alignment::Left);
                                }
                                page.alignments[first..=last].fill(value);
                                while page.alignments.last() == Some(&Alignment::Left) {
                                    page.alignments.pop();
                                }
                                changed = true;
                            }
                        }
                    });
                }
                Tab::View => {
                    changed |= ui
                        .selectable_value(&mut self.library.vertical_tabs, false, "Horizontal tabs")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut self.library.vertical_tabs, true, "Vertical tabs")
                        .changed();
                    if !self.library.vertical_tabs {
                        ui.separator();
                        ui.label("Page list");
                        changed |= ui
                            .selectable_value(&mut self.library.horizontal_pages_left, true, "Left")
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut self.library.horizontal_pages_left,
                                false,
                                "Right",
                            )
                            .changed();
                    }
                }
            }
            ui.separator();
            let mut code = page.is_code(self.library.code_view);
            if ui.toggle_value(&mut code, "Code view").changed() {
                self.library.code_view = Some(code);
                changed = true;
            }
            if self.library.code_view.is_some()
                && ui
                    .button("Auto")
                    .on_hover_text("Choose code view by filename on all pages")
                    .clicked()
            {
                self.library.code_view = None;
                changed = true;
            }
            changed |= ui
                .toggle_value(&mut self.library.word_wrap, "Word wrap")
                .changed();
        });
        if changed {
            self.mark();
        }
    }
}

fn list_button(ui: &mut egui::Ui) -> Option<Action> {
    let popup = ui.make_persistent_id("paragraph list styles");
    let open = ui.memory(|m| m.is_popup_open(popup));
    let button = ui
        .add(
            egui::Button::new("")
                .selected(open)
                .min_size(egui::vec2(38.0, ui.spacing().interact_size.y)),
        )
        .on_hover_text("List styles");
    button.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "List styles")
    });
    let center = button.rect.center();
    let ink = ui.style().interact_selectable(&button, open).fg_stroke;
    for y in [-5.0, 0.0, 5.0] {
        ui.painter()
            .circle_filled(center + egui::vec2(-11.0, y), 1.4, ink.color);
        ui.painter()
            .hline(center.x - 7.0..=center.x + 3.0, center.y + y, ink);
    }
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            center + egui::vec2(7., -2.),
            center + egui::vec2(13., -2.),
            center + egui::vec2(10., 2.),
        ],
        ink.color,
        egui::Stroke::NONE,
    ));
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    egui::popup_below_widget(
        ui,
        popup,
        &button,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(155.0);
            let mut selected = None;
            for (label, action) in [
                ("•   Bulleted list", Action::Bullets),
                ("–   Dash list", Action::Dash),
                ("1.  Numbered list", Action::Numbers),
                (">   Discord block quote", Action::Quote),
            ] {
                if ui.button(label).clicked() {
                    selected = Some(action);
                }
            }
            selected
        },
    )
    .flatten()
}

fn alignment_button(ui: &mut egui::Ui, alignment: Alignment, selected: bool) -> egui::Response {
    let label = match alignment {
        Alignment::Left => "Align left",
        Alignment::Center => "Center align",
        Alignment::Right => "Align right",
    };
    let response = ui.add(
        egui::Button::new("")
            .selected(selected)
            .min_size(egui::vec2(28.0, ui.spacing().interact_size.y)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    let center = response.rect.center();
    let stroke = ui
        .style()
        .interact_selectable(&response, selected)
        .fg_stroke;
    for (y, width) in [(-6.0, 16.0), (-2.0, 10.0), (2.0, 16.0), (6.0, 10.0)] {
        let left = center.x
            + match alignment {
                Alignment::Left => -8.0,
                Alignment::Center => -width / 2.0,
                Alignment::Right => 8.0 - width,
            };
        ui.painter()
            .hline(left..=left + width, center.y + y, stroke);
    }
    response.on_hover_text(label)
}

fn indent_button(ui: &mut egui::Ui, increase: bool) -> egui::Response {
    let label = if increase {
        "Increase indent"
    } else {
        "Decrease indent"
    };
    let response =
        ui.add(egui::Button::new("").min_size(egui::vec2(28.0, ui.spacing().interact_size.y)));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let center = response.rect.center();
    let ink = ui.style().interact(&response).fg_stroke;
    for y in [-6.0, -2.0, 2.0, 6.0] {
        let left = if y == -6.0 || y == 6.0 { -8.0 } else { 0.0 };
        ui.painter()
            .hline(center.x + left..=center.x + 8.0, center.y + y, ink);
    }
    let (base, tip) = if increase { (-8.0, -3.0) } else { (-3.0, -8.0) };
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            center + egui::vec2(base, -3.0),
            center + egui::vec2(tip, 0.0),
            center + egui::vec2(base, 3.0),
        ],
        egui::Color32::from_rgb(137, 184, 255),
        egui::Stroke::NONE,
    ));
    response.on_hover_text(label)
}

pub fn fixed_font(page: &Page, code_view: Option<bool>) -> bool {
    page.is_code(code_view)
        || page
            .body
            .chars()
            .any(|c| ('\u{2500}'..='\u{259f}').contains(&c))
        || (code_view.is_none() && page.source_path.is_some())
}

pub fn layout(
    ui: &egui::Ui,
    text: &str,
    width: f32,
    language: Option<&str>,
    style: &egui::TextStyle,
    alignments: &[Alignment],
    wrap: bool,
) -> std::sync::Arc<egui::Galley> {
    use egui_extras::syntax_highlighting::{CodeTheme, highlight};
    let font = style.resolve(ui.style());
    let mut job = if let Some(language) = language {
        highlight(
            ui.ctx(),
            ui.style(),
            &CodeTheme::dark(font.size),
            text,
            language,
        )
    } else {
        egui::text::LayoutJob::simple(text.to_owned(), font, ui.visuals().text_color(), width)
    };
    crate::links::style_links(&mut job, ui.visuals().hyperlink_color);
    job.wrap.max_width = if wrap { width } else { f32::INFINITY };
    let mut galley = ui.fonts(|f| f.layout_job(job));
    if !alignments.is_empty() && width.is_finite() {
        let g = std::sync::Arc::make_mut(&mut galley);
        let canvas = width.max(g.rect.width());
        g.mesh_bounds = egui::Rect::NOTHING;
        let mut paragraph = 0;
        for row in &mut g.rows {
            let alignment = alignments.get(paragraph).copied().unwrap_or_default();
            paragraph += usize::from(row.ends_with_newline);
            let spare = (canvas - row.rect.width()).max(0.);
            let dx = if matches!(alignment, Alignment::Center) {
                spare * 0.5
            } else if alignment == Alignment::Right {
                spare
            } else {
                0.
            };
            let offset = egui::vec2(dx, 0.);
            row.rect = row.rect.translate(offset);
            for glyph in &mut row.glyphs {
                glyph.pos.x += dx;
            }
            row.visuals.mesh.translate(offset);
            row.visuals.mesh_bounds = row.visuals.mesh_bounds.translate(offset);
            g.mesh_bounds = g.mesh_bounds.union(row.visuals.mesh_bounds);
        }
        g.rect.max.x = canvas;
    }
    galley
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_ribbon_button_frames_share_top_and_bottom_edges() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        notes.library.code_view = Some(true);
        notes.library.word_wrap = true;
        let ctx = egui::Context::default();
        ctx.set_theme(egui::ThemePreference::Dark);
        for scale in [1.0, 1.25, 1.5] {
            ctx.set_pixels_per_point(scale);
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.spacing_mut().button_padding = egui::vec2(9., 5.);
                    notes.ribbon(ui);
                });
            });
            let frames: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    if let egui::Shape::Rect(frame) = &shape.shape
                        && frame.rect.width() > 18.
                        && frame.rect.width() < 130.
                        && frame.rect.height() > 10.
                    {
                        Some(frame.rect)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(frames.len(), 9, "{frames:?}");
            for rect in &frames[1..] {
                assert_eq!(
                    rect.y_range(),
                    frames[0].y_range(),
                    "scale {scale}: {frames:?}"
                );
            }
        }
    }

    #[test]
    fn recognized_filenames_render_highlighted_code_and_keep_text_intact() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for (ext, text) in [
                    ("json", "{\"answer\": 42}"),
                    ("md", "# Heading\n**bold**"),
                    ("lua", "local n = 42"),
                    ("html", "<b>hello</b>"),
                    ("bat", "@echo off\nset x=42"),
                ] {
                    let p = Page {
                        title: format!("test.{ext}"),
                        ..Page::default()
                    };
                    assert!(p.is_code(None));
                    let g = layout(
                        ui,
                        text,
                        200.,
                        Some(ext),
                        &egui::TextStyle::Monospace,
                        &[],
                        false,
                    );
                    assert_eq!(g.job.text, text);
                    assert!(
                        g.job.sections.len() > 1,
                        "missing {ext} syntax highlighting"
                    );
                }
                let g = layout(
                    ui,
                    "a\nb\nc",
                    200.,
                    None,
                    &egui::TextStyle::Body,
                    &[Alignment::Left, Alignment::Center, Alignment::Right],
                    true,
                );
                assert!(
                    g.rows[0].rect.left() < g.rows[1].rect.left()
                        && g.rows[1].rect.left() < g.rows[2].rect.left()
                );
            });
        });
    }
}
