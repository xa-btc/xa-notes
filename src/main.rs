#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod actions;
mod files;
mod find;
mod folding;
mod history;
mod library;
mod links;
mod paragraph;
mod pictures;
mod ribbon;
use actions::Dialog;
use eframe::egui::{self, Color32, RichText, ScrollArea, TextEdit};
use library::{Book, DeleteTarget, Library, Location, Page, Section, Selection, Store};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

struct Notes {
    store: Store,
    library: Library,
    location: Location,
    selected: Selection,
    pending_drop: Option<(Selection, (usize, usize), usize)>,
    query: String,
    dirty: Option<Instant>,
    first_dirty: Option<Instant>,
    history: history::History,
    dialog: Option<Dialog>,
    editor_epoch: u64,
    ribbon_tab: ribbon::Tab,
    ribbon_was_hidden: bool,
    format_action: Option<paragraph::Action>,
    file_notice: String,
    find: find::Find,
    folds: folding::Folds,
    external_job: Option<std::sync::mpsc::Receiver<String>>,
    pending_external: Option<&'static str>,
    external_status: String,
    error: String,
}

fn label(value: &str, fallback: &str) -> String {
    if value.trim().is_empty() {
        fallback.into()
    } else {
        value.into()
    }
}

impl Notes {
    fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let (store, mut library) = Store::open(path.into())?;
        let mut history = history::History::new(path);
        let _ = history.capture("session", &library);
        let mut notices = Vec::new();
        for page in library
            .books
            .iter_mut()
            .flat_map(|b| &mut b.sections)
            .flat_map(|s| &mut s.pages)
        {
            let Some(link) = &page.link else { continue };
            let Some(source) = &page.source_path else {
                continue;
            };
            if link.pending {
                notices.push(format!(
                    "{} has pending file edits. Use File → Save to retry.",
                    source.display()
                ));
                continue;
            }
            match files::open(source) {
                Ok(fresh) => {
                    paragraph::adjust_alignment(&mut page.alignments, &page.body, &fresh.body);
                    page.body = fresh.body;
                    page.link = fresh.link;
                }
                Err(e) => notices.push(format!("{}: {e}", source.display())),
            }
        }
        Ok(Self {
            first_dirty: None,
            history,
            dialog: None,
            editor_epoch: 0,
            ribbon_tab: ribbon::Tab::Home,
            ribbon_was_hidden: false,
            format_action: None,
            file_notice: notices.join("\n"),
            find: Default::default(),
            folds: Default::default(),
            external_job: None,
            pending_external: None,
            external_status: String::new(),
            store,
            library,
            location: (0, 0, 0),
            selected: [(0, 0, 0)].into(),
            pending_drop: None,
            query: String::new(),
            dirty: None,
            error: String::new(),
        })
    }

    fn mark(&mut self) {
        let now = Instant::now();
        self.first_dirty.get_or_insert(now);
        self.dirty = Some(now);
    }

    fn save(&mut self) {
        match self.store.save(&self.library) {
            Ok(()) => {
                let mut touched = false;
                let mut failures = Vec::new();
                for page in self
                    .library
                    .books
                    .iter_mut()
                    .flat_map(|b| &mut b.sections)
                    .flat_map(|s| &mut s.pages)
                {
                    if page.link.as_ref().is_some_and(|l| l.pending) {
                        match files::flush(page) {
                            Ok(()) => touched = true,
                            Err(e) => failures.push(format!(
                                "{}: {e}",
                                page.source_path
                                    .as_deref()
                                    .unwrap_or_else(|| std::path::Path::new(&page.title))
                                    .display()
                            )),
                        }
                    }
                }
                self.file_notice = failures.join("\n");
                if touched && let Err(e) = self.store.save(&self.library) {
                    self.error = e.to_string();
                    return;
                }
                self.dirty = None;
                self.first_dirty = None;
                if self.history.scheduled(&self.library) {
                    self.external_backup("hourly");
                }
                self.error.clear();
            }
            Err(e) => {
                self.error = format!("Save failed: {e}");
            }
        }
    }

    fn choose_page_file(&mut self, loc: Location) {
        let (b, s, p) = loc;
        let page = &self.library.books[b].sections[s].pages[p];
        let name = label(page.display_title(), "Untitled page")
            .replace(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c), "_");
        let mut name = name.trim_end_matches([' ', '.']).to_owned();
        if name.is_empty() {
            name = "Untitled page".into();
        }
        if std::path::Path::new(&name).extension().is_none() {
            name.push_str(".txt");
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title("Save page text as")
            .set_file_name(name);
        if let Some(folder) = page.source_path.as_deref().and_then(|path| path.parent()) {
            dialog = dialog.set_directory(folder);
        }
        if let Some(path) = dialog.save_file()
            && let Err(error) = self.save_page_as(loc, &path)
        {
            rfd::MessageDialog::new()
                .set_title("Could not save page as file")
                .set_description(format!("{}\n{error}", path.display()))
                .show();
        }
    }

    fn save_page_as(&mut self, loc: Location, path: &std::path::Path) -> std::io::Result<()> {
        if self.store.manages(path) {
            return Err(std::io::Error::other(
                "This destination belongs to the notebook library.",
            ));
        }
        for (b, book) in self.library.books.iter().enumerate() {
            for (s, section) in book.sections.iter().enumerate() {
                if section.pages.iter().enumerate().any(|(p, page)| {
                    (b, s, p) != loc
                        && page.link.is_some()
                        && page
                            .source_path
                            .as_deref()
                            .is_some_and(|old| files::same_path(old, path))
                }) {
                    return Err(std::io::Error::other(
                        "Another page already edits this file.",
                    ));
                }
            }
        }
        let (b, s, p) = loc;
        files::save_as(&mut self.library.books[b].sections[s].pages[p], path)?;
        self.mark();
        self.save();
        Ok(())
    }

    fn add_page(&mut self) {
        let (b, s, _) = self.location;
        let pages = &mut self.library.books[b].sections[s].pages;
        pages.push(Page::default());
        self.location.2 = pages.len() - 1;
        self.query.clear();
        self.selected = [self.location].into();
        self.mark();
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let (b, s, _) = self.location;
        ui.horizontal(|ui| {
            self.ribbon_tabs(ui);
            ui.menu_button("Notebook", |ui| {
                if ui.button("New notebook").clicked() {
                    self.library.books.push(Book::default());
                    self.location = (self.library.books.len() - 1, 0, 0);
                    self.query.clear();
                    self.selected = [self.location].into();
                    self.mark();
                    ui.close_menu();
                }
                ui.label("Notebook name");
                if ui
                    .text_edit_singleline(&mut self.library.books[b].name)
                    .changed()
                {
                    self.mark();
                }
                ui.label("Section name");
                if ui
                    .text_edit_singleline(&mut self.library.books[b].sections[s].name)
                    .changed()
                {
                    self.mark();
                }
                ui.separator();
                if ui.button("Delete notebook...").clicked() {
                    self.dialog = Some(Dialog::Delete(DeleteTarget::Notebook(b)));
                    ui.close_menu();
                }
            });
            ui.separator();
            if ui
                .add(
                    TextEdit::singleline(&mut self.query)
                        .desired_width(200.0)
                        .hint_text("Search all pages"),
                )
                .changed()
            {
                self.selected.clear();
            }
            if !self.query.is_empty() && ui.small_button("Clear").clicked() {
                self.query.clear();
                self.selected = [self.location].into();
            }
        });
    }

    fn horizontal_sections(&mut self, ui: &mut egui::Ui) {
        let content_height = ui
            .text_style_height(&egui::TextStyle::Button)
            .max(ui.spacing().icon_width);
        let height = (content_height + 2.0 * ui.spacing().button_padding.y)
            .ceil()
            .max(28.0);
        ui.spacing_mut().interact_size.y = height;
        ui.spacing_mut().button_padding.y = ((height - content_height) / 2.0).floor();
        ui.horizontal_top(|ui| {
            self.notebook_picker(ui);
            ui.separator();
            ScrollArea::horizontal().show(ui, |ui| ui.horizontal_top(|ui| self.sections(ui)));
        });
    }

    fn notebook_picker(&mut self, ui: &mut egui::Ui) {
        let (b, _, _) = self.location;
        egui::ComboBox::from_id_salt("notebooks")
            .width(150.0)
            .truncate()
            .selected_text(label(&self.library.books[b].name, "Untitled notebook"))
            .show_ui(ui, |ui| {
                for (i, book) in self.library.books.iter().enumerate() {
                    if ui
                        .selectable_label(b == i, label(&book.name, "Untitled notebook"))
                        .clicked()
                    {
                        self.location = (i, 0, 0);
                        self.query.clear();
                        self.selected = [self.location].into();
                    }
                }
            });
    }

    fn sections(&mut self, ui: &mut egui::Ui) {
        let (b, s, _) = self.location;
        let mut reorder = None;
        for (i, section) in self.library.books[b].sections.iter().enumerate() {
            let name = label(&section.name, "Untitled section");
            let fill = if i == s {
                Color32::from_rgb(23, 79, 133)
            } else {
                Color32::from_gray(43)
            };
            let tab = ui
                .add(
                    egui::Button::new(RichText::new(&name).color(Color32::WHITE))
                        .sense(egui::Sense::click_and_drag())
                        .fill(fill)
                        .truncate()
                        .min_size(egui::vec2(80.0, 28.0)),
                )
                .on_hover_text(&name);
            tab.dnd_set_drag_payload((b, i));
            if let Some(source) = tab.dnd_hover_payload::<(usize, usize)>()
                && source.0 == b
                && source.1 != i
                && let Some(pos) = ui.input(|v| v.pointer.interact_pos())
            {
                let stroke = egui::Stroke::new(2.0_f32, Color32::LIGHT_BLUE);
                let after = if self.library.vertical_tabs {
                    let after = pos.y >= tab.rect.center().y;
                    ui.painter().hline(
                        tab.rect.x_range(),
                        if after {
                            tab.rect.bottom()
                        } else {
                            tab.rect.top()
                        },
                        stroke,
                    );
                    after
                } else {
                    let after = pos.x >= tab.rect.center().x;
                    ui.painter().vline(
                        if after {
                            tab.rect.right()
                        } else {
                            tab.rect.left()
                        },
                        tab.rect.y_range(),
                        stroke,
                    );
                    after
                };
                if tab.dnd_release_payload::<(usize, usize)>().is_some() {
                    reorder = Some((source.1, i + usize::from(after)));
                }
            }
            tab.context_menu(|ui| {
                if ui.button("Rename section...").clicked() {
                    self.dialog = Some(Dialog::Rename {
                        book: b,
                        section: i,
                        page: None,
                        draft: section.name.clone(),
                        focus: true,
                    });
                    ui.close_menu();
                }
                if ui.button("Delete section...").clicked() {
                    self.dialog = Some(Dialog::Delete(DeleteTarget::Section(b, i)));
                    ui.close_menu();
                }
            });
            if tab
                .dnd_hover_payload::<Selection>()
                .is_some_and(|pages| pages.iter().any(|&(bi, si, _)| (bi, si) != (b, i)))
            {
                ui.painter().rect_stroke(
                    tab.rect,
                    3.0,
                    egui::Stroke::new(2.0_f32, Color32::LIGHT_BLUE),
                    egui::StrokeKind::Inside,
                );
                if let Some(pages) = tab.dnd_release_payload::<Selection>() {
                    self.pending_drop = Some(((*pages).clone(), (b, i), section.pages.len()));
                }
            }
            if tab.clicked() {
                self.location = (b, i, 0);
                self.query.clear();
                self.selected = [self.location].into();
            }
        }
        if let Some((from, boundary)) = reorder {
            let to = boundary - usize::from(boundary > from);
            let sections = &mut self.library.books[b].sections;
            let moved = sections.remove(from);
            sections.insert(to, moved);
            let remap = |s: usize| {
                if s == from {
                    to
                } else if from < s && s <= to {
                    s - 1
                } else if to <= s && s < from {
                    s + 1
                } else {
                    s
                }
            };
            self.location.1 = remap(self.location.1);
            self.selected = self
                .selected
                .iter()
                .map(|&(bi, si, p)| (bi, if bi == b { remap(si) } else { si }, p))
                .collect();
            self.editor_epoch = self.editor_epoch.wrapping_add(1);
            self.mark();
        }
        if ui.button("+ Section").clicked() {
            let sections = &mut self.library.books[b].sections;
            sections.push(Section::default());
            self.location = (b, sections.len() - 1, 0);
            self.query.clear();
            self.selected = [self.location].into();
            self.mark();
        }
    }

    fn pages(&mut self, ui: &mut egui::Ui) {
        if !self.query.trim().is_empty() {
            let results = self.library.search(&self.query);
            self.selected
                .retain(|loc| results.binary_search(loc).is_ok());
            ui.strong(format!("Search results ({})", results.len()));
            ui.separator();
            ScrollArea::vertical().show(ui, |ui| {
                for (b, s, p) in results {
                    let book = &self.library.books[b];
                    let section = &book.sections[s];
                    ui.small(format!("{} / {}", book.name, section.name));
                    self.page_row(ui, (b, s, p));
                }
            });
            return;
        }
        if ui.button("+ Add page").clicked() {
            self.add_page();
        }
        ui.separator();
        let (b, s, _) = self.location;
        ScrollArea::vertical().show(ui, |ui| {
            for i in 0..self.library.books[b].sections[s].pages.len() {
                self.page_row(ui, (b, s, i));
            }
        });
    }

    fn page_row(&mut self, ui: &mut egui::Ui, loc: Location) {
        let (b, s, p) = loc;
        let title = label(
            self.library.books[b].sections[s].pages[p].display_title(),
            "Untitled page",
        );
        let row = ui
            .add_sized(
                [ui.available_width(), 28.0],
                egui::Button::new(&title)
                    .selected(self.selected.contains(&loc))
                    .sense(egui::Sense::click_and_drag()),
            )
            .on_hover_text(&title);
        if row.clicked() {
            if ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
                if !self.selected.remove(&loc) {
                    self.selected.insert(loc);
                    self.location = loc;
                } else if self.location == loc
                    && let Some(next) = self.selected.first()
                {
                    self.location = *next;
                }
            } else {
                self.selected = [loc].into();
                self.location = loc;
            }
        }
        if (row.secondary_clicked() || row.drag_started()) && !self.selected.contains(&loc) {
            self.selected = [loc].into();
            self.location = loc;
        }
        if row.drag_started() {
            row.dnd_set_drag_payload(self.selected.clone());
        }
        if let Some(payload) = row.dnd_hover_payload::<Selection>()
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
        {
            let clip = ui.clip_rect();
            let scroll = if pos.y < clip.top() + 18.0 {
                8.0
            } else if pos.y > clip.bottom() - 18.0 {
                -8.0
            } else {
                0.0
            };
            if scroll != 0.0 {
                ui.scroll_with_delta(egui::vec2(0.0, scroll));
                ui.ctx().request_repaint();
            }
            if !payload.contains(&loc) {
                let after = pos.y >= row.rect.center().y;
                let y = if after {
                    row.rect.bottom()
                } else {
                    row.rect.top()
                };
                ui.painter().hline(
                    row.rect.x_range(),
                    y,
                    egui::Stroke::new(2.0_f32, Color32::LIGHT_BLUE),
                );
                if let Some(pages) = row.dnd_release_payload::<Selection>() {
                    self.pending_drop = Some(((*pages).clone(), (b, s), p + usize::from(after)));
                }
            }
        }
        row.context_menu(|ui| {
            if !self.selected.contains(&loc) {
                self.selected = [loc].into();
                self.location = loc;
            }
            if ui
                .button("Save As…")
                .on_hover_text("Save this page’s text to a file and keep it updated")
                .clicked()
            {
                ui.close_menu();
                self.choose_page_file(loc);
                return;
            }
            ui.separator();
            let book = &self.library.books[b];
            let section = &book.sections[s];
            let page = &section.pages[p];
            let folder = format!("{} / {}", book.name, section.name);
            copy_command(
                ui,
                "Copy page location",
                format!("{folder} / {}", page.display_title()),
            );
            copy_command(ui, "Copy page name", page.display_title().to_owned());
            copy_command(ui, "Copy section location", folder);
            if let Some(path) = &page.source_path {
                ui.separator();
                copy_command(ui, "Copy file path", path.display().to_string());
                if let Some(name) = path.file_name() {
                    copy_command(ui, "Copy file name", name.to_string_lossy().into_owned());
                }
                if let Some(parent) = path.parent() {
                    copy_command(ui, "Copy file location", parent.display().to_string());
                }
                if ui.button("Show in File Explorer").clicked() {
                    self.dialog = explorer_error(path);
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui
                .button(format!(
                    "Move {} to...",
                    actions::page_count(self.selected.len())
                ))
                .clicked()
            {
                self.dialog = Some(Dialog::Move(self.selected.clone()));
                ui.close_menu();
            }
            if page.linked_path().is_none() && ui.button("Rename page...").clicked() {
                self.dialog = Some(Dialog::Rename {
                    book: b,
                    section: s,
                    page: Some(p),
                    draft: self.library.books[b].sections[s].pages[p].title.clone(),
                    focus: true,
                });
                ui.close_menu();
            }
            if ui
                .button(format!(
                    "Delete {}...",
                    actions::page_count(self.selected.len())
                ))
                .clicked()
            {
                self.dialog = Some(Dialog::Delete(DeleteTarget::Pages(self.selected.clone())));
                ui.close_menu();
            }
        });
    }

    fn editor_shortcuts(&mut self, ctx: &egui::Context) {
        let (b, s, p) = self.location;
        let page = &mut self.library.books[b].sections[s].pages[p];
        let id = egui::Id::new(("body", self.editor_epoch, b, s, p));
        for (key, replace) in [(egui::Key::F, false), (egui::Key::H, true)] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                self.find.show_for(ctx, id, &page.body, replace);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Z)) {
            self.library.word_wrap = !self.library.word_wrap;
            self.mark();
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let (b, s, p) = self.location;
        let page = &self.library.books[b].sections[s].pages[p];
        let path = page
            .linked_path()
            .map(|p| (p.to_owned(), p.display().to_string()));
        let width = ui.available_width();
        let row_height = ui.spacing().interact_size.y;
        let status_width = if let Some((_, path)) = &path {
            let font = egui::TextStyle::Small.resolve(ui.style());
            let natural_width = ui.fonts(|fonts| {
                fonts
                    .layout_no_wrap(path.clone(), font, Color32::WHITE)
                    .size()
                    .x
            });
            (width - natural_width.ceil() - ui.spacing().item_spacing.x)
                .max(180.0_f32.min(width * 0.5))
        } else {
            width
        };
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(status_width, row_height),
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    ui.set_min_width(status_width);
                    let page = &self.library.books[b].sections[s].pages[p];
                    let save_status = match (&page.link, &page.source_path) {
                        (Some(link), _) if link.pending => "File save pending",
                        (Some(_), _) if self.file_notice.is_empty() => "Saved to file and notebook",
                        (None, Some(_)) => "Notebook copy only",
                        _ => "Saved locally",
                    };
                    if !self.error.is_empty() {
                        ui.colored_label(Color32::LIGHT_RED, &self.error);
                        if ui.button("Retry save").clicked() {
                            self.save();
                        }
                    } else {
                        ui.small(if self.dirty.is_some() {
                            "Saving…"
                        } else {
                            save_status
                        });
                    }
                    if !self.file_notice.is_empty() {
                        ui.colored_label(Color32::LIGHT_RED, &self.file_notice);
                        if ui.small_button("Retry").clicked() {
                            self.save();
                        }
                    }
                    if self.selected.len() > 1 {
                        ui.small(format!("{} pages selected", self.selected.len()));
                    }
                    if self.history.message.starts_with("Local backup failed") {
                        ui.colored_label(Color32::LIGHT_RED, &self.history.message);
                    }
                    if self.external_status.starts_with("External backup failed") {
                        ui.colored_label(Color32::LIGHT_RED, &self.external_status);
                    }
                },
            );
            if let Some((path, label)) = path {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let text = RichText::new(&label)
                            .small()
                            .underline()
                            .color(ui.visuals().hyperlink_color);
                        let link = ui
                            .add(
                                egui::Label::new(text)
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_text(format!("{label}\nCtrl+click to show in File Explorer"));
                        if ui.input(|i| i.modifiers.ctrl) {
                            let link = link.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if link.clicked_by(egui::PointerButton::Primary) {
                                self.dialog = explorer_error(&path);
                            }
                        }
                    },
                );
            }
        });
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let paste_shortcut = pictures::take_paste_shortcut();
        let (b, s, p) = self.location;
        let section = &mut self.library.books[b].sections[s];
        let mut changed = false;
        let page = &mut section.pages[p];
        if page.linked_path().is_some() {
            ui.heading(page.display_title());
        } else {
            changed |= ui
                .add(
                    TextEdit::singleline(&mut page.title)
                        .id_salt(("title", self.editor_epoch, b, s, p))
                        .font(egui::TextStyle::Heading)
                        .frame(false)
                        .hint_text("Page title")
                        .desired_width(f32::INFINITY),
                )
                .changed();
        }
        ui.separator();
        let body_id = egui::Id::new(("body", self.editor_epoch, b, s, p));
        let before_paste = page.images.len();
        if paste_shortcut
            && self.dialog.is_none()
            && ui.memory(|m| m.has_focus(body_id))
            && pictures::paste(&mut page.images, &mut self.file_notice)
        {
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
            changed = true;
        }
        let fixed = ribbon::fixed_font(page, self.library.code_view);
        let code = page.is_code(self.library.code_view);
        let language = page.extension();
        let language = match language.as_str() {
            "cmd" => "bat",
            "htm" => "html",
            other => other,
        };
        if self.dialog.is_none() {
            changed |= self.find.window(ui.ctx(), body_id, page);
        }
        if code {
            self.folds.refresh(body_id, &page.body, language);
        }
        if self.find.reveal {
            self.folds.expand();
        }
        let wrap = self.library.word_wrap;
        let before = (!page.alignments.is_empty()).then(|| page.body.clone());
        let mut edited = paragraph::apply(
            ui,
            body_id,
            &mut page.body,
            self.format_action.take(),
            !code,
        );
        let style = if fixed {
            egui::TextStyle::Monospace
        } else {
            egui::TextStyle::Body
        };
        let align = &page.alignments;
        let min_height = ui.available_height().max(0.);
        let image_width = ui.available_width();
        ScrollArea::new([!wrap || !page.images.is_empty(), true])
            .id_salt(("scroll", b, s, p))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let gutter = if code {
                        Some(
                            ui.allocate_exact_size(egui::vec2(16., 1.), egui::Sense::hover())
                                .0,
                        )
                    } else {
                        None
                    };
                    let mut layout = |ui: &egui::Ui, text: &str, width: f32| {
                        let mut galley = ribbon::layout(
                            ui,
                            text,
                            width,
                            code.then_some(language),
                            &style,
                            align,
                            wrap,
                        );
                        if code && text == self.folds.text_for_layout() {
                            self.folds.compress(&mut galley);
                        }
                        galley
                    };
                    let out = ui
                        .vertical(|ui| {
                            TextEdit::multiline(&mut page.body)
                                .id(body_id)
                                .font(style.clone())
                                .desired_width(if wrap {
                                    (image_width - if code { 24. } else { 0. }).max(1.)
                                } else {
                                    f32::INFINITY
                                })
                                .desired_rows(24)
                                .min_size(egui::vec2(0., min_height))
                                .frame(false)
                                .hint_text("Write a note…")
                                .layouter(&mut layout)
                                .show(ui)
                        })
                        .inner;
                    links::interact(ui, &out);
                    edited |= out.response.changed();
                    if let Some(gutter) = gutter {
                        self.folds.gutter(ui, gutter.left(), &out);
                    }
                    if self.find.reveal {
                        if let Some(range) = out.state.cursor.char_range() {
                            ui.scroll_to_rect(
                                out.galley
                                    .pos_from_ccursor(range.sorted()[0])
                                    .translate(out.galley_pos.to_vec2()),
                                Some(egui::Align::Center),
                            );
                        }
                        self.find.reveal = false;
                    }
                    if !out.response.has_focus()
                        && let Some(range) = self.find.highlight(&page.body)
                    {
                        let [lo, hi] = range.sorted();
                        let a = out.galley.from_ccursor(lo);
                        let b = out.galley.from_ccursor(hi);
                        for i in a.rcursor.row..=b.rcursor.row {
                            let row = &out.galley.rows[i];
                            let mut rect = row.rect;
                            if i == a.rcursor.row {
                                rect.min.x = out.galley.pos_from_cursor(&a).left();
                            }
                            if i == b.rcursor.row {
                                rect.max.x = out.galley.pos_from_cursor(&b).right();
                            }
                            ui.painter().rect_filled(
                                rect.translate(out.galley_pos.to_vec2()),
                                0.,
                                Color32::from_rgba_unmultiplied(255, 190, 35, 70),
                            );
                        }
                    }
                    if out.response.contains_pointer()
                        && ui.input(|i| i.pointer.secondary_pressed())
                        && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
                    {
                        let hit = out.galley.cursor_from_pos(pos - out.galley_pos).ccursor;
                        let mut state = out.state.clone();
                        let sel = state.cursor.char_range().unwrap_or_default().sorted();
                        if hit.index < sel[0].index
                            || hit.index > sel[1].index
                            || sel[0].index == sel[1].index
                        {
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::one(hit)));
                            state.store(ui.ctx(), body_id);
                        }
                    }
                    out.response.context_menu(|ui| {
                        for (name, command) in [
                            ("Cut", egui::ViewportCommand::RequestCut),
                            ("Copy", egui::ViewportCommand::RequestCopy),
                            ("Paste", egui::ViewportCommand::RequestPaste),
                        ] {
                            if ui.button(name).clicked() {
                                ui.close_menu();
                                ui.memory_mut(|m| m.request_focus(body_id));
                                if name == "Paste"
                                    && pictures::paste(&mut page.images, &mut self.file_notice)
                                {
                                    changed = true;
                                } else {
                                    ui.ctx().send_viewport_cmd(command);
                                }
                            }
                        }
                        if ui.button("Select all").clicked() {
                            let mut state = out.state.clone();
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    egui::text::CCursor::new(page.body.chars().count()),
                                )));
                            state.store(ui.ctx(), body_id);
                            ui.close_menu();
                            ui.memory_mut(|m| m.request_focus(body_id));
                        }
                        ui.separator();
                        for (name, replace) in
                            [("Find…    Ctrl+F", false), ("Replace…    Ctrl+H", true)]
                        {
                            if ui.button(name).clicked() {
                                ui.close_menu();
                                self.find.show_for(ui.ctx(), body_id, &page.body, replace);
                            }
                        }
                        if ui.selectable_label(wrap, "Word wrap    Alt+Z").clicked() {
                            self.library.word_wrap = !wrap;
                            changed = true;
                            ui.close_menu();
                        }
                    });
                    changed |=
                        pictures::canvas(ui, &mut page.images, &out, before_paste, image_width);
                });
            });
        if edited {
            self.find.edited();
        }
        if edited && let Some(before) = before {
            paragraph::adjust_alignment(&mut page.alignments, &before, &page.body);
        }
        if edited && let Some(link) = &mut page.link {
            link.pending = true;
        }
        if changed || edited {
            self.mark();
        }
    }
}

