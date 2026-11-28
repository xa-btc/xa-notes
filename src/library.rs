use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
};
use tempfile::NamedTempFile;

#[derive(Clone, Serialize, Deserialize)]
pub struct Page {
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::pictures::Picture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<PathBuf>,
    #[serde(default)]
    pub alignments: Vec<Alignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<crate::files::FileLink>,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
}

impl Page {
    pub fn linked_path(&self) -> Option<&std::path::Path> {
        self.link.as_ref()?;
        self.source_path.as_deref()
    }

    pub fn display_title(&self) -> &str {
        self.linked_path()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or(&self.title)
    }

    pub fn extension(&self) -> String {
        self.source_path
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new(&self.title))
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
    }
    pub fn is_code(&self, code_view: Option<bool>) -> bool {
        code_view.unwrap_or_else(|| {
            matches!(
                self.extension().as_str(),
                "json"
                    | "md"
                    | "lua"
                    | "html"
                    | "htm"
                    | "bat"
                    | "cmd"
                    | "xml"
                    | "rs"
                    | "cpp"
                    | "c"
                    | "h"
                    | "cs"
                    | "py"
                    | "js"
                    | "css"
                    | "toml"
                    | "yaml"
                    | "yml"
                    | "sh"
                    | "ps1"
            )
        })
    }
}

