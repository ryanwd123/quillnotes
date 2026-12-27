//! Command palette state: the query, term filtering, and selection. Also hosts
//! "Search in Files", which matches the query against the lines of Markdown files.

use std::path::{Path, PathBuf};

use crate::doc;
use crate::keymap::{Action, Keymap};
use crate::options::{Opt, Pref, Prefs, RenderOptions};
use crate::render::PALETTE_ROWS;
use crate::table::TableCmd;
use crate::textfield::TextField;
use crate::workspace::{self, Entry, FolderOpt, FolderSettings};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    QuickOpen,
    GoToHeading,
    SearchFiles,
    OpenFolder,
    OpenRecent,
    CloseFolder,
    NewFile,
    NewFolder,
    DailyNote,
    PreviousDailyNote,
    NextDailyNote,
    CopyPath,
    ToggleExplorer,
    ToggleOutline,
    ToggleSpellCheck,
    CopyHtml,
    FoldHeading,
    UnfoldHeading,
    UnfoldAll,
    FolderSettings,
    Settings,
    ChangeFont,
    ChangeCodeFont,
    CodeFontSize,
    UiFontSize,
    RenderingOptions,
    ToggleSource,
    CycleViewMode,
    ToggleTheme,
    Help,
    OpenSettingsFolder,
    WriteKeymap,
    WriteTheme,
    Quit,
    Table(TableCmd),
}