impl eframe::App for Notes {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll_external(ctx);
        if self.dialog.is_none() {
            self.editor_shortcuts(ctx);
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
                self.choose_files();
            }
            for dropped in ctx.input(|i| i.raw.dropped_files.clone()) {
                if let Some(path) = dropped.path {
                    self.open_file(&path);
                }
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
                self.save();
            }
        }
        if self.dialog.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N))
        {
            self.add_page();
        }
        let panel = |shade, margin| {
            egui::Frame::NONE
                .fill(Color32::from_gray(shade))
                .inner_margin(margin)
        };
        egui::TopBottomPanel::top("toolbar")
            .frame(panel(18, 9))
            .show(ctx, |ui| self.toolbar(ui));
        if !self.library.ribbon_hidden {
            egui::TopBottomPanel::top("ribbon")
                .frame(panel(34, 6))
                .show(ctx, |ui| self.ribbon(ui));
        }
        if !self.library.vertical_tabs {
            egui::TopBottomPanel::top("section strip")
                .frame(panel(24, 6))
                .show(ctx, |ui| self.horizontal_sections(ui));
            egui::TopBottomPanel::top("section accent")
                .exact_height(2.0)
                .frame(egui::Frame::NONE.fill(Color32::from_rgb(23, 79, 133)))
                .show(ctx, |_| {});
        }
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.footer(ui));
        if self.library.vertical_tabs {
            egui::SidePanel::left("sections")
                .width_range(155.0..=240.0)
                .default_width(170.0)
                .frame(panel(26, 8))
                .show(ctx, |ui| {
                    self.notebook_picker(ui);
                    ui.separator();
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.vertical_centered_justified(|ui| self.sections(ui))
                    });
                });
        }
        let pages = if self.library.vertical_tabs || self.library.horizontal_pages_left {
            egui::SidePanel::left("left pages")
        } else {
            egui::SidePanel::right("right pages")
        };
        pages
            .default_width(180.0)
            .width_range(120.0..=270.0)
            .frame(panel(40, 8))
            .show(ctx, |ui| self.pages(ui));
        if let Some((pages, dest, boundary)) = self.pending_drop.take() {
            self.finish_move(&pages, dest, boundary);
        }
        egui::CentralPanel::default()
            .frame(panel(32, 24))
            .show(ctx, |ui| self.editor(ui));
        self.show_dialog(ctx);
        if let Some(last_edit) = self.dirty {
            let closing = ctx.input(|i| i.viewport().close_requested());
            let manual = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
            let remaining = Duration::from_millis(350)
                .saturating_sub(last_edit.elapsed())
                .min(
                    Duration::from_secs(5)
                        .saturating_sub(self.first_dirty.unwrap_or(last_edit).elapsed()),
                );
            if closing || manual || (remaining.is_zero() && self.error.is_empty()) {
                self.save();
                if closing && self.dirty.is_some() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                ctx.request_repaint();
            } else if self.error.is_empty() {
                ctx.request_repaint_after(remaining);
            }
        }
    }
}

