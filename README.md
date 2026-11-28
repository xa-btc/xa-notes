# XA Notes

XA Notes is a native Windows notebook for writing notes, collecting screenshots, and editing text or code files alongside them. Organize pages into notebooks and sections, search across the whole library, and keep your notes on disk with automatic saves and recovery snapshots.

![XA Notes showing a garden journal with horizontal section tabs, a planting checklist, and the page list on the right](docs/screenshots/notebook.png)

## Get started

If you have already built XA Notes, double-click **XA Notes.lnk** in the project folder. For a fresh source checkout, install Python 3, the stable Rust MSVC toolchain, and Visual Studio C++ Build Tools. Run the following in PowerShell from the project folder. The builder creates the release executable and refreshes the shortcut.

```powershell
python 1.Build.py
```

1. Launch XA Notes and use **Notebook** to create or rename a notebook.
2. Choose **+ Section**, then **+ Add page**. Click the title to name the page and the body to start writing. Edits save automatically.
3. Paste an image into a page with **Ctrl+V**, then drag it into position or resize it from the lower-right corner. Use **Search all pages** to find a note later by its title or body.

## Work with text and code files

**Ctrl+O** opens a file as a linked page. Text edits autosave to both the notebook and the original file. **Save As…** links an existing note to a file. To edit independently, choose **File → Keep as notebook copy**. If another editor changes a linked file, XA Notes keeps your draft and reports the conflict. Images and paragraph alignment stay in the notebook.

Code view selects syntax highlighting from the filename or page title. In the sample below, `beds.json` shows highlighted JSON and fold controls. **View → Vertical tabs** places sections and pages beside the editor. Horizontal tabs can put the page list on either side.

![XA Notes with vertical navigation, a JSON page in code view, and folding controls beside its nested blocks](docs/screenshots/code-view.png)

| Action | Shortcut |
| --- | --- |
| Add a page | Ctrl+N |
| Open files | Ctrl+O |
| Save pending edits | Ctrl+S |
| Find or replace within the current page | Ctrl+F or Ctrl+H |
| Toggle word wrap | Alt+Z |

## Storage and recovery

The default library is `%LOCALAPPDATA%\XA Notes\library.json`. **File → Backups and recovery** lets you preview snapshots and restore a page, section, or notebook as a copy. You can also configure a second backup destination. Both screenshots above use an invented garden journal in a separate library.

The user guide covers linked-file conflicts, moving pages between notebooks, image editing, snapshot retention, and whole-library recovery. [XA Notes user guide](docs/user-guide.md)

## Development

XA Notes is written in Rust using eframe and egui. To check a source change, run the following from the project folder.

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Artcraft’s native Rust applications provided the desktop reference. LeanRea was used to examine Artcraft’s public materials. [Artcraft](https://getartcraft.com/) · [LeanRea](https://github.com/aicodeking/leanrea)

## License

[AGPL-3.0-or-later](LICENSE)
