use crate::{
    Notes, history, label,
    library::{DeleteTarget, Library, Location, Selection},
};
use eframe::egui::{self, ScrollArea};
use std::{path::PathBuf, sync::mpsc, time::Duration};

pub fn page_count(count: usize) -> String {
    if count == 1 {
        "page".into()
    } else {
        format!("{count} pages")
    }
}

pub enum Dialog {
    ExplorerError(String),
    Delete(DeleteTarget),
    Move(Selection),
    Rename {
        book: usize,
        section: usize,
        page: Option<usize>,
        draft: String,
        focus: bool,
    },
    Recovery(Recovery),
}

#[derive(Default)]
pub struct Recovery {
    files: Vec<PathBuf>,
    preview: Option<(PathBuf, Library)>,
    selected: Location,
    folder: String,
    error: String,
}

impl Notes {
    pub fn open_recovery(&mut self) {
        let mut state = Recovery {
            folder: self.library.backup_folder.clone(),
            ..Default::default()
        };
        state.refresh(self);
        self.dialog = Some(Dialog::Recovery(state));
    }

    pub fn external_backup(&mut self, group: &'static str) {
        if self.library.backup_folder.trim().is_empty() {
            return;
        }
        if self.external_job.is_some() {
            self.pending_external = Some(group);
            return;
        }
        let dir = PathBuf::from(&self.library.backup_folder).join("XA Notes snapshots");
        let library = self.library.clone();
        let (tx, rx) = mpsc::channel();
        self.external_job = Some(rx);
        self.external_status = "External backup in progress…".into();
        std::thread::spawn(move || {
            let now = chrono::Utc::now();
            let result = history::snapshot(&dir, group, now, &library).and_then(|path| {
                if group == "hourly" {
                    history::snapshot(&dir, "daily", now, &library)?;
                }
                Ok(path)
            });
            let msg = match result {
                Ok(path) => format!(
                    "External snapshot • {} UTC",
                    path.file_stem().unwrap().to_string_lossy()
                ),
                Err(e) => format!("External backup failed: {e}"),
            };
            let _ = tx.send(msg);
        });
    }

    pub fn poll_external(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.external_job {
            match job.try_recv() {
                Ok(msg) => self.external_status = msg,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    return;
                }
                Err(_) => self.external_status = "External backup interrupted".into(),
            }
            self.external_job = None;
            if let Some(group) = self.pending_external.take() {
                self.external_backup(group);
            }
        }
    }

    pub fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut close = false;
        let modal = egui::Modal::new("library action".into()).show(ctx, |ui| {
            ui.set_min_width(340.0);
            match &mut dialog {
                Dialog::ExplorerError(message) => {
                    ui.heading("Could not open File Explorer");
                    ui.label(message.as_str());
                }
                Dialog::Delete(target) => {
                    let action=match target {
                        DeleteTarget::Notebook(_)=> "Delete notebook".to_owned(),
                        DeleteTarget::Section(_,_)=> "Delete section".to_owned(),
                        DeleteTarget::Pages(pages)=>format!("Delete {}",page_count(pages.len())),
                    };
                    ui.heading(format!("{action}?"));
                    match target {
                        DeleteTarget::Notebook(b)=>{ui.label(format!("Remove {} and all its sections and pages?",self.library.books[*b].name));}
                        DeleteTarget::Section(b,s)=>{
                            let book=&self.library.books[*b];
                            let section=&book.sections[*s];
                            ui.label(format!("Remove section '{}' from '{}' with all {} page(s)?",section.name,book.name,section.pages.len()));
                        }
                        DeleteTarget::Pages(pages)=>{
                            ScrollArea::vertical().max_height(160.0).show(ui,|ui|{
                                for &(b,s,p) in pages.iter(){
                                    let book=&self.library.books[b];
                                    let section=&book.sections[s];
                                    ui.label(format!("{} / {} / {}",book.name,section.name,label(section.pages[p].display_title(),"Untitled page")));
                                }
                            });
                        }
                    }
                    ui.label("A local recovery copy will be saved before deletion. Open Backups to restore it.");
                    ui.horizontal(|ui|{
                        if ui.button("Cancel").clicked(){close=true;}
                        if ui.button(egui::RichText::new(action).color(egui::Color32::LIGHT_RED)).clicked()
                            && let Ok(next)=self.history.delete_with_backup(&mut self.library,target,self.location) {
                            self.location=next;
                            self.after_structure_change();
                            close=true;
                        }
                    });
                    ui.small(&self.history.message);
                }
                Dialog::Rename {
                    book,
                    section,
                    page,
                    draft,
                    focus,
                } => {
                    ui.heading(if page.is_some() {
                        "Rename page"
                    } else {
                        "Rename section"
                    });
                    let field = ui.text_edit_singleline(draft);
                    if *focus {
                        field.request_focus();
                        *focus = false;
                    }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let apply = ui
                        .add_enabled(!draft.trim().is_empty(), egui::Button::new("Rename"))
                        .clicked();
                    if (enter || apply) && !draft.trim().is_empty() {
                        let section = &mut self.library.books[*book].sections[*section];
                        let name = match page {
                            Some(p) => &mut section.pages[*p].title,
                            None => &mut section.name,
                        };
                        *name = draft.trim().to_owned();
                        self.mark();
                        self.save();
                        close = true;
                    }
                }
                Dialog::Move(pages) => {
                    ui.heading(format!("Move {} to section", page_count(pages.len())));
                    let mut dest = None;
                    ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for (bi, book) in self.library.books.iter().enumerate() {
                            ui.strong(label(&book.name, "Untitled notebook"));
                            for (si, section) in book.sections.iter().enumerate() {
                                ui.push_id((bi, si), |ui| {
                                    if ui
                                        .add_enabled(
                                            pages.iter().any(|&(b, s, _)| (b, s) != (bi, si)),
                                            egui::Button::new(label(
                                                &section.name,
                                                "Untitled section",
                                            )),
                                        )
                                        .clicked()
                                    {
                                        dest = Some((bi, si));
                                    }
                                });
                            }
                        }
                    });
                    if let Some(dest) = dest {
                        let end = self.library.books[dest.0].sections[dest.1].pages.len();
                        self.finish_move(pages, dest, end);
                        close = true;
                    }
                }
                Dialog::Recovery(state) => close = state.show(ui, self),
            }
            ui.separator();
            if !matches!(dialog,Dialog::Delete(_)) && ui.button("Close").clicked() {
                close = true;
            }
        });
        if !close && !modal.should_close() {
            self.dialog = Some(dialog);
        }
    }

    pub fn finish_move(&mut self, pages: &Selection, dest: (usize, usize), boundary: usize) {
        let moved = self.library.move_pages(pages, dest, boundary);
        self.location = *moved.first().expect("nonempty page selection");
        self.after_structure_change();
        self.selected = moved;
    }

    fn after_structure_change(&mut self) {
        self.selected = [self.location].into();
        self.query.clear();
        self.editor_epoch = self.editor_epoch.wrapping_add(1);
        self.mark();
        self.save();
    }
}