struct OpenError(String);

fn copy_command(ui: &mut egui::Ui, label: &str, value: String) {
    if ui.button(label).clicked() {
        ui.ctx().copy_text(value);
        ui.close_menu();
    }
}

fn explorer_error(path: &std::path::Path) -> Option<Dialog> {
    show_in_explorer(path)
        .err()
        .map(|error| Dialog::ExplorerError(format!("{}\n{error}", path.display())))
}

fn show_in_explorer(path: &std::path::Path) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|_| path.is_absolute())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "The source file needs an absolute path.",
            )
        })?;
    let windows = std::env::var_os("WINDIR")
        .ok_or_else(|| std::io::Error::other("Windows directory unavailable."))?;
    let mut explorer = std::process::Command::new(PathBuf::from(windows).join("explorer.exe"));
    if path.try_exists()? {
        explorer.arg("/select,").arg(path);
    } else if parent.is_dir() {
        explorer.arg(parent);
    } else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "The original folder could not be found.",
        ));
    }
    explorer.spawn().map(|_| ())
}

fn configure_fonts(ctx: &egui::Context) {
    let Some(windows) = std::env::var_os("WINDIR") else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    for file in ["consola.ttf", "cour.ttf"] {
        if let Ok(bytes) = std::fs::read(PathBuf::from(&windows).join("Fonts").join(file)) {
            fonts
                .font_data
                .insert(file.into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .get_mut(&egui::FontFamily::Monospace)
                .unwrap()
                .insert(0, file.into());
            fonts
                .families
                .get_mut(&egui::FontFamily::Proportional)
                .unwrap()
                .push(file.into());
            ctx.set_fonts(fonts);
            break;
        }
    }
}

impl eframe::App for OpenError {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.label(RichText::new("Could not open XA Notes").heading());
            ui.label(&self.0);
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        #[cfg(windows)]
        event_loop_builder: Some(pictures::paste_hook()),
        viewport: egui::ViewportBuilder::default()
            .with_drag_and_drop(true)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../resources/xa-notes-icon.png"))
                    .expect("valid XA Notes icon"),
            )
            .with_inner_size([990.0, 680.0])
            .with_min_inner_size([640.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "XA Notes",
        options,
        Box::new(|cc| {
            configure_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = Color32::from_gray(26);
            visuals.selection.bg_fill = Color32::from_rgb(42, 69, 100);
            cc.egui_ctx.set_visuals(visuals);
            cc.egui_ctx.style_mut(|style| {
                style.spacing.button_padding = egui::vec2(9.0, 5.0);
                style
                    .text_styles
                    .insert(egui::TextStyle::Heading, egui::FontId::proportional(26.0));
            });
            let dir = std::env::var_os("XA_NOTES_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("XA Notes"))
                });
            let app: Box<dyn eframe::App> = match dir {
                Some(path) => match Notes::open(&path) {
                    Ok(notes) => Box::new(notes),
                    Err(e) => Box::new(OpenError(format!("{}\n{e}", path.display()))),
                },
                None => Box::new(OpenError(
                    "Set XA_NOTES_HOME to your notebook directory.".into(),
                )),
            };
            Ok(app)
        }),
    )
}

