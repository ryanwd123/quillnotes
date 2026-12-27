![QuillNotes icon](https://raw.githubusercontent.com/ryanwd123/quillnotes/main/assets/icon.png)
# QuillNotes
A native note taking app, markdown editor, and viewer

It is a single native executable (about 1000 KB) built on Win32, Direct2D and DirectWrite through [`windows-rs`](https://github.com/microsoft/windows-rs).

![QuillNotes screenshot](https://raw.githubusercontent.com/ryanwd123/quillnotes/main/assets/screenshot.png)

## Install
Currently Windows only. 
- Download the Windows portable executable from [releases](https://github.com/ryanwd123/quillnotes/releases).
- Alternatively, install with pipx: `pipx install quillnotes`

## How it works

The file stays plain Markdown; QuillNotes never converts it to another format.

* Lines you are editing (the cursor line, or every line in the selection) show their Markdown syntax, dimmed. Block prefixes such as `#`, `-` and `>` hang into the margin so the text does not shift.
* All other lines are rendered: hidden delimiters, real bullets and checkboxes, numbered lists, quote bars, callouts, code blocks, tables, rules, and local images.
* Code blocks and tables switch to source as a whole when the cursor enters them.
* Misspelled words in prose get a red wavy underline from Windows' built-in spell checker, in the user's language. Right-click one for suggestions, Add to Dictionary (the Windows user dictionary) or Ignore. Code, link targets, URLs, `[[note names]]` and words with digits or path characters are not checked, nor is the word being typed. **View: Toggle Spell Check** turns it off.
* Code blocks are syntax highlighted when the fence names a language QuillNotes knows: Rust, Python, JavaScript/TypeScript, C/C++/C#/Java/Kotlin/Swift, Go, shell, PowerShell, JSON, TOML/INI/YAML, SQL, HTML/XML and Power Query M. The fence names for each are listed in the help page; to add a language, add an entry to `LANGS` in `src/highlight.rs`.
* Headings fold: `Ctrl+Shift+[` hides the section under the heading the caret is in and leaves a `⋯` after it; click the `⋯` or press `Ctrl+Shift+]` to unfold, or run **View: Unfold All Headings**.
* Click the view mode at the right of the status bar to cycle through the modes (or run **View: Cycle View Mode**); the mode is remembered:
  * **Live**: the lines being edited show their Markdown source.
  * **Live 2**: like Live, but lines look the same while edited, so the page does not shift as the caret moves. Inline syntax (bold, code, links, `[[wiki links]]`, entities, callout markers) stays hidden and the caret steps over it; Backspace and Delete remove the character you see, and a link or span left empty goes with its syntax. List bullets, numbers and checkboxes stay drawn (click a checkbox to toggle it). Heading `#` and quote `>` markers show in the margin. `Ctrl+K` opens a small editor with the link's text and URL (use `[[note]]` as the URL for a wiki link; clear the URL to remove the link); away from a link it inserts one, using the selection as its text. Blank lines are one text line tall, code fences and rules keep their rendered height while their source shows, and an image stays an image under the caret (a bold caret before or after it; Backspace/Delete remove it whole; double-click shows its source).
  * **View**: everything rendered and read-only.
  * **Source**: plain Markdown. `Ctrl+Shift+V` toggles it.

Supported syntax: ATX headings; paragraphs; bold, italic, strikethrough, `==highlight==` and inline code; links, autolinks, bare URLs, `[[wiki links]]`; images; bullet, numbered and task lists with nesting; blockquotes and `> [!NOTE]` callouts; fenced code; YAML front matter; GFM tables; thematic breaks; HTML comments; backslash escapes; and HTML entities.

## Keyboard

Shortcuts follow VS Code's defaults where they don't clash with Markdown formatting: `Ctrl+I` and `Ctrl+K` stay italic and link, as in other Markdown editors, and bold is `Ctrl+Shift+B` so that `Ctrl+B` can toggle the explorer as in VS Code. The full list is [`assets/help.md`](https://github.com/ryanwd123/quillnotes/blob/main/assets/help.md), shown rendered by **Help: Keyboard Shortcuts** in the command palette. Shortcuts can be changed in `keymap.ini` (see [Command palette](#command-palette)). The highlights:

| | |
| --- | --- |
| `F1` / `Ctrl+Shift+P`, `Ctrl+P`, `Ctrl+R` | Command palette, go to file, recent folders |
| `Ctrl+Shift+F` | Search the folder's Markdown files |
| `Ctrl+B`, `Ctrl+Shift+E`, `Ctrl+0` | Show / hide the explorer, switch focus to / from it, focus it |
| `Ctrl+Shift+O` | Show / hide the outline |
| `Ctrl+Shift+2` (or `@` in `Ctrl+P`) | Go to a heading in this note |
| `Ctrl+Shift+[` / `Ctrl+Shift+]` | Fold / unfold the section the caret is in |
| `Alt+Left/Right`, mouse back/forward | Previous / next file |
| `Ctrl+Shift+B` `Ctrl+I` `Ctrl+E` `Ctrl+K` | Bold, italic, code, link |
| `Ctrl+Shift+X`, `Ctrl+Shift+H` | Strikethrough, highlight |
| `Ctrl+1`…`6`, `Ctrl+Shift+7/8/9`, `Ctrl+Shift+.` | Headings, lists, tasks, quote |
| `Enter`, `Tab`, `Shift+Tab` | Continue, indent and outdent lists |
| `Alt+C` | Toggle a task's checkbox |
| `Ctrl+F`, `F3`, `Ctrl+G` | Find, find next, go to line (in the status bar) |
| `Ctrl+H` | Replace: `Tab` to the replacement, `Enter` replaces one, `Ctrl+Enter` all |
| `Ctrl+D`, `Ctrl+L` | Select word / next occurrence, select line |
| `Alt+Up/Down`, `Shift+Alt+Up/Down`, `Ctrl+Shift+K` | Move, copy, delete lines |
| `Ctrl+Enter` / `Ctrl+Shift+Enter` | Insert a line below / above |
| `Ctrl+/` | Toggle comment |
| `Ctrl+Shift+C` | Copy as HTML (the selection, or the whole note) |
| `Ctrl+Shift+V`, `Ctrl+Shift+T`, `Ctrl+=`/`-`/`Numpad0` | Source mode, theme, zoom (5% steps) |
| `Ctrl+W`, `Ctrl+Shift+W`, `Ctrl+Q` | Close file, close window, quit (close every window) |

### Folders

A window can have one folder open, like a VS Code workspace (subfolders included, no multi-root). Open one with **File: Open Folder…** in the palette, `Ctrl+R`, or `quillnotes.exe C:\path\to\folder`. Started without arguments, QuillNotes reopens the last folder and the file that was open in it. A folder opens where it was left: the caret and scroll in that file, and the `Alt+Left` history of files before it.

* `Ctrl+P` lists the folder's Markdown and text files by name, with their subfolder shown on the right. The search matches the name and the folder, so `2024 jan` finds `projects/2024/jan.md`. Files visited in this window come first, the last one on top.
* `Ctrl+Shift+F` searches the text of the folder's Markdown files (not `.txt` or other files) and lists each matching line with its file and line number. The search is case-insensitive and starts with the selected text; the open file is searched as edited, even unsaved. The search is a panel across the top third of the editor: `Up` and `Down` show each result in the editor below it, centered, without opening it. `Enter` opens the file with the match selected, and `F3` then goes on to the next match in it. `Escape` clears the search, and again closes it, going back to where you were.
* `Ctrl+R` lists recent folders, with **Open Folder…** first. `Shift+Delete` removes the highlighted folder from the list (the folder itself is not touched).
* The **explorer** (`Ctrl+B` to show or hide, `Ctrl+Shift+E` to switch focus to or from it, `Ctrl+0` to focus it) shows the folder tree, skipping hidden folders such as `.git`, `node_modules` and build output tagged with `CACHEDIR.TAG` (like Rust's `target`). Click or press `Enter` to open a file; non-text files open in their usual app. `Delete` moves to the Recycle Bin after a confirmation (turn it off in **Preferences: Open Settings**). `F2` renames, and a name like `archive/old.md` moves the file. `Ctrl+X` / `Ctrl+V` or drag and drop move files and folders. Right-click for New File, New Folder, Rename, Delete, Copy Path and Reveal in File Explorer. `Shift+Alt+C` (**File: Copy Path of Active File**) copies the open file's path, or the selected entry's while the explorer has focus. If the open file is moved or renamed, the editor follows it, and when other notes link to a moved note (`[[name]]` or relative `.md` links) QuillNotes offers to update those links and the relative links inside it. With the explorer focused, `A` starts a new file and `Shift+A` a new folder; the header has buttons for both, and a funnel that shows only Markdown files (hiding `data` folders and everything else). Drag the edge of the explorer or the outline to resize it; the width is remembered.
* With a folder open, **Save As** (and saving a new note) asks for the path in the palette instead of the Windows dialog. It starts in the note's folder; type a name, with `/` or `\` between folders. Missing folders are created, and `.md` is added unless the name has a text extension. The folder's subfolders are listed as you type: `Tab` (or picking one) completes the highlighted folder, or with no name typed yet fills in the suggested one. A note outside the folder still uses the Windows dialog, and **Preferences: Open Settings** turns the palette off.
* **Preferences: Folder Settings** in the palette holds per-folder settings: autosave on or off, and the delay in seconds after the last edit. With autosave on, switching files, closing the window, and signing out save instead of asking. Folder settings live in QuillNotes's settings file, not in the folder.
* `Alt+D` opens today's daily note, `YYYY-MM-DD.md` in the daily notes folder (`journal` unless changed in Folder Settings), and makes it if needed: from the template note set there, with `{{date}}` and `{{title}}` replaced by the date, or with a `# YYYY-MM-DD` heading. **File: Previous Daily Note** and **File: Next Daily Note** step through the existing ones (unbound; give them keys in `keymap.ini`).
* The window title is the folder's name. A bar above the document shows the open file's name, a dot when it has unsaved changes, and its subfolder.
* `Alt+Left` / `Alt+Right` and the mouse back / forward buttons move through the files opened in the window, returning to where you were in each.

When the open file changes on disk (a sync, `git pull`, another editor), QuillNotes reloads it when the window gets focus, keeping the caret and scroll; the reload is one undo step. With unsaved changes it asks first. Saving over a file that changed since it was read asks before overwriting it, and autosave pauses instead.

The zoom level and the window's size, position and maximized state are remembered between runs. A saved position on a monitor that is no longer connected is ignored.

### Links, attachments and the outline

* Rendered links are blue on a light blue background and open with a click (the hand cursor shows when a click will open one). On the line being edited, a click places the cursor and `Ctrl+Click` opens the link.
* Typing `[[` in a folder lists its notes; pick one to complete the link. A `[[name]]` link is looked up next to the note, then from the folder root, then by file name anywhere in the folder. A link to a note that doesn't exist is drawn grey and underlined; clicking it starts that note.
* Typing `#` in the `[[` list takes the highlighted note and lists its headings in order (`[[#` lists this note's); picking one completes `[[note#Heading]]`. Clicking such a link, `[[#Heading]]` or `file.md#heading` opens the note at that heading, matched as an anchor (ignoring case, spaces and punctuation).
* With a folder open, dropping files on a note copies them into a `data` folder next to it and links them with a relative path, at the drop caret that follows the mouse. Images are linked as images on a line of their own, so they render. Files already inside the folder are linked where they are. `Ctrl+V` does the same for files copied in File Explorer, and saves a copied image as `data/pasted-<date-time>.png`. Without a folder, dropping a file opens it.
* Right-click a link to copy its URL. Right-click a code block or inline code to copy it; `Ctrl+C` with nothing selected does the same while the cursor is in code.
* `Ctrl+Shift+C` (**Edit: Copy as HTML**) copies the selection, or the whole note when nothing is selected, as HTML: pasting into email, Word or a web editor keeps the headings, lists, tables, code blocks, links and images (local images as `file:` links). Plain-text editors get the HTML source. Comments and front matter are left out, and wiki links become their text.
* `Ctrl+Shift+O` shows the document's headings in a panel on the right. The heading the cursor is under is highlighted, and clicking one jumps to it. Below the headings, **Backlinks** lists the folder's other notes that link to this one (`[[wiki]]` or relative `.md` links, not those in code) with the linking line; click one to open it there.

### Command links

A link whose target starts with `run:` launches a program, and `shell:` runs its text with `cmd /c`:

```markdown
[run my script](<run:%USERPROFILE%\venv\Scripts\python.exe my_script.py> "cwd=%USERPROFILE%\proj")
[build & log](<shell:cd /d %USERPROFILE%\proj && make > build.log 2>&1> "wait")
```

`run:` expands `%VARS%` itself and resolves a relative program against the working folder; `shell:` leaves the text to `cmd`. Options go in the title as `key=value` pairs separated by `;`: `cwd=` (default: the note's folder), `window=hidden|show|keep` (default `show` for `run:`, `hidden` for `shell:`), `wait` (report the exit code) or `detach` (the default), and `confirm` (always ask).

The first click shows the full command and asks before running it. QuillNotes then stores a hash of the command and folder as trusted, so a link that changes asks again. Errors and, with `wait`, non-zero exit codes show in the status bar. Command links are drawn as black text on light green with a ▶ (`run:`) or `$` (`shell:`) glyph, and hovering one shows the command as it will run.

CommonMark does not allow `>` inside a `<...>` link target, but commands often need it: in a command link the target ends at the first `>` that is followed by an optional title and `)`. Other Markdown tools will not render such a link.

### Slash menu

Type `/` at the start of a line or after a space to open a small menu at the cursor. Keep typing to filter it (`/co`, `/h2`). `Up`/`Down` select, `Enter` or `Tab` inserts, and `Esc` closes it and leaves what you typed. The typed `/command` is replaced, and one `Ctrl+Z` undoes the whole insertion.

* **Code block** inserts a fenced code block with the cursor inside it. On a line that already has text, the block goes below it, inside the same list item or quote.
* **Table** inserts a table with a header row and one empty row, with the first header selected so you can type over it.
* **Task** turns the line into a task.
* **Heading 1** to **Heading 5** turn the current line into that heading.
* **Horizontal rule** inserts `---` (after a blank line when under a paragraph, so it is not read as a heading underline).
* **Today**, **Yesterday** and **Tomorrow** insert the date as `YYYY-MM-DD`.
* **Run command**, **Shell command** and **Start command** insert command link templates.

A `/` inside a word (`a/b`, URLs) or inside a code block does not open the menu. Items are defined in `src/slash.rs`.

### Tables

With the cursor in a table, the table stays rendered and you edit it cell by cell. The cell with the cursor is outlined.

| Key | In a table |
| --- | --- |
| `Tab` / `Shift+Tab` | Next / previous cell, selecting its text; `Tab` in the last cell adds a row |
| `Up` / `Down` | Same column in the row above / below; past the edge, leave the table |
| `Left` / `Right` | Move within the cell, continuing into the next cell at its edge |
| `Home` / `End` | Start / end of the cell |
| `Enter` | Next row (adds one at the bottom) |
| `Ctrl+Enter` | Insert a row below |
| `Shift+Up` / `Shift+Down` | Select cells down the column; `Delete` empties them, `Ctrl+C` copies them |

Typing `|` in a cell stores it as `\|`, and pasted text is kept to one line.

With the mouse near the table, a **+** strip on the right adds a column and one along the bottom adds a row. A handle above the hovered column, or a right-click on any cell, opens a menu to align the column left, center or right, insert or delete rows and columns, or delete the table. The same actions are in the command palette as `Table: …`. Structural changes rewrite the table's Markdown with padded columns, as one undo step.

To work with a table as Markdown text, select from outside it into it (for example, drag from the line above): the whole table then shows its source, so you can copy it, or delete it with the surrounding text.

### Command palette

`Ctrl+Shift+P` opens a searchable list of commands. The search is split into space-separated terms, and an item matches when it contains every term in any order. For example, `mono cas` finds *Cascadia Mono*. Use `Up`/`Down` (or the mouse) to select, `Enter` to run, and `Esc` to close. Settings are saved to `%APPDATA%\QuillNotes\settings.ini`.

* **Font: Change Editor Font** lists every installed font, with each name drawn in its own typeface. The document previews the highlighted font live. `Enter` keeps it and `Esc` reverts. Code blocks and inline code stay monospace.
* **Font: Change Code Font** does the same for code blocks and inline code, listing monospaced fonts first.
* **Font: Code Font Size** and **Preferences: UI Font Size** open the rendering options at that setting: code text relative to the text around it, and the size of the status bar, explorer, outline, palette and menus.
* **Preferences: Open Settings** lists general settings, toggled with `Enter` or `Left`/`Right`: confirm before deleting from the explorer, and choose the save path in the palette when a folder is open (both on by default). **Popups: Frame style** cycles how the palette, find widget, link editor and menus are framed: a soft shadow (the default), a plain border, a bold border or an accent-colored border.
* **View: Rendering Options** lists every option with its current value. Type to filter, `Left`/`Right` to adjust (`Shift` for bigger steps), and `Enter` to toggle. Changes apply and save immediately. The options are:
  * bullet style (dot or dash);
  * always show the `#` markers on headings (dimmed, in the margin), not only while editing the heading;
  * a line under each heading level, set separately for H1 to H6;
  * spacing around paragraphs, above and below headings, before and after lists, and between list items;
  * list and quote indent, blank-line height, code block padding, table cell padding, and horizontal rule spacing;
  * line height, content width, code font size and UI font size;
  * fit content to the window width, in place of the fixed content width;
  * reset to defaults.

* **Preferences: Open Settings Folder** opens `%APPDATA%\QuillNotes` in Explorer.
* **Preferences: Write keymap.ini** writes `%APPDATA%\QuillNotes\keymap.ini` with every command and its current keys, then opens it in the app for `.ini` files. Each line is `command = keys`, such as `redo = Ctrl+Y, Ctrl+Shift+Z`; an empty value removes the shortcut, and commands left out keep their defaults. Palette commands without a default shortcut (fonts, folder settings, table actions, …) are listed with an empty value, ready to be given one. A key given to a command in the file is taken from any command that has it by default. The file is reloaded when QuillNotes gets focus (or when it is saved in QuillNotes), and problems in it show in the status bar. Caret movement, Enter, Tab, Backspace, Delete, and keys inside the palette, explorer and tables stay fixed. Writing it again keeps changed keys but not comments, so QuillNotes asks first.
* **Preferences: Write theme.ini** does the same for colors: it writes `%APPDATA%\QuillNotes\theme.ini` with every color of the `[light]` and `[dark]` themes as `name = #RRGGBB` (or `#AARRGGBB` with transparency) and opens it. Colors left out keep their defaults; the file is reloaded on focus or when saved in QuillNotes, and problems show in the status bar.

To add a command, add a variant to `Command` and an entry to `COMMANDS` in `src/palette.rs`, then handle it in `App::palette_accept`. To give it a shortcut, add an `Action` and its default keys to `ACTIONS` in `src/keymap.rs`, then handle it in `App::run_action`.

### Input boxes

Every input outside the document (find and replace, search, the palettes, the link editor, go to line) is the same text field: selecting with `Shift` / `Ctrl+Shift` and the arrows or the mouse, word deletion, clipboard, undo and a right-click menu. Find starts with its last query selected, so typing replaces it.

The status bar shows the file name and modified state on the left. On the right it shows line and column, word count (selected and total), line endings and mode.

## Building

Requires the Rust MSVC toolchain and the Windows SDK. The SDK comes with the Visual Studio C++ build tools and provides `rc.exe`, which embeds the icon and manifest.

```bash
cargo build --release
```

The executable is `target/release/quillnotes.exe`. To open a file or folder, pass it as an argument (`quillnotes.exe notes.md`, `quillnotes.exe C:\notes`), drop a file on the window, or use `Ctrl+O` / `Ctrl+R`.

## Code layout

| File | Responsibility |
| --- | --- |
| `src/markdown.rs` | Line classification (block roles) and inline parsing (styles plus the delimiter ranges to hide). Pure Rust, unit-tested. |
| `src/doc.rs` | Text model as a list of lines, grouped undo/redo, grapheme and word boundaries. Unit-tested. |
| `src/render.rs` | DirectWrite layout per line with a source↔display offset map, layout caching, painting, hit-testing. |
| `src/app.rs` | Editor state, key and mouse handling, Markdown-aware editing commands, find, files. |
| `src/app/input.rs` | Keys, mouse and clipboard for the text fields outside the document. |
| `src/app/folder.rs` | Open folder, quick open, explorer panel and its file operations, folder settings, autosave. |
| `src/workspace.rs` | Folder scanning, tree visibility, recent folders, folder settings model. Unit-tested. |
| `src/palette.rs` | Command palette: commands, term matching, filtering and selection. Unit-tested. |
| `src/textfield.rs` | The one-line text field: selection, editing, undo. Unit-tested. |
| `src/settings.rs` | Persisted `key=value` settings in `%APPDATA%\QuillNotes\settings.ini`. |
| `src/keymap.rs` | Keyboard shortcuts: commands, default keys, parsing and writing `keymap.ini`. Unit-tested. |
| `src/table.rs` | Tables: cell lookup, row/column/alignment changes, serialization. Unit-tested. |
| `src/slash.rs` | The `/` menu: items, filtering, and the edits they make. Unit-tested. |
| `src/attach.rs` | Dropped and pasted files: copying into `data`, relative links. Unit-tested. |
| `src/command.rs` | `run:` / `shell:` links: options, command lines, trust keys. Unit-tested. |
| `src/dragdrop.rs` | OLE drop target, for the drop caret while files are dragged. |
| `src/highlight.rs` | Syntax highlighting for fenced code: a table of languages and a tokenizer with per-line state. Unit-tested. |
| `src/spell.rs` | Spell check: which parts of a line are prose, mapping the Windows checker's results back to text. Unit-tested. |
| `src/theme.rs` | Light and dark color palettes, overridden by `theme.ini`. Unit-tested. |
| `src/options.rs` | Rendering options (bullets, heading lines, spacing) and general preferences: defaults, ranges, persistence. Unit-tested. |
| `src/platform.rs` | Clipboard (text, files, images), PNG encoding, file dialogs, message boxes, processes, shell, theme detection. |
| `src/main.rs` | Window class, message loop, message dispatch. |

Every line's layout is cached by its content and state. A keystroke re-lays out only the lines that changed, which costs about 0.5 ms of CPU on a 20,000-line document.

## Not yet supported

Math rendering, footnote rendering, setext headings, reference-style link resolution, remote images, and HTML/PDF export. Indented (four-space) code blocks are not treated as code, so indented lines stay part of lists and paragraphs; use fenced code instead.

## License

MIT. See [LICENSE](https://github.com/ryanwd123/quillnotes/blob/main/LICENSE).