impl Default for Page {
    fn default() -> Self {
        Self {
            title: "Untitled page".into(),
            body: String::new(),
            images: Vec::new(),
            source_path: None,
            alignments: Vec::new(),
            link: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub pages: Vec<Page>,
}

impl Default for Section {
    fn default() -> Self {
        Self {
            name: "New section".into(),
            pages: vec![Page::default()],
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Book {
    pub name: String,
    pub sections: Vec<Section>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            name: "New notebook".into(),
            sections: vec![Section::default()],
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Library {
    version: u32,
    #[serde(default)]
    pub vertical_tabs: bool,
    #[serde(default = "default_word_wrap")]
    pub word_wrap: bool,
    #[serde(default)]
    pub horizontal_pages_left: bool,
    #[serde(default)]
    pub ribbon_hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_view: Option<bool>,
    #[serde(default)]
    pub backup_folder: String,
    pub books: Vec<Book>,
}

fn default_word_wrap() -> bool {
    true
}

pub type Location = (usize, usize, usize);
pub type Selection = std::collections::BTreeSet<Location>;

pub enum DeleteTarget {
    Notebook(usize),
    Section(usize, usize),
    Pages(Selection),
}

impl Library {
    pub fn write_synced(&self, file: &File) -> io::Result<()> {
        let mut writer = io::BufWriter::with_capacity(64 * 1024, file);
        serde_json::to_writer(&mut writer, self)?;
        writer.flush()?;
        file.sync_all()
    }

    pub fn validate(&self) -> io::Result<()> {
        if self.version != 1
            || self.books.is_empty()
            || self
                .books
                .iter()
                .any(|b| b.sections.is_empty() || b.sections.iter().any(|s| s.pages.is_empty()))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unsupported or incomplete notebook library",
            ));
        }
        Ok(())
    }

    /// The insertion boundary is measured before removal, so dragging downward
    /// or moving discontiguous rows preserves the visible order.
    pub fn move_pages(
        &mut self,
        pages: &Selection,
        dest: (usize, usize),
        boundary: usize,
    ) -> Selection {
        let mut insertion = boundary;
        let mut moved = Vec::with_capacity(pages.len());
        for &(b, s, p) in pages.iter().rev() {
            if (b, s) == dest && p < boundary {
                insertion -= 1;
            }
            let source = &mut self.books[b].sections[s].pages;
            moved.push(source.remove(p));
            if source.is_empty() && (b, s) != dest {
                source.push(Page::default());
            }
        }
        let end = insertion + moved.len();
        self.books[dest.0].sections[dest.1]
            .pages
            .splice(insertion..insertion, moved.into_iter().rev());
        (insertion..end).map(|p| (dest.0, dest.1, p)).collect()
    }

    pub fn delete_target(&mut self, target: &DeleteTarget, current: Location) -> Location {
        let (b, s, p) = current;
        match target {
            DeleteTarget::Notebook(index) => self.delete_book(*index),
            DeleteTarget::Section(book, index) => {
                let sections = &mut self.books[*book].sections;
                sections.remove(*index);
                if sections.is_empty() {
                    sections.push(Section::default());
                }
                if b != *book {
                    return current;
                }
                if s == *index {
                    return (b, s.min(sections.len() - 1), 0);
                }
                (b, s - usize::from(*index < s), p)
            }
            DeleteTarget::Pages(selected) => {
                let mut next = p;
                for &(bi, si, pi) in selected.iter().rev() {
                    let pages = &mut self.books[bi].sections[si].pages;
                    pages.remove(pi);
                    if pages.is_empty() {
                        pages.push(Page::default());
                    }
                    if (bi, si) == (b, s) && pi < p {
                        next -= 1;
                    }
                }
                (b, s, next.min(self.books[b].sections[s].pages.len() - 1))
            }
        }
    }

    pub fn delete_book(&mut self, index: usize) -> Location {
        self.books.remove(index);
        if self.books.is_empty() {
            self.books.push(Book::default());
        }
        (index.min(self.books.len() - 1), 0, 0)
    }

    pub fn search(&self, query: &str) -> Vec<Location> {
        let needle = query.trim().to_lowercase();
        let mut results = Vec::new();
        for (b, book) in self.books.iter().enumerate() {
            for (s, section) in book.sections.iter().enumerate() {
                for (p, page) in section.pages.iter().enumerate() {
                    if page.display_title().to_lowercase().contains(&needle)
                        || page.body.to_lowercase().contains(&needle)
                    {
                        results.push((b, s, p));
                    }
                }
            }
        }
        results
    }
}

pub struct Store {
    path: PathBuf,
    _lock: File,
}

impl Store {
    pub fn manages(&self, path: &std::path::Path) -> bool {
        let Some(root) = self.path.parent().and_then(|d| d.canonicalize().ok()) else {
            return false;
        };
        let resolved = path
            .canonicalize()
            .ok()
            .or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)));
        resolved.is_some_and(|p| {
            p == root.join("library.json")
                || p == root.join("library.lock")
                || p.starts_with(root.join("backups"))
        })
    }
    pub fn open(dir: PathBuf) -> io::Result<(Self, Library)> {
        fs::create_dir_all(&dir)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("library.lock"))?;
        lock.try_lock().map_err(|e| io::Error::other(format!("Could not lock the notebook library. Close any other XA Notes window and try again. {e}")))?;
        let store = Self {
            path: dir.join("library.json"),
            _lock: lock,
        };
        let library: Library = match fs::read(&store.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !crate::history::catalog(&dir.join("backups"))?.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "library.json is missing. With XA Notes closed, copy a snapshot from backups into this folder as library.json to recover your notes.",
                    ));
                }
                let book = Book {
                    name: "My notebook".into(),
                    sections: vec![Section {
                        name: "Quick notes".into(),
                        ..Section::default()
                    }],
                };
                let lib = Library {
                    version: 1,
                    vertical_tabs: false,
                    word_wrap: default_word_wrap(),
                    horizontal_pages_left: false,
                    ribbon_hidden: false,
                    code_view: None,
                    backup_folder: String::new(),
                    books: vec![book],
                };
                store.save(&lib)?;
                lib
            }
            Err(e) => return Err(e),
        };
        library.validate()?;
        Ok((store, library))
    }

    pub fn save(&self, library: &Library) -> io::Result<()> {
        let tmp = NamedTempFile::new_in(self.path.parent().unwrap())?;
        library.write_synced(tmp.as_file())?;
        tmp.persist(&self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_code_view_survives_reopening_and_auto_uses_each_filename() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut lib) = Store::open(dir.path().into()).unwrap();
        lib.books[0].sections.push(Section::default());
        lib.books[0].sections[1].pages[0].title = "example.lua".into();
        drop(store);
        for setting in [Some(true), Some(false), None] {
            let (store, _) = Store::open(dir.path().into()).unwrap();
            lib.code_view = setting;
            store.save(&lib).unwrap();
            drop(store);
            let (_, reopened) = Store::open(dir.path().into()).unwrap();
            let sections = &reopened.books[0].sections;
            assert_eq!(
                sections[0].pages[0].is_code(reopened.code_view),
                setting.unwrap_or(false)
            );
            assert_eq!(
                sections[1].pages[0].is_code(reopened.code_view),
                setting.unwrap_or(true)
            );
        }
    }

    #[test]
    fn saves_edits_across_reopen_and_locks_other_writers() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut lib) = Store::open(dir.path().into()).unwrap();
        assert!(Store::open(dir.path().into()).is_err());
        lib.books.push(Book::default());
        lib.books[1].sections[0].pages[0].body = "Café schedule".into();
        store.save(&lib).unwrap();
        drop(store);
        let (_, lib) = Store::open(dir.path().into()).unwrap();
        assert_eq!(lib.search("CAFÉ"), vec![(1, 0, 0)]);
    }

    #[test]
    fn older_libraries_start_with_horizontal_tabs_and_remember_layout_changes() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("library.json"), r#"{"version":1,"books":[{"name":"Journal","sections":[{"name":"Daily","pages":[{"title":"Friday","body":"Meeting notes"}]}]}]}"#).unwrap();
        let (store, mut lib) = Store::open(dir.path().into()).unwrap();
        assert!(!lib.vertical_tabs);
        assert!(!lib.horizontal_pages_left);
        lib.horizontal_pages_left = true;
        lib.vertical_tabs = true;
        assert!(lib.word_wrap);
        lib.word_wrap = false;
        store.save(&lib).unwrap();
        drop(store);
        let (_, reopened) = Store::open(dir.path().into()).unwrap();
        assert!(!reopened.word_wrap);
        assert!(reopened.vertical_tabs);
        assert!(reopened.horizontal_pages_left);
        assert_eq!(reopened.books[0].sections[0].pages[0].body, "Meeting notes");
    }

    #[test]
    fn reorders_discontiguous_pages_and_moves_the_group_without_losing_contents() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut lib) = Store::open(dir.path().into()).unwrap();
        lib.books[0].sections[0].pages = ["A", "B", "C", "D", "E"]
            .map(|body| Page {
                title: "Same title".into(),
                body: body.into(),
                ..Page::default()
            })
            .to_vec();
        let moved = lib.move_pages(&[(0, 0, 1), (0, 0, 3)].into(), (0, 0), 5);
        let bodies = |section: &Section| {
            section
                .pages
                .iter()
                .map(|p| p.body.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(bodies(&lib.books[0].sections[0]), ["A", "C", "E", "B", "D"]);
        let moved = lib.move_pages(&moved, (0, 0), 0);
        assert_eq!(bodies(&lib.books[0].sections[0]), ["B", "D", "A", "C", "E"]);
        lib.books.push(Book::default());
        lib.move_pages(&moved, (1, 0), 0);
        store.save(&lib).unwrap();
        drop(store);
        let (_, reopened) = Store::open(dir.path().into()).unwrap();
        assert_eq!(bodies(&reopened.books[0].sections[0]), ["A", "C", "E"]);
        assert_eq!(bodies(&reopened.books[1].sections[0]), ["B", "D", ""]);
    }

    #[test]
    fn preserves_damaged_library() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("library.json");
        fs::write(&file, "broken").unwrap();
        assert!(Store::open(dir.path().into()).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "broken");
    }
}