#[cfg(all(test, windows))]
mod display_tests {
    use super::*;

    #[test]
    fn banner_glyphs_render_in_equal_width_columns() {
        let ctx = egui::Context::default();
        configure_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let id = egui::FontId::monospace(14.0);
                let width = fonts.glyph_width(&id, ' ');
                for ch in "X|-┌└█╗╚╔╝═║".chars() {
                    assert!(fonts.has_glyph(&id, ch), "missing {ch}");
                    assert!(
                        (fonts.glyph_width(&id, ch) - width).abs() < 0.01,
                        "unequal column width for {ch}"
                    );
                }
                let text = "-- ████╗".repeat(30);
                assert_eq!(fonts.layout_no_wrap(text, id, Color32::WHITE).rows.len(), 1);
            });
        });
    }
}

#[cfg(test)]
mod gesture_tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2};

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn editor_shortcuts_folding_and_body_context_menu() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        let page = &mut notes.library.books[0].sections[0].pages[0];
        let source = "{\n  inner\n}\nvisible";
        page.title = "example.json".into();
        page.body = source.into();
        let ctx = egui::Context::default();
        let id = egui::Id::new(("body", 0_u64, 0_usize, 0_usize, 0_usize));
        let frame = |notes: &mut Notes, events: Vec<Event>| {
            ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(900., 600.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    notes.editor_shortcuts(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| notes.editor(ui));
                },
            )
        };
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let has = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text==label))
        };
        frame(&mut notes, vec![]);
        let fold = ctx
            .read_response(id.with(("fold", 0_usize)))
            .unwrap()
            .rect
            .center();
        frame(
            &mut notes,
            vec![Event::PointerMoved(fold), button(fold, true)],
        );
        frame(&mut notes, vec![button(fold, false)]);
        let output = frame(&mut notes, vec![]);
        assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text==source && t.galley.rows[1].rect.height()==0. && t.galley.rows[3].rect.height()>0.)));
        assert_eq!(notes.library.books[0].sections[0].pages[0].body, source);
        frame(&mut notes, vec![key(egui::Key::Z, egui::Modifiers::ALT)]);
        assert!(!notes.library.word_wrap);
        let point = ctx.read_response(id).unwrap().rect.left_top() + egui::vec2(80., 10.);
        let right = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut notes, vec![Event::PointerMoved(point), right(true)]);
        frame(&mut notes, vec![right(false)]);
        assert!(has(&frame(&mut notes, vec![]), "Paste"));
        frame(
            &mut notes,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        frame(
            &mut notes,
            vec![key(egui::Key::F, egui::Modifiers::COMMAND)],
        );
        assert!(has(&frame(&mut notes, vec![]), "Find in page"));
        frame(
            &mut notes,
            vec![key(egui::Key::H, egui::Modifiers::COMMAND)],
        );
        assert!(has(&frame(&mut notes, vec![]), "Replace all"));
    }

    #[test]
    fn open_edit_save_and_reopen_linked_file_without_changing_imported_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tasks.lua");
        std::fs::write(&path, "local x = 1\r\n").unwrap();
        let home = dir.path().join("notes");
        let mut notes = Notes::open(&home).unwrap();
        let copy = &mut notes.library.books[0].sections[0].pages[0];
        copy.source_path = Some(path.clone());
        copy.body = "Imported draft".into();
        notes.open_file(&path);
        assert_eq!(notes.location, (0, 0, 1));
        let live = &mut notes.library.books[0].sections[0].pages[1];
        live.body = "local x = 2\n".into();
        live.link.as_mut().unwrap().pending = true;
        notes.save();
        assert!(notes.file_notice.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"local x = 2\r\n");
        notes.open_file(&path);
        assert_eq!(notes.library.books[0].sections[0].pages.len(), 2);
        drop(notes);
        std::fs::write(&path, "external revision").unwrap();
        let notes = Notes::open(&home).unwrap();
        let pages = &notes.library.books[0].sections[0].pages;
        assert_eq!(pages[0].body, "Imported draft");
        assert_eq!(pages[1].body, "external revision");
    }

    #[test]
    fn save_as_links_only_the_requested_page_and_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("library");
        let path = dir.path().join("project.md");
        let mut notes = Notes::open(&home).unwrap();
        notes.add_page();
        notes.library.books[0].sections[0].pages[0].body = "Draft".into();
        notes.save_page_as((0, 0, 0), &path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Draft");
        assert!(notes.save_page_as((0, 0, 1), &path).is_err());
        drop(notes);
        let mut notes = Notes::open(&home).unwrap();
        let page = &mut notes.library.books[0].sections[0].pages[0];
        page.body.push_str(" edited");
        page.link.as_mut().unwrap().pending = true;
        notes.save();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Draft edited");
        assert_eq!(
            notes.library.books[0].sections[0].pages[0].display_title(),
            "project.md"
        );
        let second = dir.path().join("second.md");
        std::fs::write(&second, "old").unwrap();
        notes.save_page_as((0, 0, 0), &second).unwrap();
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "Draft edited");
        assert_eq!(
            notes.library.books[0].sections[0].pages[0].display_title(),
            "second.md"
        );
        assert_eq!(
            notes.library.books[0].sections[0].pages[0]
                .source_path
                .as_ref(),
            Some(&second)
        );
    }

    #[test]
    fn editor_opens_only_ctrl_clicked_web_links() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        let text = "See café (www.example.com/path), then https://example.org.";
        notes.library.books[0].sections[0].pages[0].body = text.into();
        let ctx = egui::Context::default();
        let mut frame = |events, modifiers| {
            ctx.run(
                egui::RawInput {
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| notes.editor(ui));
                },
            )
        };
        let plain = egui::Modifiers::NONE;
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..plain
        };
        let first = frame(vec![], plain);
        let point = first
            .shapes
            .iter()
            .find_map(|s| {
                if let egui::Shape::Text(t) = &s.shape
                    && t.galley.job.text == text
                {
                    let glyph = &t.galley.rows[0].glyphs[13];
                    return Some(t.pos + glyph.logical_rect().center().to_vec2());
                }
                None
            })
            .unwrap();
        for (modifiers, expected) in [(plain, None), (ctrl, Some("https://www.example.com/path"))] {
            let click = |pressed| Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            frame(vec![Event::PointerMoved(point), click(true)], modifiers);
            let out = frame(vec![click(false)], modifiers);
            let url = out.platform_output.commands.iter().find_map(|c| match c {
                egui::OutputCommand::OpenUrl(url) => Some(url.url.as_str()),
                _ => None,
            });
            assert_eq!(url, expected);
        }
        assert_eq!(notes.library.books[0].sections[0].pages[0].body, text);
    }

    #[test]
    fn linked_footer_places_path_at_right_and_status_at_left() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("source folder");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("project file.txt");
        let mut notes = Notes::open(&dir.path().join("library")).unwrap();
        notes.save_page_as((0, 0, 0), &path).unwrap();
        let ctx = egui::Context::default();
        let mut bounds = egui::Rect::NOTHING;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 600.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
                    bounds = ui.max_rect();
                    notes.footer(ui);
                });
            },
        );
        let text_rect = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        Some(t.visual_bounding_rect())
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert!((text_rect("Saved to file and notebook").left() - bounds.left()).abs() < 2.);
        assert!((text_rect(&path.display().to_string()).right() - bounds.right()).abs() < 2.);
        let pos = text_rect(&path.display().to_string()).center();
        // Exercise the real reveal action without spawning Explorer in the test.
        std::fs::rename(&folder, dir.path().join("moved")).unwrap();
        for ctrl in [false, true] {
            let modifiers = egui::Modifiers {
                ctrl,
                command: ctrl,
                ..Default::default()
            };
            for pressed in [true, false] {
                let events = vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    },
                ];
                let _ = ctx.run(
                    egui::RawInput {
                        events,
                        modifiers,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::TopBottomPanel::bottom("status").show(ctx, |ui| notes.footer(ui));
                    },
                );
            }
            assert_eq!(
                matches!(&notes.dialog, Some(Dialog::ExplorerError(message)) if message.contains(&path.display().to_string())),
                ctrl
            );
        }
    }

    #[test]
    fn horizontal_section_strip_controls_share_edges() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        notes.library.books[0].sections.push(Section::default());
        let ctx = egui::Context::default();
        for scale in [1., 1.25, 1.5] {
            ctx.set_pixels_per_point(scale);
            let output = ctx.run(Default::default(), |ctx| {
                egui::TopBottomPanel::top("section strip").show(ctx, |ui| {
                    ui.spacing_mut().button_padding = egui::vec2(9., 5.);
                    notes.horizontal_sections(ui);
                });
            });
            let frames: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Rect(frame)
                        if (50.0..200.0).contains(&frame.rect.width())
                            && frame.rect.height() > 10. =>
                    {
                        Some(frame.rect)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(frames.len(), 4, "{frames:?}");
            let pixel_edges = |rect: egui::Rect| {
                [
                    (rect.top() * scale).round() as i32,
                    (rect.bottom() * scale).round() as i32,
                ]
            };
            for frame in &frames[1..] {
                assert_eq!(
                    pixel_edges(frames[0]),
                    pixel_edges(*frame),
                    "scale {scale}: {frames:?}"
                );
            }
        }
    }

    #[test]
    fn dragging_sections_keeps_the_open_page_in_both_layouts() {
        for vertical in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut notes = Notes::open(dir.path()).unwrap();
            notes.library.vertical_tabs = vertical;
            notes.library.books[0].sections = ["First", "Second", "Third"]
                .map(|name| Section {
                    name: name.into(),
                    ..Section::default()
                })
                .to_vec();
            let ctx = egui::Context::default();
            let mut frame = |events: Vec<Event>| {
                ctx.run(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            if vertical {
                                ui.vertical(|ui| notes.sections(ui));
                            } else {
                                ui.horizontal(|ui| notes.sections(ui));
                            }
                        });
                    },
                )
            };
            let shapes = frame(vec![]).shapes;
            let center = |name: &str| {
                shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.job.text == name => {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            let src = center("First");
            let target = center("Third")
                + if vertical {
                    egui::vec2(0., 3.)
                } else {
                    egui::vec2(4., 0.)
                };
            frame(vec![Event::PointerMoved(src), button(src, true)]);
            frame(vec![Event::PointerMoved(src + egui::vec2(7., 0.))]);
            frame(vec![Event::PointerMoved(target)]);
            frame(vec![button(target, false)]);
            assert_eq!(notes.location, (0, 2, 0));
            assert_eq!(notes.library.books[0].sections[2].name, "First");
        }
    }
}
