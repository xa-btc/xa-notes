# XA Notes user guide

## Opening and editing files

Choose **File → Open files** or press **Ctrl+O** to open one or more files in the current section. You can also drop files from Explorer into the window. XA Notes autosaves body edits to the original file and keeps a copy in the notebook. **Ctrl+S** saves immediately. Open an already-linked file again to refresh its disk contents when it has no pending edits.

The editor supports UTF-8 and BOM-marked UTF-16, preserves their byte-order marks and the original LF or CRLF convention, and reports files it cannot decode. If a file changes on disk before XA Notes saves, the edited notebook copy remains available and XA Notes reports the conflict. **File → Keep as notebook copy** disconnects the page so you can reopen the disk version alongside it. For a page marked **Notebook copy only**, choose **File → Link this page and save to original** to keep editing that same page and write its draft to the source file. XA Notes asks before replacing differing disk contents. **File → Open original for editing** opens the disk version instead. Linked pages report **Saved to file and notebook** after writeback. Restoring a page or section from the Backups window also creates independent notebook copies.

## Working with notes

- Click **Home** or **View** to switch ribbon tabs. Double-click either tab to collapse or expand its controls.
- Drag a section tab to the insertion line before or after another tab in either layout to reorder sections within the notebook.
- Under **View → Horizontal tabs**, choose **Page list → Left** or **Right**. The default is right. **Vertical tabs** keeps sections and pages on the left. XA Notes remembers your horizontal placement when you switch layouts or reopen the library.
- Use the notebook dropdown to switch notebooks. Open **Notebook** to create a notebook or rename the current notebook or section. Use **+ Section** and **+ Add page** to add notes.
- Click the page title to rename it, or click the body to write.
- Type in **Search all pages** to find text in page titles and bodies across notebooks. Select a result to edit it, then clear the search box to see its location in the sidebar.
- **Ctrl-click** page rows to add or remove them from the selection. Right-click any selected row and choose **Move** to send the group to a section in any notebook.
- Drag selected pages onto a section tab to move them there, or drop them at the blue line between page rows to reorder them. The group keeps its original page order. An emptied source section gets a blank page.
- Right-click a page or a section tab and choose **Rename**. Enter the new name and press **Enter** or click **Rename**.
- Right-click a page and choose **Save As…** to save its text to a file. Later edits autosave to that file, including after restarting XA Notes. Images and paragraph alignment remain in the notebook.
- Right-click a page to copy its name, its full notebook / section / page location, or its containing section location. Imported pages with a recorded source also offer **Copy file path**, **Copy file name**, and **Copy file location** (the original Windows folder). The source path stays with the page when you move or rename it.
- Press **Ctrl+F** to find text in the current page or **Ctrl+H** to replace it. Use **Previous** and **Next** to move between literal matches, and **Replace all** to update every match in that page, including folded code. **Match case** is optional. Replacements follow normal autosave, including writeback for linked files.
- **Ctrl+click** an underlined HTTP, HTTPS, or www link in page text to open it in your default browser.
- Right-click in the note body for **Cut**, **Copy**, **Paste**, **Select all**, **Find**, **Replace**, and **Word wrap**. **Alt+Z** toggles word wrap across all notebooks.
- In code view, click **−** beside a multiline brace block or Lua function/control block to collapse it. Click **+** to expand. Folding changes the display only.
- **Word wrap** fits long lines to the editor width and remembers your choice across all pages, sections, notebooks, and restarts. Wrapping starts on. Toggling wrap preserves the text and line breaks.
- Use **Home** to align the current or selected paragraphs left, center, or right. Alignment is notebook formatting. Open **List styles** beside the indent buttons to choose a marker. Bullets, dashes, numbers, Discord block quotes (`> `), and indentation are plain text and copy or save with the note. Click the same list style again to remove it. In note view, **Enter** continues a list or quote and an empty item ends it.
- Paste a screenshot or copied image into the page body with **Ctrl+V** or **right-click → Paste**. Each image starts at the caret and floats over the text. Drag the image to move it, or drag its lower-right handle to resize it proportionally. Notebook backups include its position and size. On linked text files, the notebook stores the images and the file stores the text. Right-click an image to remove it.
- **Code view** automatically uses the source filename, or the page title for ordinary notes, to choose syntax highlighting for JSON, Markdown, Lua, HTML, batch files, and other recognized code extensions. Toggle **Code view** to turn it on or off for every page in every notebook. XA Notes remembers the setting after restart. Click **Auto** to resume filename detection.
- **Ctrl+click** the file path at the bottom right of a linked page to select the file in File Explorer. You can also right-click an imported page and choose **Show in File Explorer** to select the original file in its folder. If the file has moved or been deleted, XA Notes opens its recorded folder when available.
- Right-click a page, a Ctrl-selected group of pages, or a section tab and choose **Delete**. Review the listed pages or the section name and page count, then confirm or cancel. XA Notes creates a local backup before removing anything.
- Choose **Notebook → Delete notebook…** to remove the selected notebook after confirmation. XA Notes first saves a recovery copy containing all current edits. Deleting the last notebook leaves a new blank notebook.
- Press **Ctrl+N** to add a page to the current section. Edits save after a 350 ms typing pause, after five seconds of continuous editing, or on normal close. **Ctrl+S** saves pending edits immediately.

## Storage

The library lives in `%LOCALAPPDATA%\XA Notes\library.json`. Close XA Notes and copy this file to back it up. To use another folder, set `XA_NOTES_HOME` before launching. Each library allows one open writer. Saves replace the file atomically, and a read error appears in the window if an existing library cannot be opened.

## Backup and recovery

Open **File → Backups and recovery** to view local snapshots, create one immediately, or preview a saved notebook, section, and page. **Restore notebook as a copy** adds the selected notebook to the library. **Copy page into current section** adds just the selected page to the section you were viewing when you opened Backups. **Copy section into current notebook** restores the selected section and all its pages together. Each restore adds a copy and preserves your current notes.

The `backups` folder beside `library.json` keeps 12 session-opening snapshots, 24 hourly snapshots, 30 daily snapshots, 30 manual snapshots, and 30 snapshots taken immediately before page, section, or notebook deletions. Hourly and daily snapshots capture the first saved edit in each active UTC period. A normal save can succeed even if a scheduled backup fails. Deletion requires a successful local recovery copy.

To keep a second copy, enter an absolute folder on another drive or a network share dedicated to this library, select **Apply**, then **Back up now**. XA Notes writes manual and scheduled hourly and daily copies under `XA Notes snapshots` in that folder. Check the external snapshot status before disconnecting the drive or exiting. Local saves continue if the destination is offline.

To recover a whole library from a local or external snapshot, close XA Notes, move the existing `library.json` to a safe location, and copy the chosen snapshot into the library folder as `library.json`. Reopen XA Notes to verify it. The app leaves a damaged library intact and reports a missing library when it finds existing local snapshots.