/// Every command, in the order shown for an empty query: (label, the action whose
/// key is shown beside it, command).
const COMMANDS: &[(&str, Option<Action>, Command)] = &[
    (
        "Go to File\u{2026}",
        Some(Action::QuickOpen),
        Command::QuickOpen,
    ),
    (
        "Go to Heading\u{2026}",
        Some(Action::Run(Command::GoToHeading)),
        Command::GoToHeading,
    ),
    (
        "Search: Find in Files",
        Some(Action::SearchFiles),
        Command::SearchFiles,
    ),
    ("File: Open Folder\u{2026}", None, Command::OpenFolder),
    (
        "File: Open Recent Folder\u{2026}",
        Some(Action::RecentFolders),
        Command::OpenRecent,
    ),
    ("File: Close Folder", None, Command::CloseFolder),
    ("File: New File in Folder\u{2026}", None, Command::NewFile),
    ("File: New Folder\u{2026}", None, Command::NewFolder),
    (
        "File: Open Today's Daily Note",
        Some(Action::Run(Command::DailyNote)),
        Command::DailyNote,
    ),
    (
        "File: Previous Daily Note",
        Some(Action::Run(Command::PreviousDailyNote)),
        Command::PreviousDailyNote,
    ),
    (
        "File: Next Daily Note",
        Some(Action::Run(Command::NextDailyNote)),
        Command::NextDailyNote,
    ),
    (
        "File: Copy Path of Active File",
        Some(Action::CopyPath),
        Command::CopyPath,
    ),
    ("File: Quit (Close All Windows)", None, Command::Quit),
    (
        "Edit: Copy as HTML",
        Some(Action::Run(Command::CopyHtml)),
        Command::CopyHtml,
    ),
    (
        "View: Toggle Explorer",
        Some(Action::ToggleExplorer),
        Command::ToggleExplorer,
    ),
    (
        "View: Toggle Outline",
        Some(Action::ToggleOutline),
        Command::ToggleOutline,
    ),
    (
        "View: Fold Heading",
        Some(Action::Run(Command::FoldHeading)),
        Command::FoldHeading,
    ),
    (
        "View: Unfold Heading",
        Some(Action::Run(Command::UnfoldHeading)),
        Command::UnfoldHeading,
    ),
    ("View: Unfold All Headings", None, Command::UnfoldAll),
    (
        "View: Toggle Spell Check",
        Some(Action::Run(Command::ToggleSpellCheck)),
        Command::ToggleSpellCheck,
    ),
    ("Preferences: Open Settings", None, Command::Settings),
    (
        "Preferences: Folder Settings",
        None,
        Command::FolderSettings,
    ),
    ("Font: Change Editor Font", None, Command::ChangeFont),
    ("Font: Change Code Font", None, Command::ChangeCodeFont),
    ("Font: Code Font Size", None, Command::CodeFontSize),
    ("Preferences: UI Font Size", None, Command::UiFontSize),
    ("View: Rendering Options", None, Command::RenderingOptions),
    (
        "View: Toggle Source Mode",
        Some(Action::ToggleSource),
        Command::ToggleSource,
    ),
    (
        "View: Cycle View Mode (Live, Live 2, View, Source)",
        None,
        Command::CycleViewMode,
    ),
    (
        "Preferences: Toggle Light/Dark Theme",
        Some(Action::ToggleTheme),
        Command::ToggleTheme,
    ),
    (
        "Preferences: Open Settings Folder",
        None,
        Command::OpenSettingsFolder,
    ),
    (
        "Preferences: Write keymap.ini (Edit Keyboard Shortcuts)",
        None,
        Command::WriteKeymap,
    ),
    (
        "Preferences: Write theme.ini (Edit Colors)",
        None,
        Command::WriteTheme,
    ),
    ("Help: Keyboard Shortcuts", None, Command::Help),
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Target {
    Command(Command),
    Font(String),
    Option(Opt),
    ResetOptions,
    OpenFile(PathBuf),
    /// A search result: the file and the byte range of the match on `line`.
    OpenMatch {
        path: PathBuf,
        line: usize,
        col: usize,
        len: usize,
    },
    SwitchFolder(PathBuf),
    OpenFolderDialog,
    FolderOpt(FolderOpt),
    /// A heading in the open note, by line.
    Heading(usize),
    Pref(Pref),
    /// Save in Folder: save the note at this path.
    SaveAs(PathBuf),
    /// Save in Folder: a subfolder, as the query that completes to it.
    SaveFolder(String),
    /// Save in Folder: the typed path can't be used, and why.
    SaveInvalid(String),
    /// New File / New Folder from the explorer: create it at this path.
    NewFile(PathBuf),
    NewFolder(PathBuf),
    /// Rename (or move) the first path to the second.
    Rename(PathBuf, PathBuf),
}

pub struct Item {
    pub label: String,
    pub detail: String,
    /// Extra text matched by the search but not highlighted (e.g. a file's folder).
    pub keywords: String,
    pub target: Target,
    /// For fonts: whether to draw the label in the font itself.
    pub preview: bool,
}

impl Item {
    fn new(label: impl Into<String>, detail: impl Into<String>, target: Target) -> Self {
        Item {
            label: label.into(),
            detail: detail.into(),
            keywords: String::new(),
            target,
            preview: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Commands,
    Fonts,
    CodeFonts,
    Options,
    Files,
    Folders,
    FolderSettings,
    Search,
    Headings,
    Preferences,
    SaveAs,
    NewFile,
    NewFolder,
    Rename,
}

impl Mode {
    /// Picks a path in the open folder by typing it (Save in Folder and the
    /// explorer's new / rename dialogs).
    pub fn picks_path(self) -> bool {
        matches!(
            self,
            Mode::SaveAs | Mode::NewFile | Mode::NewFolder | Mode::Rename
        )
    }
}

/// A Markdown file searched by "Search in Files".
pub struct SearchFile {
    pub path: PathBuf,
    /// Path shown with each result, relative to the folder.
    pub shown: String,
    pub lines: Vec<String>,
}

/// A path palette: the open folder, its subfolders (relative, `\`-separated), the
/// file name used when none is typed (none when empty), and for Rename the entry
/// being renamed.
struct SaveState {
    root: PathBuf,
    dirs: Vec<String>,
    suggested: String,
    from: Option<PathBuf>,
}

/// Characters Windows does not allow in file names (besides separators).
const BAD_CHARS: &str = ":*?\"<>|";

/// Stop listing search results after this many matching lines.
pub const MAX_RESULTS: usize = 2000;
/// Characters of context kept before a match that is far into its line.
const CONTEXT: usize = 24;
/// Longest result label, in characters.
const LABEL_MAX: usize = 160;

pub struct Palette {
    pub mode: Mode,
    /// The query. After changing it, call [`Palette::edited`].
    pub input: TextField,
    items: Vec<Item>,
    /// Matching item indices with the matched byte offsets of each label.
    filtered: Vec<(usize, Vec<usize>)>,
    /// Index into `filtered`.
    selected: usize,
    /// First visible index into `filtered`.
    first: usize,
    /// Number of items visible at once.
    rows: usize,
    /// Font to restore when the font picker is cancelled.
    pub restore_font: Option<String>,
    /// Files searched in `Mode::Search`.
    search: Vec<SearchFile>,
    /// Search mode: matching lines and files, and whether results were cut off.
    pub found: (usize, usize, bool),
    save: Option<SaveState>,
}

/// The label for a line matching `q` first at byte `col`: trimmed, starting shortly
/// before the match when it is far in, with the bytes of every match in the label.
fn result_label(line: &str, q: &str, col: usize) -> (String, Vec<usize>) {
    let indent = line.len() - line.trim_start().len();
    let mut start = indent.min(col);
    if line[start..col].chars().count() > CONTEXT {
        start = line[..col]
            .char_indices()
            .rev()
            .nth(CONTEXT - 1)
            .map_or(start, |(i, _)| i);
    }
    let body: String = line[start..].trim_end().chars().take(LABEL_MAX).collect();
    let prefix = if start > indent { "\u{2026}" } else { "" };
    let label = format!("{prefix}{body}");
    let mut hits = Vec::new();
    let mut from = prefix.len();
    while let Some(i) = doc::find_ci(&label, q, from) {
        hits.extend(label[i..i + q.len()].char_indices().map(|(b, _)| i + b));
        from = i + q.len();
    }
    (label, hits)
}

/// `path` shortened from the left to about `max` characters, e.g. `…\work\notes`.
fn short_path(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        return path.to_string();
    }
    let tail: String = path.chars().skip(n - (max - 1)).collect();
    // Start at a separator when there is one, so no folder name is cut in half.
    let tail = tail.find('\\').map_or(tail.as_str(), |i| &tail[i..]);
    format!("\u{2026}{tail}")
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Splits `query` into whitespace-separated terms; `label` matches when it contains
/// every term (case-insensitive, in any order). Returns a score (higher is better)
/// and the byte offsets of the matched characters in `label`.
pub fn term_match(query: &str, label: &str) -> Option<(i32, Vec<usize>)> {
    let chars: Vec<(usize, char)> = label.char_indices().collect();
    let folded: Vec<char> = chars.iter().map(|&(_, c)| fold(c)).collect();
    let word_start = |k: usize| {
        k == 0 || {
            let (p, c) = (chars[k - 1].1, chars[k].1);
            !p.is_alphanumeric() || (p.is_lowercase() && c.is_uppercase())
        }
    };
    let mut score = 0i32;
    let mut hits = Vec::new();
    for term in query.split_whitespace() {
        let t: Vec<char> = term.chars().map(fold).collect();
        if t.len() > folded.len() {
            return None;
        }
        let found: Vec<usize> = (0..=folded.len() - t.len())
            .filter(|&k| folded[k..k + t.len()] == t[..])
            .collect();
        // Highlight and score the word-start occurrence when there is one.
        let &k = found.iter().find(|&&k| word_start(k)).or(found.first())?;
        score += if word_start(k) { 10 } else { 0 } + if k == 0 { 10 } else { 0 };
        score -= (k as i32).min(20) / 4;
        hits.extend(chars[k..k + t.len()].iter().map(|&(b, _)| b));
    }
    hits.sort_unstable();
    hits.dedup();
    Some((score, hits))
}

impl Palette {
    fn new(mode: Mode, items: Vec<Item>) -> Self {
        let mut p = Palette {
            mode,
            input: TextField::default(),
            items,
            filtered: Vec::new(),
            selected: 0,
            first: 0,
            rows: PALETTE_ROWS,
            restore_font: None,
            search: Vec::new(),
            found: (0, 0, false),
            save: None,
        };
        p.refilter();
        p
    }

    /// All commands, with their keys from `keys`.
    pub fn commands(keys: &Keymap) -> Self {
        let mut items: Vec<Item> = COMMANDS
            .iter()
            .map(|&(label, action, cmd)| {
                let hint = keys.hint(action.unwrap_or(Action::Run(cmd)));
                Item::new(label, hint, Target::Command(cmd))
            })
            .collect();
        items.extend(TableCmd::ALL.iter().map(|&(cmd, label)| {
            let mut hint = keys.hint(Action::Run(Command::Table(cmd)));
            if hint.is_empty() && cmd == TableCmd::RowBelow {
                // Fixed inside a table.
                hint = "Ctrl+Enter".to_string();
            }
            Item::new(
                format!("Table: {label}"),
                hint,
                Target::Command(Command::Table(cmd)),
            )
        }));
        Palette::new(Mode::Commands, items)
    }

    /// A picker over `families` (name, can draw its own name, monospaced), starting
    /// on `current`. The code font picker lists monospaced fonts first.
    pub fn fonts(mut families: Vec<(String, bool, bool)>, current: &str, code: bool) -> Self {
        if code {
            families.sort_by_key(|f| !f.2);
        }
        let items = families
            .into_iter()
            .map(|(name, preview, mono)| {
                let detail = match (name == current, preview) {
                    (true, _) => "Current",
                    (false, false) => "Symbols",
                    _ if code && mono => "Monospace",
                    _ => "",
                };
                Item {
                    preview,
                    ..Item::new(name.clone(), detail, Target::Font(name))
                }
            })
            .collect();
        let mode = if code { Mode::CodeFonts } else { Mode::Fonts };
        let mut p = Palette::new(mode, items);
        p.restore_font = Some(current.to_string());
        if let Some(i) = p
            .filtered
            .iter()
            .position(|(i, _)| p.items[*i].label == current)
        {
            p.select(i);
        }
        p
    }

    /// The rendering options list, with values from `o`, filtered by `query`.
    pub fn options(o: &RenderOptions, query: &str) -> Self {
        let mut items: Vec<Item> = Opt::all()
            .into_iter()
            .map(|opt| Item::new(opt.label(), opt.value_text(o), Target::Option(opt)))
            .collect();
        items.push(Item::new(
            "Reset rendering options to defaults",
            "",
            Target::ResetOptions,
        ));
        let mut p = Palette::new(Mode::Options, items);
        p.start_with(query);
        p
    }

    /// Quick open: the QuillNotes-readable files under `root`, by name, with their
    /// folder shown and searchable. Those in `recent` come first, in its order.
    pub fn files(root: &Path, entries: &[Entry], current: Option<&Path>, recent: &[&Path]) -> Self {
        let mut items: Vec<Item> = entries
            .iter()
            .filter(|e| !e.is_dir && workspace::is_text(&e.path))
            .map(|e| {
                let folder = e
                    .path
                    .parent()
                    .map(|p| workspace::relative(root, p))
                    .unwrap_or_default();
                let state = if current == Some(e.path.as_path()) {
                    "open"
                } else if recent.contains(&e.path.as_path()) {
                    "recent"
                } else {
                    ""
                };
                let dot = if folder.is_empty() || state.is_empty() {
                    ""
                } else {
                    "  \u{b7}  "
                };
                let detail = format!("{folder}{dot}{state}");
                Item {
                    keywords: folder,
                    ..Item::new(e.name.clone(), detail, Target::OpenFile(e.path.clone()))
                }
            })
            .collect();
        items.sort_by_cached_key(|i| {
            let at = match &i.target {
                Target::OpenFile(p) => recent.iter().position(|r| r == p),
                _ => None,
            };
            (
                at.unwrap_or(usize::MAX),
                i.label.to_lowercase(),
                i.keywords.clone(),
            )
        });
        Palette::new(Mode::Files, items)
    }

    /// Search in Files over `files`, starting with `query`.
    pub fn search(files: Vec<SearchFile>, query: &str) -> Self {
        let mut p = Palette::new(Mode::Search, Vec::new());
        p.search = files;
        p.start_with(query);
        p
    }

    /// The open note's headings, (line, level, text), indented by level; starting on
    /// `current` (an index into `headings`).
    pub fn headings(headings: &[(usize, u8, String)], current: Option<usize>) -> Self {
        let min = headings.iter().map(|h| h.1).min().unwrap_or(1);
        let items = headings
            .iter()
            .map(|(line, level, text)| {
                let indent = "    ".repeat((level - min) as usize);
                let text = if text.is_empty() { "(untitled)" } else { text };
                Item::new(
                    format!("{indent}{text}"),
                    format!("H{level}  \u{b7}  line {}", line + 1),
                    Target::Heading(*line),
                )
            })
            .collect();
        let mut p = Palette::new(Mode::Headings, items);
        if let Some(i) = current {
            p.select(i.min(p.filtered.len().saturating_sub(1)));
        }
        p
    }

    /// Recent folders, with "Open Folder..." first.
    pub fn folders(recent: &[PathBuf], current: Option<&Path>) -> Self {
        let same = |a: &Path, b: &Path| workspace::contains(a, b) && workspace::contains(b, a);
        let mut items = vec![Item::new(
            "Open Folder\u{2026}",
            "",
            Target::OpenFolderDialog,
        )];
        for path in recent {
            let name = path.file_name().map_or_else(
                || path.to_string_lossy().into_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            let parent = path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let shown = short_path(&parent, 40);
            let detail = if current.is_some_and(|c| same(c, path)) {
                format!("{shown}  \u{b7}  current")
            } else {
                shown
            };
            items.push(Item {
                keywords: parent,
                ..Item::new(name, detail, Target::SwitchFolder(path.clone()))
            });
        }
        let mut p = Palette::new(Mode::Folders, items);
        // Start on the most recent folder other than the current one.
        let first_is_current = recent
            .first()
            .is_some_and(|f| current.is_some_and(|c| same(c, f)));
        let start = if first_is_current { 2 } else { 1 };
        p.select(start.min(p.filtered.len().saturating_sub(1)));
        p
    }

    /// Recent folders: drops the highlighted folder from the list, keeping the
    /// query and the highlight's row, and returns it.
    pub fn remove_folder(&mut self) -> Option<PathBuf> {
        let &(i, _) = self.filtered.get(self.selected)?;
        let Target::SwitchFolder(path) = &self.items[i].target else {
            return None;
        };
        let path = path.clone();
        let (selected, first) = (self.selected, self.first);
        self.items.remove(i);
        self.refilter();
        self.first = first.min(self.filtered.len().saturating_sub(self.rows));
        self.select(selected);
        Some(path)
    }

    /// The open folder's settings.
    pub fn folder_settings(f: &FolderSettings) -> Self {
        let items = FolderOpt::ALL
            .iter()
            .map(|&opt| Item::new(opt.label(), opt.value_text(f), Target::FolderOpt(opt)))
            .collect();
        Palette::new(Mode::FolderSettings, items)
    }

    /// The general preferences.
    pub fn prefs(p: &Prefs) -> Self {
        let items = Pref::ALL
            .iter()
            .map(|&pref| Item::new(pref.label(), pref.value_text(p), Target::Pref(pref)))
            .collect();
        Palette::new(Mode::Preferences, items)
    }

    pub fn refresh_prefs(&mut self, p: &Prefs) {
        for item in &mut self.items {
            if let Target::Pref(pref) = item.target {
                item.detail = pref.value_text(p);
            }
        }
    }

    /// Save in Folder: picks where to save under `root` by typing a path, with `/`
    /// or `\` between folders (missing ones are created). `dirs` are the folder's
    /// subfolders, relative to it, offered as completions; `start` is the query to
    /// begin with and `suggested` the file name used when none is typed.
    pub fn save_as(root: &Path, dirs: Vec<String>, start: &str, suggested: &str) -> Self {
        Palette::path(Mode::SaveAs, root, dirs, start, suggested, None)
    }

    /// New File / New Folder in the explorer, typed as for Save in Folder.
    pub fn new_item(folder: bool, root: &Path, dirs: Vec<String>, start: &str) -> Self {
        let mode = if folder {
            Mode::NewFolder
        } else {
            Mode::NewFile
        };
        Palette::path(mode, root, dirs, start, "", None)
    }

    /// Rename `from` by editing its path in the folder (another folder moves it),
    /// with the name selected up to its extension, like Explorer.
    pub fn rename(root: &Path, dirs: Vec<String>, from: &Path) -> Self {
        let start = workspace::relative(root, from);
        let mut p = Palette::path(Mode::Rename, root, dirs, &start, "", Some(from));
        let name = start.rsplit('/').next().unwrap_or("");
        let stem = match name.rfind('.') {
            Some(dot) if dot > 0 && !from.is_dir() => dot,
            _ => name.len(),
        };
        let at = start.len() - name.len();
        p.input.select(at, at + stem);
        p
    }

    fn path(
        mode: Mode,
        root: &Path,
        dirs: Vec<String>,
        start: &str,
        suggested: &str,
        from: Option<&Path>,
    ) -> Self {
        let mut p = Palette::new(mode, Vec::new());
        p.save = Some(SaveState {
            root: root.to_path_buf(),
            dirs,
            suggested: suggested.to_string(),
            from: from.map(Path::to_path_buf),
        });
        p.insert(start);
        p
    }

    /// The separator to show and complete with: `/`, unless the query uses only `\`.
    fn sep(&self) -> &'static str {
        if self.query().contains('\\') && !self.query().contains('/') {
            "\\"
        } else {
            "/"
        }
    }

    /// Save in Folder: the first row saves at the typed path (`.md` added unless it
    /// has a text extension); the rest are subfolders completing its last part.
    fn save_items(&mut self) {
        self.items.clear();
        self.filtered.clear();
        self.selected = 0;
        self.first = 0;
        let sep = self.sep();
        // Taken while the rows are built from it.
        let Some(s) = self.save.take() else { return };
        let q = self.query().replace('/', "\\");
        let (parent, name) = q.rsplit_once('\\').unwrap_or(("", &q));
        // Doubled or leading separators are ignored.
        let segs: Vec<&str> = parent
            .split('\\')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        let parent = segs.join("\\");
        let name = name.trim();
        let file = if name.is_empty() { &s.suggested } else { name };
        let rel = if parent.is_empty() {
            file.to_string()
        } else {
            format!("{parent}\\{file}")
        };
        let mut path = s.root.join(&rel);
        let mut shown = rel.replace('\\', sep);
        let add_md = match self.mode {
            Mode::SaveAs => !workspace::is_text(&path),
            Mode::NewFile => path.extension().is_none(),
            _ => false,
        };
        if add_md && !file.is_empty() {
            path.as_mut_os_string().push(".md");
            shown.push_str(".md");
        }
        // Renaming to the same path, or changing only its case, is allowed.
        let unchanged = s
            .from
            .as_deref()
            .is_some_and(|f| workspace::same_path(f, &path));
        let problem = if file.is_empty() {
            Some("Type a name".to_string())
        } else if segs.iter().any(|p| *p == "." || *p == "..") {
            Some("Folders named . or .. are not allowed".to_string())
        } else if rel.contains(|c| BAD_CHARS.contains(c)) {
            Some("Names cannot contain : * ? \" < > |".to_string())
        } else if self.mode == Mode::SaveAs && path.is_dir() {
            Some(format!("{shown} is a folder"))
        } else if self.mode != Mode::SaveAs && !unchanged && path.exists() {
            Some(format!("{shown} already exists"))
        } else if let Some(f) = s.from.as_deref().filter(|f| f.is_dir())
            && !unchanged
            && workspace::contains(f, &path)
        {
            Some("A folder can't be moved into itself".to_string())
        } else {
            None
        };
        let label = match self.mode {
            Mode::NewFile => format!("Create {shown}"),
            Mode::NewFolder => format!("Create folder {shown}"),
            Mode::Rename => format!("Rename to {shown}"),
            _ => format!("Save as {shown}"),
        };
        self.items.push(match problem {
            Some(why) => Item::new(label, why.clone(), Target::SaveInvalid(why)),
            None => {
                let detail = if path.exists() && !unchanged {
                    "Replaces the existing file".to_string()
                } else if !parent.is_empty() && !s.root.join(&parent).is_dir() {
                    format!("Creates the folder {}", parent.replace('\\', sep))
                } else {
                    String::new()
                };
                let target = match (self.mode, &s.from) {
                    (Mode::NewFile, _) => Target::NewFile(path),
                    (Mode::NewFolder, _) => Target::NewFolder(path),
                    (Mode::Rename, Some(from)) => Target::Rename(from.clone(), path),
                    _ => Target::SaveAs(path),
                };
                Item::new(label, detail, target)
            }
        });
        self.filtered.push((0, Vec::new()));
        // Subfolders of the typed folder whose names contain the last part, those
        // starting with it first. `at` is the match's byte offset in the folder path.
        let mut dirs: Vec<(bool, &String, usize)> = s
            .dirs
            .iter()
            .filter_map(|d| {
                let (dp, dn) = d.rsplit_once('\\').unwrap_or(("", d));
                if dp.to_lowercase() != parent.to_lowercase() {
                    return None;
                }
                let at = if name.is_empty() {
                    0
                } else {
                    doc::find_ci(dn, name, 0)?
                };
                Some((at != 0, d, d.len() - dn.len() + at))
            })
            .collect();
        dirs.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
        });
        for (_, d, at) in dirs {
            let label = format!("{}{sep}", d.replace('\\', sep));
            let hits = label[at..at + name.len()]
                .char_indices()
                .map(|(b, _)| at + b)
                .collect();
            self.filtered.push((self.items.len(), hits));
            self.items.push(Item::new(
                label.clone(),
                "Folder",
                Target::SaveFolder(label),
            ));
        }
        self.save = Some(s);
    }

    /// Tab in Save in Folder: completes the highlighted subfolder, or the first one
    /// matching what was typed; with no name typed yet, fills in the suggested one.
    pub fn save_complete(&mut self) {
        let Some(s) = &self.save else { return };
        let typed = !self
            .query()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .trim()
            .is_empty();
        let folder = |i: &Item| match &i.target {
            Target::SaveFolder(q) => Some(q.clone()),
            _ => None,
        };
        let fill = match self.selected().and_then(folder) {
            Some(q) => q,
            None if !typed && !s.suggested.is_empty() => {
                let name = s.suggested.strip_suffix(".md").unwrap_or(&s.suggested);
                format!("{}{name}", self.query())
            }
            None => match self
                .filtered
                .get(1)
                .and_then(|(i, _)| folder(&self.items[*i]))
            {
                Some(q) => q,
                None => return,
            },
        };
        self.input.set(&fill);
        self.refilter();
    }

    pub fn refresh_folder_values(&mut self, f: &FolderSettings) {
        for item in &mut self.items {
            if let Target::FolderOpt(opt) = item.target {
                item.detail = opt.value_text(f);
            }
        }
    }

    /// Refreshes option values after a change, keeping the query and selection.
    pub fn refresh_values(&mut self, o: &RenderOptions) {
        for item in &mut self.items {
            if let Target::Option(opt) = item.target {
                item.detail = opt.value_text(o);
            }
        }
    }

    pub fn placeholder(&self) -> &'static str {
        match self.mode {
            Mode::Commands => "Type a command",
            Mode::Fonts => "Choose the editor font",
            Mode::CodeFonts => "Choose the font for code",
            Mode::Options => "Filter options  ·  ←/→ adjust (Shift for more)  ·  Enter toggles",
            Mode::Files => "Go to file by name (add a folder name to narrow it down)",
            Mode::Folders => "Open a recent folder  ·  Shift+Del removes it from the list",
            Mode::FolderSettings => "Folder settings  ·  ←/→ adjust  ·  Enter toggles or edits",
            Mode::Search => "Search in Markdown files",
            Mode::Headings => "Go to a heading in this note",
            Mode::Preferences => "Settings  ·  ←/→ or Enter toggles",
            Mode::SaveAs => "Save as: type a name, / or \\ for folders, Tab completes",
            Mode::NewFile => "New file: type a name, / or \\ for folders, Tab completes",
            Mode::NewFolder => "New folder: type a name, / or \\ for subfolders",
            Mode::Rename => "Rename: edit the name, or its folders to move it",
        }
    }

    pub fn empty_text(&self) -> &'static str {
        match self.mode {
            Mode::Commands => "No matching commands",
            Mode::Fonts | Mode::CodeFonts => "No matching fonts",
            Mode::Options => "No matching options",
            Mode::Files => "No matching files",
            Mode::Folders => "No matching folders",
            Mode::FolderSettings => "No matching settings",
            Mode::Search if self.query().trim().is_empty() => "Type to search the folder's notes",
            Mode::Search => "No results",
            Mode::Headings => "No matching headings",
            Mode::Preferences => "No matching settings",
            Mode::SaveAs | Mode::NewFile | Mode::NewFolder | Mode::Rename => "",
        }
    }

    fn refilter(&mut self) {
        if self.mode == Mode::Search {
            return self.find_in_files();
        }
        if self.mode.picks_path() {
            return self.save_items();
        }
        let mut scored: Vec<(i32, usize, Vec<usize>)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                // Keywords are searched too, but only label characters are highlighted.
                let (score, hits) = if it.keywords.is_empty() {
                    term_match(self.input.text(), &it.label)?
                } else {
                    term_match(self.input.text(), &format!("{} {}", it.label, it.keywords))?
                };
                Some((
                    score,
                    i,
                    hits.into_iter().filter(|&b| b < it.label.len()).collect(),
                ))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        self.filtered = scored.into_iter().map(|(_, i, m)| (i, m)).collect();
        self.selected = 0;
        self.first = 0;
    }

    /// Lists every line containing the query (case-insensitive), file by file.
    fn find_in_files(&mut self) {
        self.items.clear();
        self.filtered.clear();
        self.selected = 0;
        self.first = 0;
        self.found = (0, 0, false);
        let q = self.input.text().trim();
        if q.is_empty() {
            return;
        }
        for f in &self.search {
            let mut in_file = false;
            for (l, line) in f.lines.iter().enumerate() {
                let Some(col) = doc::find_ci(line, q, 0) else {
                    continue;
                };
                if self.items.len() == MAX_RESULTS {
                    self.found.2 = true;
                    return;
                }
                let (label, hits) = result_label(line, q, col);
                self.filtered.push((self.items.len(), hits));
                self.items.push(Item::new(
                    label,
                    format!("{}:{}", f.shown, l + 1),
                    Target::OpenMatch {
                        path: f.path.clone(),
                        line: l,
                        col,
                        len: q.len(),
                    },
                ));
                self.found.0 += 1;
                in_file = true;
            }
            self.found.1 += in_file as usize;
        }
    }

    fn select(&mut self, i: usize) {
        if self.filtered.is_empty() {
            return;
        }
        self.selected = i.min(self.filtered.len() - 1);
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + self.rows {
            self.first = self.selected + 1 - self.rows;
        }
    }

    /// Moves the selection by `delta`, wrapping only for single steps.
    pub fn move_by(&mut self, delta: isize) {
        let n = self.filtered.len() as isize;
        if n == 0 {
            return;
        }
        let i = self.selected as isize + delta;
        let i = if delta.abs() == 1 {
            i.rem_euclid(n)
        } else {
            i.clamp(0, n - 1)
        };
        self.select(i as usize);
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The first visible row and the number of rows, for the scrollbar.
    pub fn extent(&self) -> (usize, usize) {
        (self.first, self.filtered.len())
    }

    /// Shows `rows` items at once, keeping the selection in view.
    pub fn set_rows(&mut self, rows: usize) {
        self.rows = rows.max(1);
        self.first = self
            .first
            .min(self.filtered.len().saturating_sub(self.rows));
        self.select(self.selected);
    }

    pub fn select_visible(&mut self, row: usize) {
        self.select(self.first + row);
    }

    pub fn scroll(&mut self, rows: isize) {
        let max_first = self.filtered.len().saturating_sub(self.rows) as isize;
        self.first = (self.first as isize + rows).clamp(0, max_first) as usize;
        self.selected = self.selected.clamp(
            self.first,
            (self.first + self.rows).min(self.filtered.len()).max(1) - 1,
        );
    }

    pub fn selected(&self) -> Option<&Item> {
        self.filtered
            .get(self.selected)
            .map(|(i, _)| &self.items[*i])
    }

    /// Visible items with their matched offsets, plus the selected row within them.
    pub fn visible(&self) -> (Vec<(&Item, &[usize])>, Option<usize>) {
        let end = (self.first + self.rows).min(self.filtered.len());
        let rows = self.filtered[self.first..end]
            .iter()
            .map(|(i, m)| (&self.items[*i], m.as_slice()))
            .collect();
        let sel = (!self.filtered.is_empty()).then(|| self.selected - self.first);
        (rows, sel)
    }

    // Query editing.

    pub fn query(&self) -> &str {
        self.input.text()
    }

    /// Starts with `query` selected, so it can be kept or typed over.
    fn start_with(&mut self, query: &str) {
        self.input = TextField::selected(query);
        self.refilter();
    }

    /// Lists what matches after the query changed.
    pub fn edited(&mut self) {
        self.refilter();
    }

    pub fn insert(&mut self, s: &str) {
        self.input.insert(s);
        self.refilter();
    }

    pub fn clear(&mut self) {
        self.input.set("");
        self.refilter();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_filter_and_start_on_current() {
        let h = |l: usize, n: u8, t: &str| (l, n, t.to_string());
        let mut p = Palette::headings(
            &[h(0, 1, "Plan"), h(3, 2, "Goals"), h(9, 2, "Risks")],
            Some(1),
        );
        assert_eq!(p.selected().map(|i| &i.target), Some(&Target::Heading(3)));
        assert_eq!(p.selected().map(|i| i.label.as_str()), Some("    Goals"));
        p.insert("ri");
        assert_eq!(p.selected().map(|i| &i.target), Some(&Target::Heading(9)));
    }

    #[test]
    fn removes_recent_folders() {
        let recent: Vec<PathBuf> = [r"C:\a", r"C:\b", r"C:\c"].map(PathBuf::from).into();
        let mut p = Palette::folders(&recent, None);
        assert_eq!(p.remove_folder(), Some(PathBuf::from(r"C:\a")));
        // The highlight stays on the same row, now the next folder.
        assert_eq!(
            p.selected().map(|i| &i.target),
            Some(&Target::SwitchFolder(PathBuf::from(r"C:\b")))
        );
        // Removing the last row moves the highlight up.
        p.move_by(1);
        assert_eq!(p.remove_folder(), Some(PathBuf::from(r"C:\c")));
        assert_eq!(p.visible().0.len(), 2);
        assert_eq!(
            p.selected().map(|i| &i.target),
            Some(&Target::SwitchFolder(PathBuf::from(r"C:\b")))
        );
        // A filtered list keeps its query.
        p.insert("b");
        assert_eq!(p.remove_folder(), Some(PathBuf::from(r"C:\b")));
        assert_eq!(p.query(), "b");
        // "Open Folder..." can't be removed.
        p.clear();
        assert_eq!(
            p.selected().map(|i| &i.target),
            Some(&Target::OpenFolderDialog)
        );
        assert_eq!(p.remove_folder(), None);
        assert_eq!(p.visible().0.len(), 1);
    }

    #[test]
    fn shortens_paths() {
        assert_eq!(short_path(r"C:\notes", 40), r"C:\notes");
        assert_eq!(
            short_path(r"C:\Users\someone\AppData\Local\Temp\work\scratchpad", 20),
            "\u{2026}\\work\\scratchpad"
        );
    }

    #[test]
    fn term_matching() {
        let label = "Font: Change Editor Font";
        // Every term must appear, in any order.
        assert!(term_match("change font", label).is_some());
        assert!(term_match("FONT  change", label).is_some());
        assert!(term_match("ed ang", label).is_some());
        assert!(term_match("change xyz", label).is_none());
        // Letters scattered across words no longer match.
        assert!(term_match("cef", label).is_none());
        // Matched characters, preferring word-start occurrences.
        let (_, hits) = term_match("ditor ch", label).unwrap();
        assert_eq!(hits, vec![6, 7, 14, 15, 16, 17, 18]);
        // Terms at the start of the label or a word rank higher.
        assert!(
            term_match("con", "Consolas").unwrap().0
                > term_match("con", "Cambria Condensed").unwrap().0
        );
        assert!(
            term_match("con", "Cambria Condensed").unwrap().0
                > term_match("ond", "Cambria Condensed").unwrap().0
        );
        assert_eq!(term_match("", "anything"), Some((0, Vec::new())));
        assert!(term_match("toolongterm", "short").is_none());
    }

    #[test]
    fn font_picker_filters_and_selects() {
        let names = ["Arial", "Cascadia Mono", "Consolas", "Georgia", "Segoe UI"]
            .iter()
            .map(|s| (s.to_string(), true, s.ends_with("Mono") || *s == "Consolas"))
            .collect();
        let mut p = Palette::fonts(names, "Georgia", false);
        assert_eq!(p.selected().unwrap().label, "Georgia");
        assert_eq!(p.selected().unwrap().detail, "Current");
        p.insert("on"); // in "Consolas" and "Cascadia Mono"
        assert_eq!(p.selected().unwrap().label, "Consolas");
        p.move_by(1);
        assert_eq!(
            p.selected().unwrap().target,
            Target::Font("Cascadia Mono".into())
        );
        p.clear();
        assert_eq!(p.visible().0.len(), 5);
        p.insert("zzz");
        assert!(p.selected().is_none());
        assert_eq!(p.restore_font.as_deref(), Some("Georgia"));
    }

    #[test]
    fn code_font_picker() {
        let names = [("Arial", false), ("Consolas", true), ("Georgia", false)]
            .iter()
            .map(|&(n, mono)| (n.to_string(), true, mono))
            .collect();
        let p = Palette::fonts(names, "Consolas", true);
        assert_eq!(p.mode, Mode::CodeFonts);
        let (rows, sel) = p.visible();
        assert_eq!(rows[0].0.label, "Consolas");
        assert_eq!(sel, Some(0));
        let o = RenderOptions::default();
        let p = Palette::options(&o, "UI: Font size");
        assert_eq!(p.visible().0.len(), 1);
    }

    #[test]
    fn search_in_files() {
        let file = |name: &str, text: &str| SearchFile {
            path: PathBuf::from(name),
            shown: name.to_string(),
            lines: text.split('\n').map(String::from).collect(),
        };
        let files = vec![
            file("a.md", "# Notes\n  - buy Milk and milk\nnothing"),
            file("b.md", "no match"),
            file("c.md", "MILK"),
        ];
        let mut p = Palette::search(files, "");
        assert!(p.selected().is_none());
        assert_eq!(p.empty_text(), "Type to search the folder's notes");
        p.insert("milk");
        assert_eq!(p.found, (2, 2, false));
        let (rows, _) = p.visible();
        // Indentation is trimmed and every match on the line is highlighted.
        assert_eq!(rows[0].0.label, "- buy Milk and milk");
        assert_eq!(rows[0].1, &[6, 7, 8, 9, 15, 16, 17, 18]);
        assert_eq!(rows[0].0.detail, "a.md:2");
        assert_eq!(
            rows[0].0.target,
            Target::OpenMatch {
                path: PathBuf::from("a.md"),
                line: 1,
                col: 8,
                len: 4
            }
        );
        assert_eq!(rows[1].0.detail, "c.md:1");
        p.insert("x");
        assert!(p.selected().is_none());
        assert_eq!(p.empty_text(), "No results");
    }

    #[test]
    fn result_labels_show_the_match() {
        let line = format!("{}needle end", "word ".repeat(20));
        let col = line.find("needle").unwrap();
        let (label, hits) = result_label(&line, "needle", col);
        assert!(label.starts_with('\u{2026}'));
        assert!(label.ends_with("needle end"));
        assert_eq!(label.chars().count(), 1 + CONTEXT + "needle end".len());
        let at = label.find("needle").unwrap();
        assert_eq!(hits, (at..at + 6).collect::<Vec<_>>());
        // Non-ASCII text before the match is cut on a character boundary.
        let line = format!("{}\u{e9}", "\u{e9}".repeat(40));
        let (label, _) = result_label(&line, "\u{e9}", line.len() - 2);
        assert!(label.starts_with('\u{2026}'));
    }

    #[test]
    fn every_command_is_in_the_keymap() {
        for item in Palette::commands(&Keymap::defaults()).items {
            let Target::Command(cmd) = item.target else {
                unreachable!()
            };
            let action = COMMANDS
                .iter()
                .find(|c| c.2 == cmd)
                .and_then(|c| c.1)
                .unwrap_or(Action::Run(cmd));
            assert!(
                Keymap::name(action).is_some(),
                "{cmd:?} is not in the keymap"
            );
        }
        let (keys, errors) = Keymap::parse("change_font = F2");
        assert!(errors.is_empty());
        let p = Palette::commands(&keys);
        let font = p
            .items
            .iter()
            .find(|i| i.label == "Font: Change Editor Font");
        assert_eq!(font.unwrap().detail, "F2");
    }

    #[test]
    fn save_as_completes_folders_and_builds_paths() {
        let root = std::env::temp_dir().join(format!("quillnotes-saveas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("projects").join("work")).unwrap();
        std::fs::create_dir_all(root.join("daily")).unwrap();
        std::fs::write(root.join("daily").join("today.md"), "").unwrap();
        let dirs = vec!["daily".into(), "projects".into(), r"projects\work".into()];
        let labels = |p: &Palette| -> Vec<String> {
            p.visible().0.iter().map(|r| r.0.label.clone()).collect()
        };
        let target = |p: &Palette| p.selected().unwrap().target.clone();

        // Nothing typed: the suggested name, and the top-level folders.
        let mut p = Palette::save_as(&root, dirs, "", "Meeting notes.md");
        assert_eq!(
            labels(&p),
            ["Save as Meeting notes.md", "daily/", "projects/"]
        );
        assert_eq!(target(&p), Target::SaveAs(root.join("Meeting notes.md")));

        // A partial name lists the folders containing it; Tab completes the first.
        p.insert("pro");
        assert_eq!(labels(&p), ["Save as pro.md", "projects/"]);
        assert_eq!(p.visible().0[1].1, &[0, 1, 2]);
        p.save_complete();
        assert_eq!(p.query(), "projects/");
        assert_eq!(labels(&p)[1], "projects/work/");
        // With no name typed, Tab fills in the suggestion.
        p.save_complete();
        assert_eq!(p.query(), "projects/Meeting notes");

        // Either slash works; missing folders are created; .md is added.
        p.clear();
        p.insert(r"projects\new/sub\idea");
        assert_eq!(
            target(&p),
            Target::SaveAs(root.join(r"projects\new\sub\idea.md"))
        );
        assert_eq!(
            p.selected().unwrap().detail,
            "Creates the folder projects/new/sub"
        );
        // Backslashes only: shown with backslashes.
        p.clear();
        p.insert(r"daily\today");
        assert_eq!(labels(&p)[0], r"Save as daily\today.md");
        assert_eq!(p.selected().unwrap().detail, "Replaces the existing file");
        // A text extension is kept.
        p.clear();
        p.insert("list.txt");
        assert_eq!(target(&p), Target::SaveAs(root.join("list.txt")));
        // Picking a folder row completes into it.
        p.clear();
        p.insert("projects/w");
        p.move_by(1);
        assert_eq!(target(&p), Target::SaveFolder("projects/work/".into()));
        p.save_complete();
        assert_eq!(p.query(), "projects/work/");

        for bad in ["../up", "a:b"] {
            p.clear();
            p.insert(bad);
            assert!(matches!(target(&p), Target::SaveInvalid(_)), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn selection_scrolls() {
        let names = (0..30)
            .map(|i| (format!("Font {i:02}"), true, false))
            .collect();
        let mut p = Palette::fonts(names, "Font 00", false);
        p.move_by(15);
        let (rows, sel) = p.visible();
        assert_eq!(rows[sel.unwrap()].0.label, "Font 15");
        p.move_by(-1);
        p.move_by(100);
        assert_eq!(p.selected().unwrap().label, "Font 29");
        p.move_by(1);
        assert_eq!(p.selected().unwrap().label, "Font 00");
    }
}