impl Recovery {
    fn refresh(&mut self, notes: &Notes) {
        match history::catalog(&notes.history.root) {
            Ok(files) => {
                self.files = files;
                self.error.clear();
            }
            Err(e) => self.error = e.to_string(),
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, notes: &mut Notes) -> bool {
        ui.heading("Backup & recovery");
        ui.small(format!("Local snapshots: {}", notes.history.root.display()));
        ui.label(&notes.history.message);
        ui.label("Additional backup folder (dedicated to this library)");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.folder);
            if ui.button("Apply").clicked() {
                let folder = self.folder.trim();
                if folder.is_empty() || PathBuf::from(folder).is_absolute() {
                    notes.library.backup_folder = folder.into();
                    notes.mark();
                    notes.save();
                    self.error.clear();
                } else {
                    self.error = "Enter an absolute folder path.".into();
                }
            }
        });
        ui.label(&notes.external_status);
        if ui.button("Back up now").clicked()
            && notes.history.capture("manual", &notes.library).is_ok()
        {
            notes.external_backup("manual");
            self.refresh(notes);
        }
        ui.separator();
        let mut restore_book = None;
        let mut restore_page = None;
        let mut restore_section = None;
        ScrollArea::vertical()
            .max_height(ui.ctx().screen_rect().height() * 0.42)
            .show(ui, |ui| {
                if let Some((path, lib)) = &self.preview {
                    ui.strong(path.file_name().unwrap().to_string_lossy());
                    let (b, s, p) = &mut self.selected;
                    egui::ComboBox::from_label("Notebook")
                        .selected_text(&lib.books[*b].name)
                        .show_ui(ui, |ui| {
                            for (i, book) in lib.books.iter().enumerate() {
                                if ui.selectable_value(b, i, &book.name).changed() {
                                    *s = 0;
                                    *p = 0;
                                }
                            }
                        });
                    let book = &lib.books[*b];
                    egui::ComboBox::from_label("Section")
                        .selected_text(&book.sections[*s].name)
                        .show_ui(ui, |ui| {
                            for (i, section) in book.sections.iter().enumerate() {
                                if ui.selectable_value(s, i, &section.name).changed() {
                                    *p = 0;
                                }
                            }
                        });
                    let section = &book.sections[*s];
                    egui::ComboBox::from_label("Page")
                        .selected_text(section.pages[*p].display_title())
                        .show_ui(ui, |ui| {
                            for (i, page) in section.pages.iter().enumerate() {
                                ui.selectable_value(p, i, page.display_title());
                            }
                        });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Restore notebook as a copy").clicked() {
                            restore_book = Some(book.clone());
                        }
                        if ui.button("Copy section into current notebook").clicked() {
                            restore_section = Some(section.clone());
                        }
                        if ui.button("Copy page into current section").clicked() {
                            restore_page = Some(section.pages[*p].clone());
                        }
                    });
                    ui.label(&section.pages[*p].body);
                    if ui.button("Back to snapshots").clicked() {
                        self.preview = None;
                    }
                } else {
                    ui.strong("Snapshots (UTC)");
                    for path in &self.files {
                        let entry = path.strip_prefix(&notes.history.root).unwrap_or(path);
                        if ui.button(entry.display().to_string()).clicked() {
                            match history::load(path) {
                                Ok(lib) => {
                                    self.preview = Some((path.clone(), lib));
                                    self.selected = (0, 0, 0);
                                    self.error.clear();
                                }
                                Err(e) => self.error = e.to_string(),
                            }
                        }
                    }
                }
            });
        if !self.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
        }
        if let Some(book) = restore_book {
            notes.library.books.push(book);
            notes.location = (notes.library.books.len() - 1, 0, 0);
        } else if let Some(section) = restore_section {
            let b = notes.location.0;
            let sections = &mut notes.library.books[b].sections;
            sections.push(section);
            notes.location = (b, sections.len() - 1, 0);
        } else if let Some(page) = restore_page {
            let (b, s, _) = notes.location;
            let pages = &mut notes.library.books[b].sections[s].pages;
            pages.push(page);
            notes.location.2 = pages.len() - 1;
        } else {
            return false;
        }
        notes.after_structure_change();
        true
    }
}
