use crate::library::Library;
use chrono::{DateTime, Utc};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const STAMP: &str = "%Y-%m-%d_%H-%M-%S%.9f";
const GROUPS: [(&str, usize); 5] = [
    ("hourly", 24),
    ("daily", 30),
    ("session", 12),
    ("before-delete", 30),
    ("manual", 30),
];

pub struct History {
    pub root: PathBuf,
    pub message: String,
    hour: Option<i64>,
}

pub fn entries(root: &Path, group: &str) -> io::Result<Vec<PathBuf>> {
    let directory = match fs::read_dir(root.join(group)) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut paths = Vec::new();
    for entry in directory {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && path.extension().is_some_and(|s| s == "json")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| chrono::NaiveDateTime::parse_from_str(s, STAMP).is_ok())
        {
            paths.push(path);
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    Ok(paths)
}

pub fn catalog(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for (group, _) in GROUPS {
        files.extend(entries(root, group)?);
    }
    files.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    Ok(files)
}

pub fn load(path: &Path) -> io::Result<Library> {
    let mut library: Library = serde_json::from_slice(&fs::read(path)?)?;
    for page in library
        .books
        .iter_mut()
        .flat_map(|b| &mut b.sections)
        .flat_map(|s| &mut s.pages)
    {
        page.link = None;
    }
    library.validate()?;
    Ok(library)
}

pub fn snapshot(
    root: &Path,
    group: &str,
    time: DateTime<Utc>,
    library: &Library,
) -> io::Result<PathBuf> {
    let (_, keep) = GROUPS
        .iter()
        .find(|(name, _)| *name == group)
        .expect("known snapshot category");
    let dir = root.join(group);
    fs::create_dir_all(&dir)?;
    let stamp = time.format(STAMP).to_string();
    let name = format!("{stamp}.json");
    let previous = entries(root, group)?;
    let prefix = match group {
        "hourly" => Some(&stamp[..13]),
        "daily" => Some(&stamp[..10]),
        _ => None,
    };
    if let Some(existing) = prefix.and_then(|prefix| {
        previous
            .iter()
            .find(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
    }) {
        return Ok(existing.clone());
    }
    let tmp = NamedTempFile::new_in(&dir)?;
    library.write_synced(tmp.as_file())?;
    let file = dir.join(name);
    tmp.persist_noclobber(&file)?;
    let paths = entries(root, group)?;
    for old in paths.into_iter().skip(*keep) {
        fs::remove_file(old)?;
    }
    Ok(file)
}

impl History {
    pub fn new(dir: &Path) -> Self {
        Self {
            root: dir.join("backups"),
            message: String::new(),
            hour: None,
        }
    }

    pub fn delete_with_backup(
        &mut self,
        library: &mut Library,
        target: &crate::library::DeleteTarget,
        current: crate::library::Location,
    ) -> io::Result<crate::library::Location> {
        self.capture("before-delete", library)?;
        Ok(library.delete_target(target, current))
    }

    pub fn capture(&mut self, group: &str, library: &Library) -> io::Result<()> {
        let now = Utc::now();
        let result = snapshot(&self.root, group, now, library);
        self.message = match &result {
            Ok(file) => format!(
                "Local snapshot • {} UTC",
                file.file_stem().unwrap().to_string_lossy()
            ),
            Err(e) => format!("Local backup failed: {e}"),
        };
        result.map(|_| ())
    }

    pub fn scheduled(&mut self, library: &Library) -> bool {
        let hour = Utc::now().timestamp() / 3600;
        if self.hour == Some(hour) {
            return false;
        }
        if self.capture("hourly", library).is_ok() && self.capture("daily", library).is_ok() {
            self.hour = Some(hour);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Book, Section, Store};

    #[test]
    fn page_and_section_deletions_require_recoverable_snapshots() {
        use crate::library::{DeleteTarget, Page};
        let dir = tempfile::tempdir().unwrap();
        let (_store, mut lib) = Store::open(dir.path().into()).unwrap();
        let mut history = History::new(dir.path());
        lib.books[0].sections[0].pages = ["one", "two", "three"]
            .map(|body| Page {
                body: body.into(),
                ..Page::default()
            })
            .to_vec();
        let pages = DeleteTarget::Pages([(0, 0, 0), (0, 0, 2)].into());
        fs::write(&history.root, "blocked").unwrap();
        let before = serde_json::to_vec(&lib).unwrap();
        assert!(
            history
                .delete_with_backup(&mut lib, &pages, (0, 0, 2))
                .is_err()
        );
        assert_eq!(serde_json::to_vec(&lib).unwrap(), before);
        fs::remove_file(&history.root).unwrap();
        assert_eq!(
            history
                .delete_with_backup(&mut lib, &pages, (0, 0, 2))
                .unwrap(),
            (0, 0, 0)
        );
        assert_eq!(lib.books[0].sections[0].pages[0].body, "two");
        let copy = load(&catalog(&history.root).unwrap()[0]).unwrap();
        assert_eq!(serde_json::to_vec(&copy).unwrap(), before);
        lib.books[0].sections[0].name = "Research".into();
        let before_section = serde_json::to_vec(&lib).unwrap();
        history
            .delete_with_backup(&mut lib, &DeleteTarget::Section(0, 0), (0, 0, 0))
            .unwrap();
        lib.validate().unwrap();
        assert!(lib.books[0].sections[0].pages[0].body.is_empty());
        assert!(
            catalog(&history.root)
                .unwrap()
                .iter()
                .any(|p| fs::read(p).unwrap() == before_section)
        );
    }

    #[test]
    fn moves_across_sections_and_books_then_recovers_a_deleted_notebook() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut lib) = Store::open(dir.path().into()).unwrap();
        let mut history = History::new(dir.path());
        lib.books[0].sections.push(Section::default());
        lib.books.push(Book::default());
        let page = &mut lib.books[0].sections[0].pages[0];
        page.title = "Meeting".into();
        page.body = "Discussion and decisions".into();
        let moved = lib.move_pages(&[(0, 0, 0)].into(), (0, 1), 1);
        let dest = *lib.move_pages(&moved, (1, 0), 1).first().unwrap();
        assert_eq!(lib.search("decisions"), vec![dest]);
        assert_eq!(lib.books[1].sections[0].pages[dest.2].title, "Meeting");
        history.capture("before-delete", &lib).unwrap();
        lib.delete_book(1);
        store.save(&lib).unwrap();
        assert!(lib.search("decisions").is_empty());
        let snapshot = load(&catalog(&history.root).unwrap()[0]).unwrap();
        lib.books.push(snapshot.books[1].clone());
        assert_eq!(lib.search("decisions"), vec![dest]);
        lib.delete_book(0);
        assert_eq!(lib.delete_book(0), (0, 0, 0));
        lib.validate().unwrap();
    }

    #[test]
    fn retention_preserves_unrelated_files_and_first_snapshot_per_bucket() {
        let dir = tempfile::tempdir().unwrap();
        let (_, mut lib) = Store::open(dir.path().into()).unwrap();
        let root = dir.path().join("backups");
        let start = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let unrelated = root.join("hourly").join("personal.json");
        for offset in 0..31 {
            let now = start + chrono::Duration::days(offset);
            snapshot(&root, "daily", now, &lib).unwrap();
            let hour = snapshot(&root, "hourly", now, &lib).unwrap();
            if offset == 0 {
                fs::write(&unrelated, "keep").unwrap();
            }
            lib.books[0].name = format!("Edit {offset}");
            assert_eq!(
                hour,
                snapshot(&root, "hourly", now + chrono::Duration::seconds(1), &lib).unwrap()
            );
            assert_ne!(load(&hour).unwrap().books[0].name, lib.books[0].name);
        }
        assert_eq!(entries(&root, "hourly").unwrap().len(), 24);
        assert_eq!(entries(&root, "daily").unwrap().len(), 30);
        assert_eq!(fs::read_to_string(unrelated).unwrap(), "keep");
    }

    #[test]
    fn missing_library_with_snapshots_requires_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let (store, lib) = Store::open(dir.path().into()).unwrap();
        History::new(dir.path()).capture("session", &lib).unwrap();
        drop(store);
        fs::remove_file(dir.path().join("library.json")).unwrap();
        assert!(Store::open(dir.path().into()).is_err());
        assert!(!dir.path().join("library.json").exists());
    }
}
