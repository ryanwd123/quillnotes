//! Live-preview layout and painting with Direct2D and DirectWrite.
//!
//! Every source line becomes one [`Row`]. Lines being edited ("active") show
//! their Markdown source with delimiters dimmed; all other lines are rendered
//! with delimiters hidden and block syntax drawn as decorations.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

use crate::doc::Pos;
use crate::highlight::{self, Tok};
use crate::markdown::{self, Align, Kind, LineInfo, Style};
use crate::options::{PopupStyle, RenderOptions, num};
use crate::platform;
use crate::table;
use crate::textfield::TextField;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ink {
    Bg,
    Text,
    Heading,
    Dim,
    Link,
    CodeBg,
    InlineCodeBg,
    Quote,
    Selection,
    Caret,
    StatusBg,
    StatusText,
    Rule,
    TableHeader,
    Mark,
    Accent,
    Scrollbar,
    Note,
    Tip,
    Warning,
    Danger,
    Important,
    PaletteBg,
    PaletteSel,
    Shadow,
    LinkBg,
    CommandText,
    CommandBg,
    CommandHover,
    CodeKeyword,
    CodeString,
    CodeComment,
    CodeNumber,
    CodeType,
    FindMatch,
    FindCurrent,
}
pub const INK_COUNT: usize = 36;

/// Each `Ink`'s name in theme.ini.
pub const INK_NAMES: [&str; INK_COUNT] = [
    "bg",
    "text",
    "heading",
    "dim",
    "link",
    "code_bg",
    "inline_code_bg",
    "quote",
    "selection",
    "caret",
    "status_bg",
    "status_text",
    "rule",
    "table_header",
    "mark",
    "accent",
    "scrollbar",
    "note",
    "tip",
    "warning",
    "danger",
    "important",
    "palette_bg",
    "palette_sel",
    "shadow",
    "link_bg",
    "command_text",
    "command_bg",
    "command_hover",
    "code_keyword",
    "code_string",
    "code_comment",
    "code_number",
    "code_type",
    "find_match",
    "find_current",
];

pub const DARK: [u32; INK_COUNT] = [
    0xFF1B1B1B, 0xFFD4D4D4, 0xFFEDEDED, 0xFF6E6E6E, 0xFF5AA9FF, 0xFF24272D, 0xFF2D3036, 0xFF4E5664,
    0x80264F78, 0xFFE6E6E6, 0xFF161616, 0xFF8E8E8E, 0xFF3C3C3C, 0xFF232528, 0x70857000, 0xFF5AA9FF,
    0x40FFFFFF, 0xFF4F8EF7, 0xFF3FB950, 0xFFD29922, 0xFFF85149, 0xFFA371F7, 0xFF252629, 0xFF2F4058,
    0x24000000, 0xFF1E3550, 0xFF000000, 0xFFC6F6C6, 0xFFA8EEA8, 0xFF569CD6, 0xFFCE9178, 0xFF6A9955,
    0xFFB5CEA8, 0xFF4EC9B0, 0x70E2C12E, 0xB0C8702A,
];
pub const LIGHT: [u32; INK_COUNT] = [
    0xFFFFFFFF, 0xFF24292F, 0xFF101418, 0xFF9AA0A6, 0xFF0969DA, 0xFFF4F5F7, 0xFFEEF0F2, 0xFFD0D7DE,
    0x6699C8FF, 0xFF111111, 0xFFF3F3F3, 0xFF6A6A6A, 0xFFE1E4E8, 0xFFF6F8FA, 0x80FFE066, 0xFF0969DA,
    0x40000000, 0xFF0969DA, 0xFF1A7F37, 0xFF9A6700, 0xFFCF222E, 0xFF8250DF, 0xFFFFFFFF, 0xFFE3ECF8,
    0x0C000000, 0xFFDDEEFF, 0xFF000000, 0xFFC6F6C6, 0xFFA8EEA8, 0xFF0000FF, 0xFFA31515, 0xFF008000,
    0xFF098658, 0xFF267F99, 0x99FFD000, 0xC0FF9632,
];

fn color(argb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((argb >> 16) & 0xFF) as f32 / 255.0,
        g: ((argb >> 8) & 0xFF) as f32 / 255.0,
        b: (argb & 0xFF) as f32 / 255.0,
        a: (argb >> 24) as f32 / 255.0,
    }
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn range(a: u32, b: u32) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE {
        startPosition: a,
        length: b.saturating_sub(a),
    }
}

// Window chrome sizes in DIPs at 100% UI font size (see `View::ui`); the document
// zoom does not apply to them.
const STATUS_H: f32 = 26.0;
pub const SIDEBAR_W: f32 = 250.0;
const SIDEBAR_HEADER_H: f32 = 34.0;
const SIDEBAR_ROW_H: f32 = 24.0;
const SIDEBAR_INDENT: f32 = 14.0;
const HEADER_H: f32 = 30.0;
pub const OUTLINE_W: f32 = 240.0;
/// How narrow and wide the side panels can be dragged.
const PANEL_MIN: f32 = 140.0;
const PANEL_MAX: f32 = 600.0;
/// The panels give way to keep the document at least this wide.
const DOC_MIN: f32 = 200.0;
const FIND_W: f32 = 440.0;
const FIND_ROW_H: f32 = 30.0;

/// Size of a code fence's text in Live 2, relative to body text.
const FENCE_SCALE: f32 = 0.5;

/// The file name bar above the document.
pub struct HeaderView<'a> {
    pub name: &'a str,
    /// The file's folder, shown dimmed after the name.
    pub folder: &'a str,
    pub dirty: bool,
}

/// The outline panel: the document's headings.
/// The note name in a `[[name#heading]]` link target.
pub fn wiki_name(target: &str) -> Option<&str> {
    let inner = target.strip_prefix("[[")?.strip_suffix("]]")?;
    Some(inner.split('#').next().unwrap_or(inner).trim())
}

pub struct OutlineView<'a> {
    /// (level, text) of each heading.
    pub items: Vec<(u8, &'a str)>,
    /// (note name, linking line) of each note linking here, listed below the headings.
    pub backlinks: Vec<(&'a str, &'a str)>,
    /// The heading the caret is under.
    pub current: Option<usize>,
    /// Row under the mouse: headings (or "No headings"), the backlinks title, backlinks.
    pub hover: Option<usize>,
    pub scroll: f32,
}

pub struct SidebarRow {
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
    /// The file open in the editor.
    pub current: bool,
    /// Cut (Ctrl+X) and waiting to be pasted.
    pub cut: bool,
}

/// Buttons in the explorer header, right to left.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SidebarButton {
    NotesOnly,
    NewFolder,
    NewFile,
}

impl SidebarButton {
    const ALL: [SidebarButton; 3] = [
        SidebarButton::NotesOnly,
        SidebarButton::NewFolder,
        SidebarButton::NewFile,
    ];

    /// Left edge of the button in a panel `w` wide, at UI scale `k`.
    fn x(self, w: f32, k: f32) -> f32 {
        w - (8.0 + (self as usize + 1) as f32 * SIDEBAR_BUTTON) * k
    }

    /// The header button at (x, y), panel coordinates, in a panel `w`
    /// wide at UI scale `k`.
    pub fn at(x: f32, y: f32, w: f32, k: f32) -> Option<SidebarButton> {
        let top = (SIDEBAR_HEADER_H - SIDEBAR_BUTTON) / 2.0 * k;
        if y < top || y > top + SIDEBAR_BUTTON * k {
            return None;
        }
        Self::ALL
            .into_iter()
            .find(|b| x >= b.x(w, k) && x < b.x(w, k) + SIDEBAR_BUTTON * k)
    }
}

const SIDEBAR_BUTTON: f32 = 24.0;

pub struct SidebarView {
    pub title: String,
    /// Hiding `data` folders and files other than Markdown.
    pub notes_only: bool,
    pub hover_button: Option<SidebarButton>,
    pub rows: Vec<SidebarRow>,
    pub selected: Option<usize>,
    pub hover: Option<usize>,
    /// Folder row highlighted as a drop target while dragging (or the root).
    pub drop: Option<usize>,
    pub drop_root: bool,
    pub scroll: f32,
    pub focused: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct BoxStyle {
    mono: bool,
    size: f32,
    weight: i32,
    ink: Ink,
    /// Render a leading `[!TYPE]` as a callout title.
    callout: bool,
    /// Highlight as code in this language, starting in this state.
    code: Option<(&'static highlight::Lang, highlight::State)>,
}

/// How much of a text box's inline syntax is shown.
#[derive(Clone, Copy, PartialEq)]
enum Syntax {
    /// Rendered: delimiters hidden and entities decoded.
    Hidden,
    /// Being edited: every delimiter shown, dimmed.
    Shown,
}

/// A laid-out run of text (one line, or one table cell) with its mapping back to source.
pub struct TextBox {
    layout: IDWriteTextLayout,
    /// UTF-16 index in the layout -> byte offset in the source line (len = n + 1).
    d2s: Vec<u32>,
    width: Cell<f32>,
    height: Cell<f32>,
    bgs: Vec<(u32, u32, Ink)>,
    /// (start, end, target, title) of each link, in layout positions.
    links: Vec<(u32, u32, String, String)>,
    /// A shown syntax prefix, hanging left of the content.
    pre: Option<Prefix>,
    /// Layout index of a list marker drawn as a bullet shape (in the prefix).
    bullet: Option<u32>,
    /// Ordered-list number, drawn left of the content when inactive.
    marker: Option<(IDWriteTextLayout, f32)>,
    baseline: f32,
    ink: Ink,
}

/// A line's syntax prefix (`- `, `## `, `> `) laid out on its own and drawn at
/// x = -width, so the content starts at x = 0 and wrapped lines line up with it.
/// Its layout indices come before the content's: `[0, len)`.
struct Prefix {
    layout: IDWriteTextLayout,
    len: u32,
    width: f32,
    /// y offset that puts its baseline on the content's first baseline.
    dy: f32,
}

impl TextBox {
    fn s2d(&self, col: usize) -> u32 {
        let i = self.d2s.partition_point(|&s| (s as usize) < col);
        i.min(self.d2s.len() - 1) as u32
    }

    /// Number of layout indices in the prefix; content index `i` is `i - pre_len`
    /// in `layout`.
    fn pre_len(&self) -> u32 {
        self.pre.as_ref().map_or(0, |p| p.len)
    }

    fn set_width(&self, w: f32) {
        if (self.width.get() - w).abs() > 0.01 {
            unsafe {
                let _ = self.layout.SetMaxWidth(w.max(1.0));
            }
            self.width.set(w);
            self.height.set(layout_height(&self.layout));
        }
    }

    fn rects(&self, a: u32, b: u32) -> Vec<DWRITE_HIT_TEST_METRICS> {
        let n = self.pre_len();
        let mut out = Vec::new();
        if let Some(p) = &self.pre
            && a < n
        {
            out = range_rects(&p.layout, a, b.min(n));
            for m in &mut out {
                m.left -= p.width;
                m.top += p.dy;
            }
        }
        if b > n {
            out.extend(range_rects(&self.layout, a.max(n) - n, b - n));
        }
        out
    }

    /// (x, y, height) of the caret before UTF-16 index `i`.
    fn caret(&self, i: u32) -> (f32, f32, f32) {
        if let Some(p) = &self.pre
            && i < p.len
        {
            let (x, y, h) = layout_caret(&p.layout, i);
            return (x - p.width, y + p.dy, h);
        }
        layout_caret(&self.layout, i - self.pre_len())
    }

    /// Visual line containing UTF-16 index `i`, plus (top, height) of every visual line.
    fn visual_lines(&self, i: u32) -> (usize, Vec<(f32, f32)>) {
        let i = i.saturating_sub(self.pre_len());
        let buf = line_metrics(&self.layout);
        let (mut top, mut start, mut idx) = (0.0, 0u32, None);
        let mut out = Vec::with_capacity(buf.len());
        for (k, m) in buf.iter().enumerate() {
            if idx.is_none() && (i < start + m.length || k + 1 == buf.len()) {
                idx = Some(k);
            }
            out.push((top, m.height));
            top += m.height;
            start += m.length;
        }
        let idx = idx.unwrap_or(0);
        (idx, out)
    }

    /// Layout index at the end of the wrapped visual line containing index `i`,
    /// before the whitespace it wrapped at, or None on the last visual line.
    fn wrap_end(&self, i: u32) -> Option<u32> {
        let n = self.pre_len();
        let i = i.saturating_sub(n);
        let buf = line_metrics(&self.layout);
        let mut start = 0u32;
        for m in &buf[..buf.len().saturating_sub(1)] {
            if i < start + m.length {
                // An index right after the trailing whitespace would draw at the
                // start of the next visual line, so stop before it.
                return Some(n + start + m.length - m.trailingWhitespaceLength);
            }
            start += m.length;
        }
        None
    }

    /// Layout index at the start of the wrapped visual line containing index `i`,
    /// or None on the first visual line.
    fn wrap_start(&self, i: u32) -> Option<u32> {
        let n = self.pre_len();
        let i = i.saturating_sub(n);
        let buf = line_metrics(&self.layout);
        let mut start = 0u32;
        for (k, m) in buf.iter().enumerate() {
            if i < start + m.length || k + 1 == buf.len() {
                return (k > 0).then_some(n + start);
            }
            start += m.length;
        }
        None
    }

    fn hit(&self, x: f32, y: f32) -> (usize, Option<&(u32, u32, String, String)>) {
        // Left of the content on its first visual line: in the prefix.
        if let Some(p) = &self.pre
            && x < 0.0
            && line_metrics(&self.layout)
                .first()
                .is_none_or(|l| y < l.height)
        {
            let (pos, _) = layout_hit(&p.layout, x + p.width, y - p.dy);
            return (self.d2s[pos as usize] as usize, None);
        }
        let n = self.pre_len();
        let (pos, inside) = layout_hit(&self.layout, x, y);
        let idx = (n + pos) as usize;
        let col = self.d2s[idx.min(self.d2s.len() - 1)] as usize;
        let link = inside.and_then(|t| self.links.iter().find(|l| n + t >= l.0 && n + t < l.1));
        (col, link)
    }
}

/// Layout index nearest to (x, y), and the index of the character under it.
fn layout_hit(l: &IDWriteTextLayout, x: f32, y: f32) -> (u32, Option<u32>) {
    let mut trailing = BOOL(0);
    let mut inside = BOOL(0);
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        let _ = l.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m);
    }
    let pos = m.textPosition + if trailing.as_bool() { m.length } else { 0 };
    (pos, inside.as_bool().then_some(m.textPosition))
}

/// (x, y, height) of the caret before layout index `i`.
fn layout_caret(l: &IDWriteTextLayout, i: u32) -> (f32, f32, f32) {
    let (mut x, mut y) = (0.0, 0.0);
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        let _ = l.HitTestTextPosition(i, false, &mut x, &mut y, &mut m);
    }
    (x, m.top, m.height)
}

/// Rectangles covering layout indices `[a, b)`.
fn range_rects(l: &IDWriteTextLayout, a: u32, b: u32) -> Vec<DWRITE_HIT_TEST_METRICS> {
    let mut buf = vec![DWRITE_HIT_TEST_METRICS::default(); 8];
    let mut n = 0u32;
    unsafe {
        if l.HitTestTextRange(a, b - a, 0.0, 0.0, Some(&mut buf), &mut n)
            .is_err()
        {
            buf.resize(n as usize, Default::default());
            if l.HitTestTextRange(a, b - a, 0.0, 0.0, Some(&mut buf), &mut n)
                .is_err()
            {
                return Vec::new();
            }
        }
    }
    buf.truncate(n as usize);
    buf
}

/// Metrics of every visual line (GetLineMetrics fails if the buffer is too small).
fn line_metrics(l: &IDWriteTextLayout) -> Vec<DWRITE_LINE_METRICS> {
    let mut buf = vec![DWRITE_LINE_METRICS::default(); 8];
    let mut n = 0u32;
    unsafe {
        if l.GetLineMetrics(Some(&mut buf), &mut n).is_err() {
            buf.resize(n as usize, Default::default());
            let _ = l.GetLineMetrics(Some(&mut buf), &mut n);
        }
    }
    buf.truncate(n as usize);
    buf
}

fn layout_height(l: &IDWriteTextLayout) -> f32 {
    let mut m = DWRITE_TEXT_METRICS::default();
    unsafe {
        let _ = l.GetMetrics(&mut m);
    }
    m.height
}

struct Cellbox {
    tb: TextBox,
    align: Align,
}

pub struct TableBox {
    col_x: Vec<f32>,
    col_w: Vec<f32>,
    rows: Vec<(Vec<Cellbox>, f32)>,
    /// Width of a space, for a caret after a cell's trailing spaces (which the
    /// trimmed cell text does not include).
    space_w: f32,
}

impl TableBox {
    /// The cell of table row `r` that holds source byte `col`.
    fn cell_at_col(&self, r: usize, col: usize) -> usize {
        let ranges: Vec<std::ops::Range<usize>> = self.rows[r]
            .0
            .iter()
            .map(|c| c.tb.d2s[0] as usize..*c.tb.d2s.last().unwrap() as usize)
            .collect();
        table::cell_index(&ranges, col)
    }
}

pub struct Img {
    bmp: ID2D1Bitmap,
    w: f32,
    h: f32,
}

pub enum Vis {
    None,
    Text(Rc<TextBox>),
    Rule,
    Table(Rc<TableBox>, usize),
    Image(Rc<Img>, f32, f32),
}

pub struct Row {
    pub y: f32,
    pub h: f32,
    /// Text top relative to `y`.
    top: f32,
    /// Text origin x.
    x: f32,
    vis: Vis,
    active: bool,
    /// List markers are drawn as bullets, numbers and checkboxes: when rendered,
    /// and in Live 2 while edited too.
    marks: bool,
    /// Row of the table whose cells are being edited.
    grid: bool,
    /// Inside a folded heading's section: not shown.
    hidden: bool,
}

impl Row {
    /// Keeps the row `h` tall with its text centered, overflowing when it is taller.
    fn fit(&mut self, h: f32) {
        self.top += (h - self.h) / 2.0;
        self.h = h;
    }
}

/// How the document is shown.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum ViewMode {
    /// Lines being edited show their Markdown source.
    Live,
    /// Like Live, but rows keep their rendered height while edited, so the
    /// document shifts less as the caret moves.
    #[default]
    Live2,
    /// Everything rendered and read-only.
    View,
    /// Plain Markdown source.
    Source,
}

impl ViewMode {
    pub const ALL: [ViewMode; 4] = [
        ViewMode::Live,
        ViewMode::Live2,
        ViewMode::View,
        ViewMode::Source,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Live => "Live",
            ViewMode::Live2 => "Live 2",
            ViewMode::View => "View",
            ViewMode::Source => "Source",
        }
    }

    /// Name in settings.ini.
    pub fn key(self) -> &'static str {
        match self {
            ViewMode::Live => "live",
            ViewMode::Live2 => "live2",
            ViewMode::View => "view",
            ViewMode::Source => "source",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == k)
    }

    /// The mode after this one in the status bar's cycle.
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&m| m == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// Table editing controls shown while the mouse is near the table being edited.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TableUi {
    AddColumn,
    AddRow,
    /// Handle above a column that opens the column menu.
    ColumnHandle(usize),
}

/// Bounds (document coordinates) of the table being edited.
pub struct TableGeom {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub col_x: Vec<f32>,
    pub col_w: Vec<f32>,
}

enum Decor {
    Block { x0: f32, x1: f32, y0: f32, y1: f32 },
    Bar { x: f32, y0: f32, y1: f32, ink: Ink },
    HLine { x0: f32, x1: f32, y: f32 },
}

pub struct HitResult {
    pub pos: Pos,
    pub link: Option<String>,
    pub link_title: String,
    /// Where the link starts in its row's layout, to tell links apart.
    pub link_start: u32,
    pub checkbox: bool,
    /// The row shows its Markdown source (links there are edited, not followed).
    pub active: bool,
}

/// Which font a text format uses.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Family {
    /// The user-selectable document font.
    Body,
    Mono,
    /// Status bar and palette.
    Ui,
}

/// One row of the command palette.
pub struct PaletteItem<'a> {
    pub label: &'a str,
    /// Byte offsets of label characters matched by the query (drawn bold).
    pub matches: &'a [usize],
    pub detail: &'a str,
    /// Draw the label in this font family (font picker previews).
    pub font: Option<&'a str>,
}

/// A text field outside the document.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldId {
    Find,
    Replace,
    Palette,
    LinkText,
    LinkUrl,
    /// The status bar's prompt.
    Status,
}

/// A text field to draw.
#[derive(Clone, Copy)]
pub struct FieldView<'a> {
    field: &'a TextField,
    /// It has the keyboard, so its selection shows.
    focused: bool,
    /// The caret shows (it blinks).
    caret: bool,
}

impl<'a> FieldView<'a> {
    pub fn new(field: &'a TextField, focused: bool, blink: bool) -> Self {
        FieldView {
            field,
            focused,
            caret: focused && blink,
        }
    }
}

/// A text field as last painted, for mouse hit-testing.
struct PaintedField {
    id: FieldId,
    rect: D2D_RECT_F,
    /// Where its text starts, scrolled.
    x: f32,
    layout: IDWriteTextLayout,
}

pub struct PaletteView<'a> {
    pub query: FieldView<'a>,
    /// The first visible item and the number of items, for the scrollbar.
    pub scrolled: (usize, usize),
    /// The visible row under the mouse.
    pub hover: Option<usize>,
    pub placeholder: &'a str,
    /// The visible slice of items.
    pub items: Vec<PaletteItem<'a>>,
    /// Index of the selected item within `items`.
    pub selected: Option<usize>,
    /// Text shown when nothing matches.
    pub empty: &'a str,
    /// Drawn as a panel across the top of the editor area (Search in Files)
    /// instead of floating over it.
    pub docked: bool,
}

/// Where the palette was last drawn, for mouse hit-testing.
#[derive(Clone, Copy)]
pub struct PaletteGeom {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub items_top: f32,
    pub item_h: f32,
}

/// A small menu anchored at a document position (the `/` command menu).
pub struct PopupView<'a> {
    pub at: Pos,
    /// Wider, with room for a folder as the detail (the `[[` note menu).
    pub wide: bool,
    pub items: Vec<PaletteItem<'a>>,
    pub selected: usize,
    /// The row under the mouse.
    pub hover: Option<usize>,
}

/// The link editor (Ctrl+K), hung below the line with the link.
pub struct LinkView<'a> {
    /// Where it hangs from: the link's start, or the caret.
    pub at: Pos,
    pub text: FieldView<'a>,
    pub url: FieldView<'a>,
}

/// Where the link editor was last drawn: the panel and its text and URL fields.
#[derive(Clone, Copy)]
pub struct LinkGeom {
    pub panel: D2D_RECT_F,
    pub text: D2D_RECT_F,
    pub url: D2D_RECT_F,
}

/// Number of palette items visible at once.
pub const PALETTE_ROWS: usize = 10;

/// The find widget at the top right of the editor area.
pub struct FindView<'a> {
    pub find: FieldView<'a>,
    /// The replacement, while replacing.
    pub replace: Option<FieldView<'a>>,
    /// "2 of 5", "No results", ...
    pub count: &'a str,
    pub no_match: bool,
}

/// A part of the find widget, for painting and mouse clicks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FindPart {
    Panel,
    /// Shows or hides the replace row.
    Toggle,
    Find,
    Replace,
    Count,
    Prev,
    Next,
    Close,
    ReplaceOne,
    ReplaceAll,
}

pub struct Status<'a> {
    pub left: &'a str,
    pub right: &'a str,
    /// The view mode, shown last on the right; a click on it changes the mode.
    pub mode: &'a str,
    /// A prompt shown in place of `left`: its label and field.
    pub prompt: Option<(&'a str, FieldView<'a>)>,
}

pub struct View {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    /// System fonts plus the per-user ones DirectWrite leaves out, built when first
    /// needed; `None` when there are no per-user fonts.
    all_fonts: OnceCell<Option<IDWriteFontCollection>>,
    wic: Option<IWICImagingFactory>,
    rt: Option<ID2D1HwndRenderTarget>,
    brushes: Vec<ID2D1SolidColorBrush>,
    formats: HashMap<(Family, u32, i32), IDWriteTextFormat>,
    /// Formats for font-picker previews, by family name.
    preview_formats: HashMap<String, IDWriteTextFormat>,
    pub palette_geom: Option<PaletteGeom>,
    pub link_geom: Option<LinkGeom>,
    pub popup_geom: Option<PaletteGeom>,
    /// Widths of the explorer and the outline, before the UI scale.
    pub panel_sizes: (f32, f32),
    /// The text fields on screen, the topmost last, and the caret of the focused one.
    fields: RefCell<Vec<PaintedField>>,
    pub field_caret: Cell<(f32, f32)>,
    pub grid_geom: Option<TableGeom>,
    /// Where dragged files would be inserted.
    pub drop_caret: Option<Pos>,
    /// x range of the view mode in the status bar, as last painted.
    mode_geom: Option<(f32, f32)>,
    /// The mouse is over the view mode in the status bar.
    pub mode_hover: bool,
    /// The command link under the mouse: its line and layout start.
    pub hover_link: Option<(usize, u32)>,
    /// A tooltip at a client point (DIPs).
    pub tooltip: Option<(f32, f32, String)>,
    /// Selected cells of the table being edited: first and last line, column.
    pub cell_sel: Option<(usize, usize, usize)>,
    /// Whether the explorer panel is shown on the left.
    pub explorer: bool,
    /// Whether the outline panel is shown on the right.
    pub outline: bool,
    /// Whether the Search in Files panel is shown above the document.
    pub search: bool,
    /// `[[wiki]]` link names (lower case) with no note, drawn dimmed; `links_gen`
    /// changes with them, so lines with wiki links are laid out again.
    pub missing_links: HashSet<String>,
    pub links_gen: u64,
    /// The light and dark palettes, in `Ink` order.
    colors: ([u32; INK_COUNT], [u32; INK_COUNT]),
    /// Folded headings (by line); `fold_gen` changes with them.
    pub folds: HashSet<usize>,
    pub fold_gen: u64,
    /// Misspelled byte ranges by line, underlined when painted.
    pub spelling: HashMap<usize, Vec<std::ops::Range<usize>>>,
    /// The last paint's EndDraw error, for the chaos test: a frame that fails to
    /// draw leaves the window showing an old one.
    #[cfg(test)]
    pub draw_error: Option<windows::core::HRESULT>,
    /// Find matches by line while the find widget is open, and the one selected.
    pub find_hits: HashMap<usize, Vec<std::ops::Range<usize>>>,
    pub find_current: Option<(usize, std::ops::Range<usize>)>,
    /// The highlighting state after each code line, by line, language and state
    /// before it, so unchanged code is not tokenized again.
    code_states: HashMap<u64, highlight::State>,
    opts: RenderOptions,
    /// How floating popups are framed.
    pub popup_style: PopupStyle,
    body_font: HSTRING,
    mono_font: HSTRING,
    boxes: HashMap<u64, Rc<TextBox>>,
    tables: HashMap<u64, Rc<TableBox>>,
    images: HashMap<PathBuf, Option<Rc<Img>>>,
    pub dark: bool,
    pub zoom: f32,
    pub dpi: f32,
    /// Client size in DIPs.
    pub w: f32,
    pub h: f32,
    pub rows: Vec<Row>,
    decor: Vec<Decor>,
    pub total_h: f32,
    x0: f32,
    cw: f32,
}

fn system_fonts(dw: &IDWriteFactory) -> Option<IDWriteFontCollection> {
    let mut coll = None;
    unsafe { dw.GetSystemFontCollection(&mut coll, false).ok()? };
    coll
}

fn has_family(coll: &IDWriteFontCollection, name: &str) -> bool {
    let mut idx = 0;
    let mut exists = BOOL(0);
    unsafe { coll.FindFamilyName(&HSTRING::from(name), &mut idx, &mut exists) }.is_ok()
        && exists.as_bool()
}

fn font_exists(dw: &IDWriteFactory, name: &str) -> bool {
    system_fonts(dw).is_some_and(|c| has_family(&c, name))
}

/// The system font set plus the fonts installed for this user only.
fn merged_fonts(dw: &IDWriteFactory) -> Option<IDWriteFontCollection> {
    let files = platform::user_font_files();
    if files.is_empty() {
        return None;
    }
    unsafe {
        let f6: IDWriteFactory6 = dw.cast().ok()?;
        let builder = f6.CreateFontSetBuilder().ok()?;
        builder.AddFontSet(&f6.GetSystemFontSet(false).ok()?).ok()?;
        for path in files {
            let _ = builder.AddFontFile(&HSTRING::from(path.as_os_str()));
        }
        let set = builder.CreateFontSet().ok()?;
        IDWriteFactory3::CreateFontCollectionFromFontSet(&f6, &set)
            .ok()?
            .cast()
            .ok()
    }
}

impl View {
    pub fn new(dark: bool) -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
            let mono = ["Cascadia Mono", "Consolas"]
                .into_iter()
                .find(|f| font_exists(&dw, f))
                .unwrap_or("Courier New");
            Ok(View {
                d2d,
                dw,
                all_fonts: OnceCell::new(),
                wic,
                rt: None,
                brushes: Vec::new(),
                formats: HashMap::new(),
                preview_formats: HashMap::new(),
                palette_geom: None,
                link_geom: None,
                popup_geom: None,
                panel_sizes: (SIDEBAR_W, OUTLINE_W),
                fields: RefCell::default(),
                field_caret: Cell::default(),
                grid_geom: None,
                cell_sel: None,
                drop_caret: None,
                mode_geom: None,
                mode_hover: false,
                hover_link: None,
                tooltip: None,
                explorer: false,
                outline: false,
                search: false,
                missing_links: HashSet::new(),
                links_gen: 0,
                colors: (LIGHT, DARK),
                spelling: HashMap::new(),
                #[cfg(test)]
                draw_error: None,
                find_hits: HashMap::new(),
                find_current: None,
                folds: HashSet::new(),
                fold_gen: 0,
                code_states: HashMap::new(),
                opts: RenderOptions::default(),
                popup_style: PopupStyle::default(),
                body_font: HSTRING::from("Segoe UI"),
                mono_font: HSTRING::from(mono),
                boxes: HashMap::new(),
                tables: HashMap::new(),
                images: HashMap::new(),
                dark,
                zoom: 1.0,
                dpi: 96.0,
                w: 800.0,
                h: 600.0,
                rows: Vec::new(),
                decor: Vec::new(),
                total_h: 0.0,
                x0: 0.0,
                cw: 0.0,
            })
        }
    }

    /// Scale of the window chrome: the UI font size option.
    pub fn ui(&self) -> f32 {
        self.opts.num(num::UI_SIZE) / 100.0
    }

    /// Whether (x, y), window coordinates, is on the view mode in the status bar.
    pub fn over_mode(&self, x: f32, y: f32) -> bool {
        y >= self.h - self.status_h() && self.mode_geom.is_some_and(|(x0, x1)| x >= x0 && x <= x1)
    }

    pub fn status_h(&self) -> f32 {
        (STATUS_H * self.ui()).round()
    }

    pub fn sidebar_w(&self) -> f32 {
        self.panel_w(self.panel_sizes.0)
    }

    /// The width of a side panel set to `size`, at the UI scale and in the room
    /// there is.
    fn panel_w(&self, size: f32) -> f32 {
        let k = self.ui();
        let open = (self.explorer as u8 + self.outline as u8).max(1) as f32;
        let room = ((self.w - DOC_MIN * k) / open).max(100.0 * k);
        (size * k).min(room).round()
    }

    /// The panel edge at window point (x, y), to drag: true for the outline's.
    pub fn panel_edge_at(&self, x: f32, y: f32) -> Option<bool> {
        if y >= self.h - self.status_h() {
            return None;
        }
        let (e, r) = (self.sidebar_w(), self.right());
        if self.explorer && x >= e - 4.0 && x < e + 3.0 {
            Some(false)
        } else if self.outline && x >= r - 1.0 && x < r + 5.0 {
            Some(true)
        } else {
            None
        }
    }

    /// Moves a panel's edge to window x. Returns whether its width changed.
    pub fn drag_panel(&mut self, outline: bool, x: f32) -> bool {
        let w = if outline { self.w - x } else { x };
        let size = (w / self.ui()).clamp(PANEL_MIN, PANEL_MAX).round();
        let (e, o) = &mut self.panel_sizes;
        let panel = if outline { o } else { e };
        std::mem::replace(panel, size) != size
    }

    pub fn sidebar_header_h(&self) -> f32 {
        (SIDEBAR_HEADER_H * self.ui()).round()
    }

    pub fn sidebar_row_h(&self) -> f32 {
        (SIDEBAR_ROW_H * self.ui()).round()
    }

    /// Left edge of the editor area.
    pub fn inset(&self) -> f32 {
        if self.explorer { self.sidebar_w() } else { 0.0 }
    }

    pub fn outline_w(&self) -> f32 {
        self.panel_w(self.panel_sizes.1)
    }

    /// Right edge of the editor area.
    pub fn right(&self) -> f32 {
        if self.outline {
            self.w - self.outline_w()
        } else {
            self.w
        }
    }

    /// Height of the file name bar.
    fn bar_h(&self) -> f32 {
        (HEADER_H * self.ui()).round()
    }

    /// Top of the document viewport: below the search panel and the file name bar.
    pub fn header_h(&self) -> f32 {
        self.search_h() + self.bar_h()
    }

    /// Palette query input height, row height, and padding.
    fn palette_metrics(&self) -> (f32, f32, f32) {
        let k = self.ui();
        (44.0 * k, 34.0 * k, 6.0 * k)
    }

    /// Height of the Search in Files panel: the top third of the editor area, with
    /// room for a few results, and leaving some of the document in view.
    pub fn search_h(&self) -> f32 {
        if !self.search {
            return 0.0;
        }
        let (input_h, item_h, pad) = self.palette_metrics();
        let area = self.h - self.status_h();
        let min = input_h + 2.0 * pad + 3.0 * item_h;
        (area / 3.0)
            .max(min)
            .min(area - self.bar_h() - 2.0 * item_h)
            .max(input_h)
            .floor()
    }

    /// Top of the floating palette.
    fn palette_top(&self) -> f32 {
        40.0f32.min(self.h * 0.08).floor()
    }

    /// Items the floating palette shows at once: fewer in a short window.
    pub fn palette_rows(&self) -> usize {
        let (input_h, item_h, pad) = self.palette_metrics();
        let room = self.h - self.status_h() - self.palette_top() - input_h - 2.0 * pad;
        ((room / item_h) as usize).clamp(1, PALETTE_ROWS)
    }

    /// Results that fit in the Search in Files panel.
    pub fn search_rows(&self) -> usize {
        let (input_h, item_h, pad) = self.palette_metrics();
        (((self.search_h() - input_h - 2.0 * pad) / item_h) as usize).max(1)
    }

    /// Height of the document viewport.
    pub fn view_h(&self) -> f32 {
        self.h - self.status_h() - self.header_h()
    }

    /// Where each part of the find widget goes (one row, or two with the
    /// replace row), hung from the top right of the document viewport. The
    /// panel comes first; later parts are drawn over it.
    pub fn find_rects(&self, replace: bool) -> Vec<(FindPart, D2D_RECT_F)> {
        let k = self.ui();
        let (row_h, pad, bw, gap) = (FIND_ROW_H * k, 4.0 * k, 24.0 * k, 4.0 * k);
        let h = if replace { 2.0 } else { 1.0 } * row_h + 2.0 * pad;
        // Clear of the scrollbar.
        let min_w = 300.0 * k;
        let right = (self.right() - 16.0 * k)
            .max((min_w + 8.0).min(self.w - 8.0))
            .floor();
        // Over the panels rather than too narrow to use, in a narrow window.
        let left = (right - FIND_W * k)
            .max((self.inset() + 8.0 * k).min(right - min_w))
            .max(4.0)
            .floor();
        let top = self.header_h();
        let mut v = vec![
            (FindPart::Panel, rect(left, top, right, top + h)),
            (
                FindPart::Toggle,
                rect(left + pad, top + pad, left + pad + 18.0 * k, top + h - pad),
            ),
        ];
        let (y0, y1) = (top + pad + 3.0 * k, top + pad + row_h - 3.0 * k);
        let mut x = right - pad;
        for part in [FindPart::Close, FindPart::Next, FindPart::Prev] {
            v.push((part, rect(x - bw, y0, x, y1)));
            x -= bw;
        }
        let count = rect(x - 76.0 * k, y0, x - gap, y1);
        let find = rect(left + pad + 18.0 * k + gap, y0, count.left - gap, y1);
        v.push((FindPart::Count, count));
        v.push((FindPart::Find, find));
        if replace {
            let (y0, y1) = (y0 + row_h, y1 + row_h);
            let one = find.right + 6.0 * k;
            let all = one + 62.0 * k + gap;
            v.push((FindPart::Replace, rect(find.left, y0, find.right, y1)));
            v.push((FindPart::ReplaceOne, rect(one, y0, one + 62.0 * k, y1)));
            v.push((FindPart::ReplaceAll, rect(all, y0, all + 36.0 * k, y1)));
        }
        v
    }

    /// The part of the find widget at window point (x, y), if any.
    pub fn find_part_at(&self, replace: bool, x: f32, y: f32) -> Option<FindPart> {
        self.find_rects(replace)
            .into_iter()
            .rev()
            .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(p, _)| p)
    }

    /// Code font size relative to the text it is in.
    fn code_scale(&self) -> f32 {
        self.opts.num(num::CODE_SIZE) / 100.0
    }

    fn palette(&self) -> &[u32; INK_COUNT] {
        if self.dark {
            &self.colors.1
        } else {
            &self.colors.0
        }
    }

    /// Sets the light and dark palettes (from theme.ini) and repaints with them.
    pub fn set_colors(&mut self, light: [u32; INK_COUNT], dark: [u32; INK_COUNT]) {
        self.colors = (light, dark);
        self.apply_theme();
    }

    /// Re-applies the palette to existing brushes (layouts keep referencing them).
    pub fn apply_theme(&mut self) {
        let pal = self.palette();
        for (b, &c) in self.brushes.iter().zip(pal.iter()) {
            unsafe { b.SetColor(&color(c)) };
        }
    }

    pub fn ensure_target(&mut self, hwnd: HWND) -> Result<()> {
        if self.rt.is_some() {
            return Ok(());
        }
        unsafe {
            let mut rc = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
            // Software rendering: a hardware target loads the GPU driver, which
            // blocks startup for ~90 ms and adds ~30 MB of private memory, while
            // a full repaint in software still takes only a few milliseconds.
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                ..Default::default()
            };
            let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: (rc.right - rc.left).max(1) as u32,
                    height: (rc.bottom - rc.top).max(1) as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = self.d2d.CreateHwndRenderTarget(&props, &hprops)?;
            rt.SetDpi(self.dpi, self.dpi);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.brushes = self
                .palette()
                .iter()
                .map(|&c| rt.CreateSolidColorBrush(&color(c), None))
                .collect::<Result<_>>()?;
            self.rt = Some(rt);
            // Layouts reference the old brushes as drawing effects.
            self.boxes.clear();
            self.tables.clear();
            self.images.clear();
        }
        Ok(())
    }

    pub fn resize(&mut self, pw: u32, ph: u32, dpi: f32) {
        self.dpi = dpi;
        self.w = pw as f32 * 96.0 / dpi;
        self.h = ph as f32 * 96.0 / dpi;
        if let Some(rt) = &self.rt {
            unsafe {
                rt.SetDpi(dpi, dpi);
                let _ = rt.Resize(&D2D_SIZE_U {
                    width: pw.max(1),
                    height: ph.max(1),
                });
            }
        }
    }

    fn brush(&self, ink: Ink) -> &ID2D1SolidColorBrush {
        &self.brushes[ink as usize]
    }

    pub fn options(&self) -> RenderOptions {
        self.opts
    }

    /// Applies new rendering options; cached document layouts are rebuilt.
    pub fn set_options(&mut self, o: RenderOptions) {
        if self.opts == o {
            return;
        }
        if self.opts.num(num::LINE_HEIGHT) != o.num(num::LINE_HEIGHT) {
            self.formats.retain(|k, _| k.0 == Family::Ui);
        }
        if self.opts.num(num::UI_SIZE) != o.num(num::UI_SIZE) {
            self.preview_formats.clear();
        }
        self.opts = o;
        self.boxes.clear();
        self.tables.clear();
    }

    pub fn body_font(&self) -> String {
        self.body_font.to_string()
    }

    pub fn code_font(&self) -> String {
        self.mono_font.to_string()
    }

    /// Switches the font of code blocks and inline code.
    pub fn set_code_font(&mut self, name: &str) {
        if self.mono_font == name {
            return;
        }
        self.mono_font = HSTRING::from(name);
        self.formats.retain(|k, _| k.0 != Family::Mono);
        self.boxes.clear();
        self.tables.clear();
    }

    pub fn has_font(&self, name: &str) -> bool {
        font_exists(&self.dw, name) || self.all_fonts().is_some_and(|c| has_family(c, name))
    }

    fn all_fonts(&self) -> Option<&IDWriteFontCollection> {
        self.all_fonts
            .get_or_init(|| merged_fonts(&self.dw))
            .as_ref()
    }

    /// The collection to find `family` in: the system one (`None`) unless only the
    /// per-user fonts have it, so those are not loaded at startup without need.
    fn collection_for(&self, family: &str) -> Option<&IDWriteFontCollection> {
        if font_exists(&self.dw, family) {
            None
        } else {
            self.all_fonts()
        }
    }

    /// Switches the document font; every cached layout is rebuilt.
    pub fn set_body_font(&mut self, name: &str) {
        if self.body_font == name {
            return;
        }
        self.body_font = HSTRING::from(name);
        self.formats.retain(|k, _| k.0 != Family::Body);
        self.boxes.clear();
        self.tables.clear();
    }

    /// Installed font family names (English names where available), sorted, each with
    /// whether the font can draw its own name (false for icon and symbol fonts) and
    /// whether it is monospaced.
    pub fn font_families(&self) -> Vec<(String, bool, bool)> {
        let mut out = Vec::new();
        unsafe {
            let Some(coll) = self.all_fonts().cloned().or_else(|| system_fonts(&self.dw)) else {
                return out;
            };
            for i in 0..coll.GetFontFamilyCount() {
                let Ok(family) = coll.GetFontFamily(i) else {
                    continue;
                };
                let Ok(names) = family.GetFamilyNames() else {
                    continue;
                };
                let font = family
                    .GetFirstMatchingFont(
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                    )
                    .ok();
                let (mut idx, mut exists) = (0u32, BOOL(0));
                let _ = names.FindLocaleName(w!("en-us"), &mut idx, &mut exists);
                if !exists.as_bool() {
                    idx = 0;
                }
                let Ok(len) = names.GetStringLength(idx) else {
                    continue;
                };
                let mut buf = vec![0u16; len as usize + 1];
                if names.GetString(idx, &mut buf).is_ok() {
                    let name = String::from_utf16_lossy(&buf[..len as usize]);
                    let previewable = font.as_ref().is_some_and(|f| {
                        !f.IsSymbolFont().as_bool()
                            && name
                                .chars()
                                .all(|c| f.HasCharacter(c as u32).is_ok_and(|b| b.as_bool()))
                    });
                    let mono = font
                        .and_then(|f| f.cast::<IDWriteFont1>().ok())
                        .is_some_and(|f| f.IsMonospacedFont().as_bool());
                    out.push((name, previewable, mono));
                }
            }
        }
        out.sort_by_key(|n| n.0.to_lowercase());
        out.dedup_by(|a, b| a.0 == b.0);
        out
    }

    /// A text format; `Ui` sizes are at 100% UI font size and scaled here.
    fn format(&mut self, family: Family, size: f32, weight: i32) -> IDWriteTextFormat {
        let size = if family == Family::Ui {
            size * self.ui()
        } else {
            size
        };
        let key = (family, (size * 100.0) as u32, weight);
        if let Some(f) = self.formats.get(&key) {
            return f.clone();
        }
        let mono = family == Family::Mono;
        let is_ui = family == Family::Ui;
        let ui = HSTRING::from("Segoe UI");
        let family = match family {
            Family::Body => &self.body_font,
            Family::Mono => &self.mono_font,
            Family::Ui => &ui,
        };
        let f = unsafe {
            let f = self
                .dw
                .CreateTextFormat(
                    family,
                    self.collection_for(&family.to_string()),
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
                .expect("CreateTextFormat");
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
            // Proportional spacing; the extra space is split roughly evenly above and
            // below the text. Code lines are a touch looser than body text.
            let lh = if is_ui {
                1.25
            } else {
                self.opts.num(num::LINE_HEIGHT) / 100.0
            };
            let spacing = if mono { lh + 0.05 } else { lh };
            let baseline = 1.0 + (spacing - 1.0) * 0.5;
            let _ = f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_PROPORTIONAL, spacing, baseline);
            f
        };
        self.formats.insert(key, f.clone());
        f
    }

    fn base(&self) -> f32 {
        16.0 * self.zoom
    }

    /// Builds a text box for `line[from..to]`. Inline syntax is parsed from `content`
    /// and shown as `syntax` says; `[from, content)` is the hanging syntax prefix. A
    /// list marker at byte `bullet` in the prefix is drawn as a bullet shape instead
    /// of its character.
    #[allow(clippy::too_many_arguments)]
    fn make_box(
        &mut self,
        line: &str,
        from: usize,
        to: usize,
        content: usize,
        st: BoxStyle,
        syntax: Syntax,
        inline: bool,
        width: f32,
        bullet: Option<usize>,
    ) -> TextBox {
        let mut inl = if inline {
            markdown::parse_inline(line, content, to)
        } else {
            Default::default()
        };
        let mut callout = None;
        if st.callout {
            let lead = line[content..to].len() - line[content..to].trim_start().len();
            let t = content + lead;
            if let Some(close) = line[t..to].strip_prefix("[!").and_then(|r| r.find(']')) {
                let name = t + 2..t + 2 + close;
                inl.hidden.push(t..t + 2);
                inl.hidden.push(name.end..name.end + 1);
                inl.hidden.sort_by_key(|r| r.start);
                callout = Some((name, callout_ink(&line[t..])));
            }
        }
        let hidden: &[std::ops::Range<usize>] = match syntax {
            Syntax::Hidden => &inl.hidden,
            Syntax::Shown => &[],
        };
        let active = syntax != Syntax::Hidden;
        let subs: &[(std::ops::Range<usize>, String)] = if active { &[] } else { &inl.subs };
        let mut text = Vec::with_capacity(to - from);
        let mut d2s = Vec::with_capacity(to - from + 1);
        let (mut h, mut sb, mut skip_to) = (0, 0, 0);
        for (off, ch) in line[from..to].char_indices() {
            let i = from + off;
            if i < skip_to {
                continue;
            }
            while h < hidden.len() && hidden[h].end <= i {
                h += 1;
            }
            if h < hidden.len() && hidden[h].start <= i {
                continue;
            }
            while sb < subs.len() && subs[sb].0.start < i {
                sb += 1;
            }
            let mut buf = [0u8; 4];
            let shown: &str = if sb < subs.len() && subs[sb].0.start == i {
                skip_to = subs[sb].0.end;
                &subs[sb].1
            } else {
                ch.encode_utf8(&mut buf)
            };
            for u in shown.encode_utf16() {
                text.push(u);
                d2s.push(i as u32);
            }
        }
        d2s.push(to as u32);
        let s2d = |src: usize| {
            d2s.partition_point(|&s| (s as usize) < src)
                .min(d2s.len() - 1) as u32
        };
        // Layout indices before `n` are the prefix, which gets its own layout.
        let n = if content > from { s2d(content) } else { 0 };
        let loc = |a: usize, b: usize| range(s2d(a).saturating_sub(n), s2d(b).saturating_sub(n));
        let bullet = bullet.filter(|&b| from <= b && b < content).map(&s2d);
        if let Some(b) = bullet {
            // An en space leaves room for the bullet shape and the caret beside it.
            text[b as usize] = 0x2002;
        }

        let family = if st.mono { Family::Mono } else { Family::Body };
        let format = self.format(family, st.size, st.weight);
        let layout = unsafe {
            self.dw
                .CreateTextLayout(&text[n as usize..], &format, width.max(1.0), 1.0e6)
                .expect("CreateTextLayout")
        };
        let mut bgs = Vec::new();
        let mut links = Vec::new();
        unsafe {
            for (r, sty) in &inl.spans {
                let rr = loc(r.start, r.end);
                match sty {
                    Style::Bold => {
                        let _ = layout.SetFontWeight(
                            if st.weight >= 600 {
                                DWRITE_FONT_WEIGHT_EXTRA_BOLD
                            } else {
                                DWRITE_FONT_WEIGHT_BOLD
                            },
                            rr,
                        );
                    }
                    Style::Italic => {
                        let _ = layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, rr);
                    }
                    Style::Strike => {
                        let _ = layout.SetStrikethrough(true, rr);
                    }
                    Style::Code => {
                        let _ = layout.SetFontFamilyName(&self.mono_font, rr);
                        let _ = layout.SetFontSize(st.size * self.code_scale(), rr);
                        bgs.push((
                            n + rr.startPosition,
                            n + rr.startPosition + rr.length,
                            Ink::InlineCodeBg,
                        ));
                    }
                    Style::Link if self.is_missing(r, &inl.links) => {
                        let _ = layout.SetDrawingEffect(self.brush(Ink::Dim), rr);
                        let _ = layout.SetUnderline(true, rr);
                    }
                    Style::Link => {
                        let _ = layout.SetDrawingEffect(self.brush(Ink::Link), rr);
                        bgs.push((
                            n + rr.startPosition,
                            n + rr.startPosition + rr.length,
                            Ink::LinkBg,
                        ));
                    }
                    Style::Image => {
                        let _ = layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, rr);
                        let _ = layout.SetDrawingEffect(self.brush(Ink::Link), rr);
                    }
                    Style::Mark => bgs.push((
                        n + rr.startPosition,
                        n + rr.startPosition + rr.length,
                        Ink::Mark,
                    )),
                    Style::Comment => {
                        let _ = layout.SetDrawingEffect(self.brush(Ink::Dim), rr);
                    }
                    Style::Command => {
                        let _ = layout.SetDrawingEffect(self.brush(Ink::CommandText), rr);
                        let a = n + rr.startPosition;
                        bgs.push((a, a + rr.length, Ink::CommandBg));
                    }
                }
            }
            if let Some((lang, mut state)) = st.code {
                for (r, tok) in highlight::spans(lang, &line[content..to], &mut state) {
                    let ink = match tok {
                        Tok::Keyword => Ink::CodeKeyword,
                        Tok::Str => Ink::CodeString,
                        Tok::Comment => Ink::CodeComment,
                        Tok::Number => Ink::CodeNumber,
                        Tok::Type => Ink::CodeType,
                    };
                    let rr = loc(content + r.start, content + r.end);
                    let _ = layout.SetDrawingEffect(self.brush(ink), rr);
                }
            }
            if let Some((r, ink)) = &callout {
                let rr = loc(r.start, r.end);
                let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, rr);
                let _ = layout.SetDrawingEffect(self.brush(*ink), rr);
            }
            for (r, target, title) in &inl.links {
                links.push((s2d(r.start), s2d(r.end), target.clone(), title.clone()));
            }
            let dim = self.brush(Ink::Dim);
            if active {
                for r in &inl.hidden {
                    let _ = layout.SetDrawingEffect(dim, loc(r.start, r.end));
                }
            }
        }
        let baseline = line_metrics(&layout).first().map_or(0.0, |m| m.baseline);
        // A shown syntax prefix (while editing, or always-visible heading markers).
        let pre = (n > 0).then(|| unsafe {
            let l = self
                .dw
                .CreateTextLayout(&text[..n as usize], &format, 1.0e5, 1.0e6)
                .expect("CreateTextLayout");
            let _ = l.SetDrawingEffect(self.brush(Ink::Dim), range(0, n));
            let width = layout_caret(&l, n).0;
            let dy = baseline - line_metrics(&l).first().map_or(0.0, |m| m.baseline);
            Prefix {
                layout: l,
                len: n,
                width,
                dy,
            }
        });
        TextBox {
            height: Cell::new(layout_height(&layout)),
            layout,
            d2s,
            width: Cell::new(width),
            bgs,
            links,
            pre,
            bullet,
            marker: None,
            baseline,
            ink: st.ink,
        }
    }

    /// Whether the link shown at `label` is a `[[wiki]]` link to a missing note.
    fn is_missing(
        &self,
        label: &std::ops::Range<usize>,
        links: &[(std::ops::Range<usize>, String, String)],
    ) -> bool {
        !self.missing_links.is_empty()
            && links.iter().any(|(r, target, _)| {
                r == label
                    && wiki_name(target)
                        .is_some_and(|n| self.missing_links.contains(&n.to_lowercase()))
            })
    }

    fn cached_box<F: FnOnce(&mut Self) -> TextBox>(
        &mut self,
        old: &mut HashMap<u64, Rc<TextBox>>,
        key: u64,
        width: f32,
        make: F,
    ) -> Rc<TextBox> {
        let tb = match old.remove(&key).or_else(|| self.boxes.get(&key).cloned()) {
            Some(tb) => tb,
            None => Rc::new(make(self)),
        };
        let _ = width;
        self.boxes.insert(key, tb.clone());
        tb
    }

    fn load_image(&mut self, src: &str, doc_dir: Option<&Path>) -> Option<Rc<Img>> {
        if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("data:") {
            return None;
        }
        let src = crate::attach::decode(src.strip_prefix("file:///").unwrap_or(src));
        let mut path = PathBuf::from(&src);
        if path.is_relative() {
            path = doc_dir.map(|d| d.join(&src)).unwrap_or(path);
        }
        if let Some(cached) = self.images.get(&path) {
            return cached.clone();
        }
        let img = (|| -> Result<Img> {
            let wic = self.wic.as_ref().ok_or(Error::from(E_FAIL))?;
            let rt = self.rt.as_ref().ok_or(Error::from(E_FAIL))?;
            unsafe {
                let dec = wic.CreateDecoderFromFilename(
                    &HSTRING::from(path.as_os_str()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )?;
                let frame = dec.GetFrame(0)?;
                let conv = wic.CreateFormatConverter()?;
                conv.Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )?;
                let bmp = rt.CreateBitmapFromWicBitmap(&conv, None)?;
                let (mut w, mut h) = (0u32, 0u32);
                conv.GetSize(&mut w, &mut h)?;
                Ok(Img {
                    bmp,
                    w: w as f32,
                    h: h as f32,
                })
            }
        })()
        .ok()
        .map(Rc::new);
        self.images.insert(path, img.clone());
        img
    }

    fn make_table(
        &mut self,
        lines: &[String],
        infos: &[LineInfo],
        start: usize,
        end: usize,
        width: f32,
    ) -> TableBox {
        let z = self.zoom;
        let (pad_x, pad_y) = (10.0 * z, self.opts.num(num::TABLE_PADDING) * z);
        let qend = infos[start].qend;
        let aligns =
            markdown::delim_row(&lines[start + 1][infos[start + 1].qend..]).unwrap_or_default();
        let header = markdown::split_cells(&lines[start], qend);
        let ncols = header.len().max(1);
        let size = self.base();
        let mut rows: Vec<(Vec<Cellbox>, f32)> = Vec::new();
        let mut natural = vec![40.0 * z; ncols];
        for (r, li) in (start..end).enumerate() {
            if r == 1 {
                rows.push((Vec::new(), 0.0));
                continue;
            }
            let line = lines[li].as_str();
            let cells = markdown::split_cells(line, infos[li].qend);
            let st = BoxStyle {
                mono: false,
                size,
                weight: if r == 0 { 600 } else { 400 },
                ink: if r == 0 { Ink::Heading } else { Ink::Text },
                callout: false,
                code: None,
            };
            let mut row = Vec::new();
            for (c, nat) in natural.iter_mut().enumerate() {
                let rg = cells.get(c).cloned().unwrap_or(line.len()..line.len());
                let tb = self.make_box(
                    line,
                    rg.start,
                    rg.end,
                    rg.start,
                    st,
                    Syntax::Hidden,
                    true,
                    1.0e5,
                    None,
                );
                let mut m = DWRITE_TEXT_METRICS::default();
                unsafe {
                    let _ = tb.layout.GetMetrics(&mut m);
                }
                *nat = f32::max(*nat, m.widthIncludingTrailingWhitespace + 2.0 * pad_x + 1.0);
                row.push(Cellbox {
                    tb,
                    align: aligns.get(c).copied().unwrap_or(Align::Left),
                });
            }
            rows.push((row, 0.0));
        }
        let total: f32 = natural.iter().sum();
        let col_w: Vec<f32> = if total <= width {
            natural
        } else {
            let mut min = vec![0.0; ncols];
            for (cells, _) in &rows {
                for (m, cell) in min.iter_mut().zip(cells) {
                    let word = unsafe { cell.tb.layout.DetermineMinWidth() }.unwrap_or(0.0);
                    *m = f32::max(*m, word + 2.0 * pad_x + 1.0);
                }
            }
            fit_columns(&min, &natural, width, 60.0 * z)
        };
        let mut col_x = Vec::with_capacity(ncols);
        let mut x = 0.0;
        for w in &col_w {
            col_x.push(x);
            x += w;
        }
        for (cells, h) in rows.iter_mut() {
            for (c, cell) in cells.iter_mut().enumerate() {
                cell.tb.set_width(col_w[c] - 2.0 * pad_x);
                let a = match cell.align {
                    Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                };
                unsafe {
                    let _ = cell.tb.layout.SetTextAlignment(a);
                }
                *h = f32::max(*h, cell.tb.height.get() + 2.0 * pad_y);
            }
        }
        let space_w = unsafe {
            let f = self.format(Family::Body, size, 400);
            let mut m = DWRITE_TEXT_METRICS::default();
            if let Ok(l) = self.dw.CreateTextLayout(&[b' ' as u16], &f, 1.0e5, 1.0e5) {
                let _ = l.GetMetrics(&mut m);
            }
            m.widthIncludingTrailingWhitespace
        };
        TableBox {
            col_x,
            col_w,
            rows,
            space_w,
        }
    }

    /// Lays out every line. `active` is the inclusive line range being edited; `grid`
    /// is the block id of a table whose cells are being edited (0 for none), which
    /// stays rendered as a table. In Live 2, `reveal` is an image line shown as
    /// source although the caret is not editing it as text.
    #[allow(clippy::too_many_arguments)]
    pub fn layout(
        &mut self,
        hwnd: HWND,
        lines: &[String],
        infos: &[LineInfo],
        active: (usize, usize),
        grid: u32,
        mode: ViewMode,
        reveal: Option<usize>,
        doc_dir: Option<&Path>,
    ) {
        let source = mode == ViewMode::Source;
        // Live 2 keeps rows the height they have when rendered.
        let steady = mode == ViewMode::Live2;
        if self.ensure_target(hwnd).is_err() {
            return;
        }
        let z = self.zoom;
        let base = self.base();
        let o = self.opts;
        // Option lengths scale with zoom.
        let opt = |i: usize| o.num(i) * z;
        let max_w = if o.fit_window {
            f32::INFINITY
        } else {
            opt(num::CONTENT_WIDTH)
        };
        let margin = 48.0 * z;
        let inset = self.inset();
        let area = self.right() - inset;
        self.cw = (area - 2.0 * margin).min(max_w).max(120.0);
        self.x0 = (inset + ((area - self.cw) / 2.0).max(16.0)).floor();
        let (x0, cw) = (self.x0, self.cw);
        let (qw, lw, code_pad) = (opt(num::QUOTE_INDENT), opt(num::LIST_INDENT), 16.0 * z);
        let right = x0 + cw;

        let mut old_boxes = std::mem::take(&mut self.boxes);
        let mut old_tables = std::mem::take(&mut self.tables);
        let mut old_states = std::mem::take(&mut self.code_states);
        // The code block being highlighted: its block id, language, and the state
        // its next line starts in.
        let mut fence: Option<(u32, &'static highlight::Lang, highlight::State)> = None;
        let mut rows = Vec::with_capacity(lines.len());
        self.decor.clear();

        // Code blocks and tables become active as a whole; in Live 2 only tables,
        // so a code block's fences open one at a time.
        let whole = |j: usize| {
            infos[j].block != 0 && !(steady && matches!(infos[j].kind, Kind::Fence | Kind::Code))
        };
        let (mut lo, mut hi) = (active.0.min(lines.len() - 1), active.1.min(lines.len() - 1));
        while lo > 0 && whole(lo) && infos[lo - 1].block == infos[lo].block {
            lo -= 1;
        }
        while hi + 1 < lines.len() && whole(hi) && infos[hi + 1].block == infos[hi].block {
            hi += 1;
        }

        let mut y = 28.0 * z;
        let mut table: Option<Rc<TableBox>> = None;
        // The level of the folded heading whose section is being skipped.
        let mut hiding: Option<u8> = None;
        for (i, line) in lines.iter().enumerate() {
            let info = infos[i];
            let in_grid = !source && grid != 0 && info.block == grid;
            let act = source || (mode != ViewMode::View && (lo..=hi).contains(&i) && !in_grid);
            let qx = x0 + info.quote as f32 * qw;
            let lx = qx + info.level as f32 * lw;
            let mut row = Row {
                y,
                h: 0.0,
                top: 0.0,
                x: lx,
                vis: Vis::None,
                active: act,
                marks: !act || (steady && matches!(info.kind, Kind::List { .. })),
                grid: in_grid,
                hidden: false,
            };
            // Lines under a folded heading take no space, up to the next heading of
            // the same or a higher level.
            if let Some(level) = hiding {
                if matches!(info.kind, Kind::Heading(n) if n <= level) {
                    hiding = None;
                } else {
                    row.hidden = true;
                    rows.push(row);
                    continue;
                }
            }
            if let Kind::Heading(n) = info.kind
                && !source
                && self.folds.contains(&i)
            {
                hiding = Some(n);
            }

            let code_hl = match info.kind {
                Kind::Fence if fence.is_none_or(|f| f.0 != info.block) => {
                    fence = highlight::lang(&line[info.content..])
                        .map(|l| (info.block, l, highlight::State::Code));
                    None
                }
                Kind::Code => match &mut fence {
                    Some((block, lang, state)) if *block == info.block => {
                        let start = *state;
                        let mut h = DefaultHasher::new();
                        (&line[info.content..], highlight::id(lang), start).hash(&mut h);
                        let k = h.finish();
                        *state = match old_states.remove(&k) {
                            Some(end) => end,
                            None => {
                                let mut end = start;
                                highlight::spans(lang, &line[info.content..], &mut end);
                                end
                            }
                        };
                        self.code_states.insert(k, *state);
                        Some((*lang, start))
                    }
                    _ => None,
                },
                _ => None,
            };

            let mut hasher = DefaultHasher::new();
            let links_gen = if line.contains("[[") {
                self.links_gen
            } else {
                0
            };
            let hl_key = code_hl.map(|(l, s)| (highlight::id(l), s));
            (line, info, act, mode, (z * 100.0) as u32, links_gen, hl_key).hash(&mut hasher);
            let key = hasher.finish();

            let body = BoxStyle {
                mono: false,
                size: base,
                weight: 400,
                ink: Ink::Text,
                callout: false,
                code: None,
            };
            let mono = BoxStyle {
                mono: true,
                size: base * self.code_scale(),
                weight: 400,
                ink: Ink::Text,
                callout: false,
                code: None,
            };
            // Lines of one paragraph sit closer together than separate blocks. In
            // Live 2 blank lines count as paragraph lines, so typing on one does not
            // change the spacing around it.
            let heading_hashes = o.heading_hashes && matches!(info.kind, Kind::Heading(_));
            let joins = |j: usize| {
                infos.get(j).is_some_and(|o| {
                    (o.kind == Kind::Para || (steady && o.kind == Kind::Blank))
                        && o.quote == info.quote
                        && o.level == info.level
                })
            };
            let para = opt(num::PARAGRAPH);
            let para_pad = (
                if i > 0 && joins(i - 1) { 0.0 } else { para },
                if joins(i + 1) { 0.0 } else { para },
            );
            // List items: half the item gap between items, else the list's outer spacing.
            let is_item = |j: usize| {
                infos
                    .get(j)
                    .is_some_and(|o| matches!(o.kind, Kind::List { .. }) && o.quote == info.quote)
            };
            let half_gap = opt(num::LIST_ITEM) / 2.0;
            let list_pad = (
                if i > 0 && is_item(i - 1) {
                    half_gap
                } else {
                    opt(num::LIST_BEFORE)
                },
                if is_item(i + 1) {
                    half_gap
                } else {
                    opt(num::LIST_AFTER)
                },
            );

            // Generic text row: content at `cx`, `pad` above and below.
            let text_row = |this: &mut Self,
                            row: &mut Row,
                            st: BoxStyle,
                            cx: f32,
                            rpad: f32,
                            inline: bool,
                            pad: (f32, f32),
                            old: &mut HashMap<u64, Rc<TextBox>>| {
                let marks = row.marks;
                // Shown range starts at `from`; `[from, content)` is a dimmed syntax prefix.
                let (from, content) = if source {
                    (0, 0)
                } else if act && !marks {
                    (0, info.content)
                } else if heading_hashes {
                    (info.marker, info.content)
                } else {
                    (info.content, info.content)
                };
                let w0 = right - cx - rpad;
                // An unordered item's marker is drawn as its bullet while editing too.
                let bullet = matches!(
                    info.kind,
                    Kind::List {
                        ordered: false,
                        task: None
                    }
                )
                .then_some(info.marker);
                // Live 2 keeps inline syntax hidden while editing, so text does not
                // shift as the caret enters a line.
                let syntax = if act && !steady {
                    Syntax::Shown
                } else {
                    Syntax::Hidden
                };
                let tb = this.cached_box(old, key, w0, |this| {
                    let mut tb = this.make_box(
                        line,
                        from,
                        line.len(),
                        content,
                        st,
                        syntax,
                        inline,
                        w0,
                        bullet,
                    );
                    if let (true, Kind::List { ordered: true, .. }) = (marks, info.kind) {
                        let end = line[info.marker..]
                            .find(['.', ')'])
                            .map(|p| info.marker + p + 1)
                            .unwrap_or(info.marker);
                        let num: Vec<u16> = line[info.marker..end].encode_utf16().collect();
                        let f = this.format(Family::Body, st.size, 400);
                        if let Ok(l) = unsafe { this.dw.CreateTextLayout(&num, &f, 200.0, 100.0) } {
                            let mut m = DWRITE_TEXT_METRICS::default();
                            unsafe {
                                let _ = l.GetMetrics(&mut m);
                            }
                            tb.marker = Some((l, m.width));
                        }
                    }
                    tb
                });
                tb.set_width(w0);
                row.x = cx;
                row.top = pad.0;
                row.h = tb.height.get() + pad.0 + pad.1;
                row.vis = Vis::Text(tb);
            };

            if source {
                text_row(
                    self,
                    &mut row,
                    mono,
                    x0,
                    0.0,
                    false,
                    (0.0, 0.0),
                    &mut old_boxes,
                );
                row.x = x0;
            } else {
                match info.kind {
                    // An empty paragraph line: exactly as tall as a line of text.
                    Kind::Blank if steady => text_row(
                        self,
                        &mut row,
                        body,
                        qx,
                        0.0,
                        false,
                        para_pad,
                        &mut old_boxes,
                    ),
                    Kind::Blank => {
                        text_row(
                            self,
                            &mut row,
                            body,
                            qx,
                            0.0,
                            false,
                            (0.0, 0.0),
                            &mut old_boxes,
                        );
                        let bh = opt(num::BLANK_LINE).round();
                        row.top = (bh - row.h) / 2.0;
                        row.h = bh;
                    }
                    Kind::Para => {
                        let mut done = false;
                        // Live 2 keeps an image rendered while the caret is on it.
                        if !act || (steady && reveal != Some(i)) {
                            let inl = markdown::parse_inline(line, info.content, line.len());
                            if let [(r, src)] = inl.images.as_slice()
                                && line[info.content..r.start].trim().is_empty()
                                && line[r.end..].trim().is_empty()
                                && let Some(img) = self.load_image(src, doc_dir)
                            {
                                let s = ((right - lx) / img.w).min(1.0);
                                let (w, h) = (img.w * s, img.h * s);
                                row.vis = Vis::Image(img, w, h);
                                row.top = 6.0 * z;
                                row.h = h + 12.0 * z;
                                done = true;
                            }
                        }
                        if !done {
                            let first_in_quote =
                                info.quote > 0 && (i == 0 || infos[i - 1].quote < info.quote);
                            let st = BoxStyle {
                                callout: first_in_quote,
                                ..body
                            };
                            text_row(self, &mut row, st, lx, 0.0, true, para_pad, &mut old_boxes);
                        }
                    }
                    Kind::Heading(n) => {
                        let scale = [2.0, 1.6, 1.3, 1.15, 1.0, 0.9][n as usize - 1];
                        let st = BoxStyle {
                            mono: false,
                            size: base * scale,
                            weight: 600,
                            ink: Ink::Heading,
                            callout: false,
                            code: None,
                        };
                        let rule = o.heading_rule[n as usize - 1];
                        // Smaller headings get a little less space above.
                        let top = opt(num::HEADING_ABOVE) * if n <= 2 { 1.0 } else { 0.8 };
                        let bottom = opt(num::HEADING_BELOW) + if rule { 8.0 * z } else { 0.0 };
                        text_row(
                            self,
                            &mut row,
                            st,
                            lx,
                            0.0,
                            true,
                            (top, bottom),
                            &mut old_boxes,
                        );
                        if rule {
                            self.decor.push(Decor::HLine {
                                x0: qx,
                                x1: right,
                                y: y + row.h - 4.0 * z,
                            });
                        }
                    }
                    Kind::List { task, .. } => {
                        let st = BoxStyle {
                            ink: if task == Some(true) {
                                Ink::Dim
                            } else {
                                Ink::Text
                            },
                            ..body
                        };
                        text_row(
                            self,
                            &mut row,
                            st,
                            lx + lw,
                            0.0,
                            true,
                            list_pad,
                            &mut old_boxes,
                        );
                    }
                    Kind::Rule if !act => {
                        row.vis = Vis::Rule;
                        row.h = opt(num::RULE_SPACING);
                    }
                    Kind::Rule => {
                        text_row(
                            self,
                            &mut row,
                            body,
                            lx,
                            0.0,
                            false,
                            (3.0 * z, 3.0 * z),
                            &mut old_boxes,
                        );
                        if steady {
                            row.fit(opt(num::RULE_SPACING));
                        }
                    }
                    Kind::Fence if steady => {
                        // Fences are set very small so the row, caret and backticks
                        // fit within the block's padding, which grows if it has to.
                        let st = BoxStyle {
                            ink: Ink::Dim,
                            size: base * FENCE_SCALE,
                            ..mono
                        };
                        text_row(
                            self,
                            &mut row,
                            st,
                            lx + code_pad,
                            code_pad,
                            false,
                            (0.0, 0.0),
                            &mut old_boxes,
                        );
                        let h = (row.h + 4.0 * z).max(opt(num::CODE_PADDING));
                        if act {
                            row.fit(h);
                        } else {
                            row.h = h;
                            row.vis = Vis::None;
                        }
                    }
                    Kind::Fence if !act => row.h = opt(num::CODE_PADDING),
                    Kind::Fence | Kind::Code => {
                        let st = BoxStyle {
                            ink: if act && info.kind == Kind::Fence {
                                Ink::Dim
                            } else {
                                Ink::Text
                            },
                            code: code_hl,
                            ..mono
                        };
                        text_row(
                            self,
                            &mut row,
                            st,
                            lx + code_pad,
                            code_pad,
                            false,
                            (0.0, 0.0),
                            &mut old_boxes,
                        );
                    }
                    Kind::Table { row: r } if !act => {
                        if r == 0 || table.is_none() {
                            let end = (i..lines.len())
                                .find(|&j| infos[j].block != info.block)
                                .unwrap_or(lines.len());
                            let mut h = DefaultHasher::new();
                            (
                                &lines[i..end],
                                (cw * 10.0) as u32,
                                info.quote,
                                (z * 100.0) as u32,
                                self.links_gen,
                            )
                                .hash(&mut h);
                            let tkey = h.finish();
                            let tb = match old_tables
                                .remove(&tkey)
                                .or_else(|| self.tables.get(&tkey).cloned())
                            {
                                Some(t) => t,
                                None => Rc::new(self.make_table(lines, infos, i, end, right - qx)),
                            };
                            self.tables.insert(tkey, tb.clone());
                            table = Some(tb);
                        }
                        let t = table.clone().unwrap();
                        let r = (r as usize).min(t.rows.len() - 1);
                        row.h = t.rows[r].1;
                        row.x = qx;
                        row.vis = Vis::Table(t, r);
                    }
                    Kind::Table { .. } => text_row(
                        self,
                        &mut row,
                        body,
                        lx,
                        0.0,
                        true,
                        (3.0 * z, 3.0 * z),
                        &mut old_boxes,
                    ),
                    Kind::Comment => {
                        let st = BoxStyle {
                            ink: Ink::Dim,
                            ..body
                        };
                        text_row(
                            self,
                            &mut row,
                            st,
                            lx,
                            0.0,
                            false,
                            (0.0, 0.0),
                            &mut old_boxes,
                        );
                    }
                }
            }
            if !matches!(info.kind, Kind::Table { .. }) {
                table = None;
            }
            y += row.h;
            rows.push(row);
        }

        // Code block backgrounds.
        if !source {
            let mut i = 0;
            while i < rows.len() {
                let b = infos[i].block;
                if b != 0 && matches!(infos[i].kind, Kind::Fence | Kind::Code) {
                    let mut j = i;
                    while j + 1 < rows.len() && infos[j + 1].block == b {
                        j += 1;
                    }
                    let lx = x0 + infos[i].quote as f32 * qw + infos[i].level as f32 * lw;
                    let (y0, y1) = (rows[i].y, rows[j].y + rows[j].h);
                    // A block hidden under a folded heading has no height.
                    if y1 > y0 {
                        self.decor.push(Decor::Block {
                            x0: lx,
                            x1: right,
                            y0,
                            y1,
                        });
                    }
                    i = j + 1;
                } else {
                    i += 1;
                }
            }
            // Blockquote bars, colored for callouts such as `> [!NOTE]`.
            let max_q = infos.iter().map(|i| i.quote).max().unwrap_or(0);
            for d in 1..=max_q {
                let mut i = 0;
                while i < rows.len() {
                    if infos[i].quote >= d {
                        let mut j = i;
                        while j + 1 < rows.len() && infos[j + 1].quote >= d {
                            j += 1;
                        }
                        let first = &lines[i][infos[i].qend.min(lines[i].len())..];
                        let ink = callout_ink(first);
                        let x = x0 + (d - 1) as f32 * qw + 2.0 * z;
                        let (y0, y1) = (rows[i].y, rows[j].y + rows[j].h);
                        // A quote hidden under a folded heading has no height;
                        // its bar, inset 2px at each end, would be drawn inverted.
                        if y1 > y0 {
                            self.decor.push(Decor::Bar { x, y0, y1, ink });
                        }
                        i = j + 1;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        self.total_h = y;
        self.grid_geom = None;
        let grid_rows: Vec<&Row> = rows.iter().filter(|r| r.grid && r.h > 0.0).collect();
        if let (Some(first), Some(last)) = (grid_rows.first(), grid_rows.last())
            && let Vis::Table(t, _) = &first.vis
        {
            let x0 = first.x;
            self.grid_geom = Some(TableGeom {
                x0,
                y0: first.y,
                x1: x0 + t.col_w.iter().sum::<f32>(),
                y1: last.y + last.h,
                col_x: t.col_x.iter().map(|c| x0 + c).collect(),
                col_w: t.col_w.clone(),
            });
        }
        self.rows = rows;
    }

    fn table_button(&self) -> (f32, f32) {
        (3.0 * self.zoom, 16.0 * self.zoom)
    }

    /// Whether (x, y) in document coordinates is near the table being edited, where
    /// its editing controls appear.
    pub fn near_grid(&self, x: f32, y: f32) -> bool {
        let Some(g) = &self.grid_geom else {
            return false;
        };
        let (gap, bw) = self.table_button();
        x >= g.x0 - 8.0
            && x <= g.x1 + gap + bw + 8.0
            && y >= g.y0 - 14.0 * self.zoom
            && y <= g.y1 + gap + bw + 8.0
    }

    /// The table editing control at (x, y), document coordinates.
    pub fn table_ui_at(&self, x: f32, y: f32) -> Option<TableUi> {
        if !self.near_grid(x, y) {
            return None;
        }
        let g = self.grid_geom.as_ref()?;
        let (gap, bw) = self.table_button();
        let z = self.zoom;
        if x >= g.x1 + gap && x <= g.x1 + gap + bw && y >= g.y0 && y <= g.y1 {
            return Some(TableUi::AddColumn);
        }
        if y >= g.y1 + gap && y <= g.y1 + gap + bw && x >= g.x0 && x <= g.x1 {
            return Some(TableUi::AddRow);
        }
        if y >= g.y0 - 12.0 * z && y < g.y0 {
            let c = self.grid_column_at(x)?;
            let mid = g.col_x[c] + g.col_w[c] / 2.0;
            if (x - mid).abs() <= 14.0 * z {
                return Some(TableUi::ColumnHandle(c));
            }
        }
        None
    }

    /// Column of the table being edited under document x.
    pub fn grid_column_at(&self, x: f32) -> Option<usize> {
        let g = self.grid_geom.as_ref()?;
        (0..g.col_x.len()).find(|&c| x >= g.col_x[c] && x < g.col_x[c] + g.col_w[c])
    }

    /// Draws the add-row/add-column buttons and the hovered column's handle.
    unsafe fn paint_table_ui(&self, rt: &ID2D1HwndRenderTarget, mouse: (f32, f32)) {
        let Some(g) = &self.grid_geom else { return };
        if !self.near_grid(mouse.0, mouse.1) {
            return;
        }
        let z = self.zoom;
        let (gap, bw) = self.table_button();
        let hover = self.table_ui_at(mouse.0, mouse.1);
        let plus = |cx: f32, cy: f32, ink: Ink| unsafe {
            let s = 4.0 * z;
            rt.FillRectangle(
                &rect(cx - s, cy - 0.75 * z, cx + s, cy + 0.75 * z),
                self.brush(ink),
            );
            rt.FillRectangle(
                &rect(cx - 0.75 * z, cy - s, cx + 0.75 * z, cy + s),
                self.brush(ink),
            );
        };
        let button = |r: D2D_RECT_F, on: bool| unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 4.0 * z,
                radiusY: 4.0 * z,
            };
            rt.FillRoundedRectangle(
                &rr,
                self.brush(if on {
                    Ink::PaletteSel
                } else {
                    Ink::TableHeader
                }),
            );
            rt.DrawRoundedRectangle(&rr, self.brush(Ink::Rule), 1.0, None);
            let ink = if on { Ink::Accent } else { Ink::Dim };
            plus((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0, ink);
        };
        unsafe {
            button(
                rect(g.x1 + gap, g.y0, g.x1 + gap + bw, g.y1),
                hover == Some(TableUi::AddColumn),
            );
            button(
                rect(g.x0, g.y1 + gap, g.x1, g.y1 + gap + bw),
                hover == Some(TableUi::AddRow),
            );
            if let Some(c) = self.grid_column_at(mouse.0) {
                let mid = g.col_x[c] + g.col_w[c] / 2.0;
                let on = hover == Some(TableUi::ColumnHandle(c));
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect(
                        mid - 11.0 * z,
                        g.y0 - 9.0 * z,
                        mid + 11.0 * z,
                        g.y0 - 3.0 * z,
                    ),
                    radiusX: 3.0 * z,
                    radiusY: 3.0 * z,
                };
                rt.FillRoundedRectangle(&rr, self.brush(if on { Ink::Accent } else { Ink::Dim }));
            }
        }
    }

    pub fn max_scroll(&self) -> f32 {
        let view_h = self.view_h();
        (self.total_h + view_h * 0.5 - view_h).max(0.0)
    }

    /// Caret (x, top, height) in document coordinates.
    pub fn caret_rect(&self, p: Pos) -> Option<(f32, f32, f32)> {
        let row = self.rows.get(p.line)?;
        match &row.vis {
            Vis::Text(tb) => {
                let (x, y, h) = tb.caret(tb.s2d(p.col));
                Some((row.x + x, row.y + row.top + y, h))
            }
            Vis::Table(t, r) if row.h > 0.0 => {
                let c = t.cell_at_col(*r, p.col);
                let tb = &t.rows[*r].0.get(c)?.tb;
                let (x, y, h) = tb.caret(tb.s2d(p.col));
                // Past the cell's text the caret is in spaces typed after it.
                let text_end = *tb.d2s.last().unwrap() as usize;
                let x = x + p.col.saturating_sub(text_end) as f32 * t.space_w;
                let top = row.y + (row.h - tb.height.get()) / 2.0;
                Some((row.x + t.col_x[c] + 10.0 * self.zoom + x, top + y, h))
            }
            // Before or after the whole image, as tall as it.
            Vis::Image(_, w, h) => {
                let x = if p.col == 0 { row.x } else { row.x + w };
                Some((x, row.y + row.top, *h))
            }
            _ => Some((row.x, row.y, row.h.max(self.base()))),
        }
    }

    /// Whether line `i` is shown as an image.
    pub fn is_image(&self, i: usize) -> bool {
        matches!(self.rows.get(i).map(|r| &r.vis), Some(Vis::Image(..)))
    }

    /// For vertical movement within a wrapped row: a y (document coordinates) on the
    /// adjacent visual line, or None when the caret is on the row's first/last line.
    pub fn adjacent_line_y(&self, p: Pos, down: bool) -> Option<f32> {
        let row = self.rows.get(p.line)?;
        let Vis::Text(tb) = &row.vis else { return None };
        let (idx, lines) = tb.visual_lines(tb.s2d(p.col));
        let target = if down { idx + 1 } else { idx.checked_sub(1)? };
        let (top, h) = *lines.get(target)?;
        Some(row.y + row.top + top + h / 2.0)
    }

    /// Source column at the end of the caret's visual line in a wrapped row, or
    /// None when the caret is on the row's last visual line.
    pub fn wrap_end_col(&self, p: Pos) -> Option<usize> {
        let row = self.rows.get(p.line)?;
        let Vis::Text(tb) = &row.vis else { return None };
        let i = tb.wrap_end(tb.s2d(p.col))?;
        Some(tb.d2s[i as usize] as usize)
    }

    /// Source column at the start of the caret's visual line in a wrapped row, or
    /// None when the caret is on the row's first visual line.
    pub fn wrap_start_col(&self, p: Pos) -> Option<usize> {
        let row = self.rows.get(p.line)?;
        let Vis::Text(tb) = &row.vis else { return None };
        let i = tb.wrap_start(tb.s2d(p.col))?;
        Some(tb.d2s[i as usize] as usize)
    }

    /// y inside the first (or last) visual line of row `i`.
    pub fn row_probe_y(&self, i: usize, last: bool) -> f32 {
        let row = &self.rows[i];
        let y = match &row.vis {
            Vis::Text(tb) => {
                let top = row.y + row.top;
                if last {
                    top + tb.height.get() - 2.0
                } else {
                    top + 2.0
                }
            }
            _ => row.y + row.h / 2.0,
        };
        // Blank rows are shorter than their text box; stay inside the row.
        y.clamp(row.y + 0.5, row.y + row.h - 0.5)
    }

    pub fn row_at(&self, y: f32) -> usize {
        let mut i = self
            .rows
            .partition_point(|r| r.y <= y)
            .saturating_sub(1)
            .min(self.rows.len().saturating_sub(1));
        // Below a folded section at the end: its heading.
        while i > 0 && self.rows[i].hidden {
            i -= 1;
        }
        i
    }

    /// The `⋯` marker after a folded heading's text on line `i`, in document
    /// coordinates.
    pub fn fold_marker(&self, i: usize) -> Option<D2D_RECT_F> {
        if !self.folds.contains(&i) {
            return None;
        }
        let row = self.rows.get(i)?;
        let Vis::Text(tb) = &row.vis else {
            return None;
        };
        let (x, y, h) = tb.caret(tb.d2s.len() as u32 - 1);
        let z = self.zoom;
        let x0 = row.x + x + 10.0 * z;
        let y0 = row.y + row.top + y + h * 0.25;
        Some(rect(x0, y0, x0 + 30.0 * z, y0 + h * 0.5))
    }

    pub fn hit(&self, lines: &[String], infos: &[LineInfo], x: f32, y: f32) -> HitResult {
        let i = self.row_at(y);
        let row = &self.rows[i];
        let line = &lines[i];
        let mut res = HitResult {
            pos: Pos::new(i, 0),
            link: None,
            link_title: String::new(),
            link_start: 0,
            checkbox: false,
            active: row.active,
        };
        match &row.vis {
            Vis::Text(tb) => {
                let (col, link) = tb.hit(x - row.x, y - row.y - row.top);
                res.pos.col = col;
                if let Some(l) = link {
                    (res.link, res.link_title, res.link_start) =
                        (Some(l.2.clone()), l.3.clone(), l.0);
                }
                if row.marks
                    && let Kind::List { task: Some(_), .. } = infos[i].kind
                {
                    let s = self.base();
                    res.checkbox = x >= row.x - s * 1.6 && x < row.x - s * 0.2;
                }
            }
            Vis::Table(t, r) => {
                let pad_x = 10.0 * self.zoom;
                let (cells, h) = (&t.rows[*r].0, t.rows[*r].1);
                let c = t
                    .col_x
                    .partition_point(|&cx| row.x + cx <= x)
                    .saturating_sub(1);
                if let Some(cell) = cells.get(c) {
                    let top = row.y + (h - cell.tb.height.get()) / 2.0;
                    let (col, link) = cell.tb.hit(x - row.x - t.col_x[c] - pad_x, y - top);
                    res.pos.col = col;
                    if let Some(l) = link {
                        (res.link, res.link_title) = (Some(l.2.clone()), l.3.clone());
                        // Hover colors are for document rows only.
                        res.link_start = u32::MAX;
                    }
                }
            }
            _ => {
                res.pos.col = if x > row.x + 40.0 { line.len() } else { 0 };
            }
        }
        res
    }

    // -----------------------------------------------------------------------
    // Painting

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        hwnd: HWND,
        lines: &[String],
        infos: &[LineInfo],
        sel: (Pos, Pos),
        cursor: Pos,
        caret_on: bool,
        scroll: f32,
        status: &Status,
        palette: Option<&PaletteView>,
        popup: Option<&PopupView>,
        link: Option<&LinkView>,
        mouse: Option<(f32, f32)>,
        sidebar: Option<&SidebarView>,
        header: &HeaderView,
        outline: Option<&OutlineView>,
        find: Option<&FindView>,
    ) {
        if self.ensure_target(hwnd).is_err() {
            return;
        }
        let rt = self.rt.clone().unwrap();
        let z = self.zoom;
        let view_h = self.view_h();
        let head = self.header_h();
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&color(self.palette()[Ink::Bg as usize])));
            rt.SetTransform(&Matrix3x2::translation(0.0, head - scroll));
            rt.PushAxisAlignedClip(
                &rect(self.inset(), scroll, self.right(), scroll + view_h),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );

            let (top, bottom) = (scroll, scroll + view_h);
            for d in &self.decor {
                match *d {
                    Decor::Block { x0, x1, y0, y1 } if y1 >= top && y0 <= bottom => {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: rect(x0, y0, x1, y1),
                            radiusX: 6.0 * z,
                            radiusY: 6.0 * z,
                        };
                        rt.FillRoundedRectangle(&rr, self.brush(Ink::CodeBg));
                    }
                    Decor::Bar { x, y0, y1, ink } if y1 >= top && y0 <= bottom => {
                        rt.FillRectangle(
                            &rect(x, y0 + 2.0, x + 3.0 * z, y1 - 2.0),
                            self.brush(ink),
                        );
                    }
                    Decor::HLine { x0, x1, y } if y >= top && y <= bottom => {
                        rt.FillRectangle(&rect(x0, y, x1, y + 1.0), self.brush(Ink::Rule));
                    }
                    _ => {}
                }
            }

            let first = self.row_at(top);
            for i in first..self.rows.len() {
                let row = &self.rows[i];
                if row.y > bottom {
                    break;
                }
                self.paint_row(&rt, i, row, &lines[i], &infos[i], sel);
            }

            if caret_on && let Some((x, y, h)) = self.caret_rect(cursor) {
                let h = h.max(self.base());
                // Beside an image the caret is bold, so the image reads as one unit.
                let w = if self.is_image(cursor.line) { 3.0 } else { 1.6 };
                rt.FillRectangle(
                    &rect(x, y, x + w * z.max(1.0), y + h),
                    self.brush(Ink::Caret),
                );
            }
            if let Some((x, y, h)) = self.drop_caret.and_then(|p| self.caret_rect(p)) {
                let h = h.max(self.base());
                rt.FillRectangle(
                    &rect(x - 0.5 * z, y, x + 2.0 * z.max(1.0), y + h),
                    self.brush(Ink::Accent),
                );
            }
            if let Some(m) = mouse {
                self.paint_table_ui(&rt, (m.0, m.1 - head + scroll));
            }
            rt.PopAxisAlignedClip();
            rt.SetTransform(&Matrix3x2::identity());

            // Scrollbar.
            let content = self.total_h + view_h * 0.5;
            if content > view_h + 1.0 {
                let th = (view_h * view_h / content).max(30.0);
                let ty = head + scroll / self.max_scroll().max(1.0) * (view_h - th);
                let r = self.right();
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect(r - 8.0, ty + 2.0, r - 3.0, ty + th - 2.0),
                    radiusX: 2.5,
                    radiusY: 2.5,
                };
                rt.FillRoundedRectangle(&rr, self.brush(Ink::Scrollbar));
            }

            self.fields.get_mut().clear();
            self.paint_header(&rt, header);
            if let Some(sb) = sidebar {
                self.paint_sidebar(&rt, sb);
            }
            if let Some(o) = outline {
                self.paint_outline(&rt, o);
            }
            self.paint_status(&rt, status);
            if let Some(f) = find {
                self.paint_find(&rt, f);
            }
            self.popup_geom = None;
            if let Some(p) = popup {
                self.paint_popup(&rt, p, scroll);
            }
            self.link_geom = None;
            if let Some(l) = link {
                self.paint_link(&rt, l, scroll);
            }
            if let Some((x, y, text)) = self.tooltip.clone() {
                self.paint_tooltip(&rt, x, y, &text);
            }
            self.palette_geom = None;
            if let Some(p) = palette {
                self.paint_palette(&rt, p);
            }

            let drawn = rt.EndDraw(None, None);
            #[cfg(test)]
            {
                self.draw_error = drawn.as_ref().err().map(|e| e.code());
            }
            if let Err(e) = drawn
                && e.code() == D2DERR_RECREATE_TARGET
            {
                self.rt = None;
                self.brushes.clear();
            }
        }
    }

    /// A wavy red underline from `x0` to `x1` at `y`.
    fn squiggle(&self, rt: &ID2D1HwndRenderTarget, x0: f32, x1: f32, y: f32) {
        let (step, amp) = (2.0 * self.zoom, 1.2 * self.zoom);
        let mut x = x0;
        let mut up = true;
        while x < x1 {
            let nx = (x + step).min(x1);
            let (y0, y1) = if up {
                (y + amp, y - amp)
            } else {
                (y - amp, y + amp)
            };
            unsafe {
                rt.DrawLine(
                    v2(x, y0),
                    v2(nx, y1),
                    self.brush(Ink::Danger),
                    self.zoom,
                    None,
                );
            }
            x = nx;
            up = !up;
        }
    }

    /// An unordered list item's bullet centered at (cx, cy); its shape follows the
    /// nesting level.
    unsafe fn bullet(&self, rt: &ID2D1HwndRenderTarget, cx: f32, cy: f32, level: u8, ink: Ink) {
        let (z, base) = (self.zoom, self.base());
        let brush = self.brush(ink);
        let r = base * 0.17;
        let e = D2D1_ELLIPSE {
            point: v2(cx, cy),
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            if self.opts.dash_bullets {
                let half = base * 0.22;
                rt.FillRectangle(
                    &rect(cx - half, cy - 0.7 * z, cx + half, cy + 0.7 * z),
                    brush,
                );
                return;
            }
            match level % 3 {
                0 => rt.FillEllipse(&e, brush),
                1 => rt.DrawEllipse(&e, brush, 1.2 * z, None),
                _ => rt.FillRectangle(&rect(cx - r, cy - r, cx + r, cy + r), brush),
            }
        }
    }

    unsafe fn paint_row(
        &self,
        rt: &ID2D1HwndRenderTarget,
        i: usize,
        row: &Row,
        line: &str,
        info: &LineInfo,
        sel: (Pos, Pos),
    ) {
        let z = self.zoom;
        let base = self.base();
        unsafe {
            match &row.vis {
                Vis::Text(tb) => {
                    let (ox, oy) = (row.x, row.y + row.top);
                    // The selected find match is drawn as a match instead.
                    let on_match = self
                        .find_current
                        .as_ref()
                        .is_some_and(|(l, r)| sel == (Pos::new(*l, r.start), Pos::new(*l, r.end)));
                    // Selection.
                    if sel.0 != sel.1 && i >= sel.0.line && i <= sel.1.line && !on_match {
                        let a = if i == sel.0.line { sel.0.col } else { 0 };
                        let b = if i == sel.1.line {
                            sel.1.col
                        } else {
                            line.len()
                        };
                        let (a16, b16) = (tb.s2d(a), tb.s2d(b));
                        if b16 > a16 {
                            for m in tb.rects(a16, b16) {
                                rt.FillRectangle(
                                    &rect(
                                        ox + m.left,
                                        oy + m.top,
                                        ox + m.left + m.width,
                                        oy + m.top + m.height,
                                    ),
                                    self.brush(Ink::Selection),
                                );
                            }
                        }
                        if i < sel.1.line {
                            let (x, y, h) = tb.caret(b16);
                            rt.FillRectangle(
                                &rect(ox + x, oy + y, ox + x + 6.0 * z, oy + y + h),
                                self.brush(Ink::Selection),
                            );
                        }
                    }
                    for &(a, b, ink) in &tb.bgs {
                        let (ink, pad, radius) = match ink {
                            Ink::CommandBg if self.hover_link == Some((i, a)) => {
                                (Ink::CommandHover, 0.25 * base, 4.0 * z)
                            }
                            Ink::CommandBg => (ink, 0.25 * base, 4.0 * z),
                            _ => (ink, 2.0 * z, 3.0 * z),
                        };
                        for m in tb.rects(a, b) {
                            let rr = D2D1_ROUNDED_RECT {
                                rect: rect(
                                    ox + m.left - pad,
                                    oy + m.top + 1.0,
                                    ox + m.left + m.width + pad,
                                    oy + m.top + m.height - 1.0,
                                ),
                                radiusX: radius,
                                radiusY: radius,
                            };
                            rt.FillRoundedRectangle(&rr, self.brush(ink));
                        }
                    }
                    self.paint_find_hits(rt, i, tb, ox, oy);
                    rt.DrawTextLayout(
                        v2(ox, oy),
                        &tb.layout,
                        self.brush(tb.ink),
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                    if let Some(p) = &tb.pre {
                        rt.DrawTextLayout(
                            v2(ox - p.width, oy + p.dy),
                            &p.layout,
                            self.brush(Ink::Dim),
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                    if let Some(b) = tb.bullet {
                        let (x0, x1) = (tb.caret(b).0, tb.caret(b + 1).0);
                        let cy = oy + tb.baseline - base * 0.3;
                        self.bullet(rt, ox + (x0 + x1) / 2.0, cy, info.level, Ink::Dim);
                    }
                    if let Some(m) = self.fold_marker(i) {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: m,
                            radiusX: 4.0 * z,
                            radiusY: 4.0 * z,
                        };
                        rt.FillRoundedRectangle(&rr, self.brush(Ink::InlineCodeBg));
                        let cy = (m.top + m.bottom) / 2.0;
                        for k in 0..3 {
                            let e = D2D1_ELLIPSE {
                                point: v2(m.left + (8.0 + 7.0 * k as f32) * z, cy),
                                radiusX: 1.6 * z,
                                radiusY: 1.6 * z,
                            };
                            rt.FillEllipse(&e, self.brush(Ink::Dim));
                        }
                    }
                    for r in self.spelling.get(&i).into_iter().flatten() {
                        let (a, b) = (tb.s2d(r.start), tb.s2d(r.end));
                        if b > a {
                            for m in tb.rects(a, b) {
                                let y = oy + m.top + m.height - 1.5 * z;
                                self.squiggle(rt, ox + m.left, ox + m.left + m.width, y);
                            }
                        }
                    }

                    if row.marks
                        && let Kind::List { ordered, task } = info.kind
                    {
                        let cy = oy + tb.baseline - base * 0.3;
                        match (task, ordered) {
                            (Some(done), _) => {
                                let s = base * 0.85;
                                let cx = ox - base * 0.85;
                                let r =
                                    rect(cx - s / 2.0, cy - s / 2.0, cx + s / 2.0, cy + s / 2.0);
                                let rr = D2D1_ROUNDED_RECT {
                                    rect: r,
                                    radiusX: 3.0 * z,
                                    radiusY: 3.0 * z,
                                };
                                if done {
                                    rt.FillRoundedRectangle(&rr, self.brush(Ink::Accent));
                                    let b = self.brush(Ink::Bg);
                                    rt.DrawLine(
                                        v2(r.left + s * 0.22, cy + s * 0.02),
                                        v2(r.left + s * 0.42, cy + s * 0.22),
                                        b,
                                        2.0 * z,
                                        None,
                                    );
                                    rt.DrawLine(
                                        v2(r.left + s * 0.42, cy + s * 0.22),
                                        v2(r.left + s * 0.78, cy - s * 0.2),
                                        b,
                                        2.0 * z,
                                        None,
                                    );
                                } else {
                                    rt.DrawRoundedRectangle(
                                        &rr,
                                        self.brush(Ink::Dim),
                                        1.5 * z,
                                        None,
                                    );
                                }
                            }
                            (None, true) => {
                                if let Some((l, w)) = &tb.marker {
                                    rt.DrawTextLayout(
                                        v2(ox - 6.0 * z - w, oy),
                                        l,
                                        self.brush(Ink::Text),
                                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                                    );
                                }
                            }
                            (None, false) => {
                                self.bullet(rt, ox - base * 0.75, cy, info.level, Ink::Text)
                            }
                        }
                    }
                }
                Vis::Rule => {
                    let y = row.y + row.h / 2.0;
                    rt.FillRectangle(
                        &rect(row.x, y, self.x0 + self.cw, y + 1.0),
                        self.brush(Ink::Rule),
                    );
                }
                Vis::Table(t, r) => {
                    let (cells, h) = (&t.rows[*r].0, t.rows[*r].1);
                    if h <= 0.0 {
                        return;
                    }
                    let pad_x = 10.0 * z;
                    let border = self.brush(Ink::Rule);
                    let total_w: f32 = t.col_w.iter().sum();
                    // While editing this table, the cell with the caret is outlined and
                    // a selection inside it is highlighted.
                    let active_cell =
                        (row.grid && sel.0.line == i).then(|| t.cell_at_col(*r, sel.0.col));
                    if *r == 0 {
                        rt.FillRectangle(
                            &rect(row.x, row.y, row.x + total_w, row.y + h),
                            self.brush(Ink::TableHeader),
                        );
                    }
                    let picked = self
                        .cell_sel
                        .filter(|s| row.grid && (s.0..=s.1).contains(&i))
                        .map(|s| s.2);
                    for (c, cell) in cells.iter().enumerate() {
                        let cx = row.x + t.col_x[c];
                        if picked == Some(c) {
                            rt.FillRectangle(
                                &rect(cx, row.y, cx + t.col_w[c], row.y + h),
                                self.brush(Ink::Selection),
                            );
                        }
                        rt.DrawRectangle(
                            &rect(
                                cx + 0.5,
                                row.y + 0.5,
                                cx + t.col_w[c] - 0.5,
                                row.y + h - 0.5,
                            ),
                            border,
                            1.0,
                            None,
                        );
                        // Center vertically: cells of only code have a shorter line.
                        let (ox, oy) = (cx + pad_x, row.y + (h - cell.tb.height.get()) / 2.0);
                        if active_cell == Some(c) && sel.0 != sel.1 && sel.1.line == i {
                            let (a, b) = (cell.tb.s2d(sel.0.col), cell.tb.s2d(sel.1.col));
                            for m in cell.tb.rects(a, b.max(a)) {
                                rt.FillRectangle(
                                    &rect(
                                        ox + m.left,
                                        oy + m.top,
                                        ox + m.left + m.width,
                                        oy + m.top + m.height,
                                    ),
                                    self.brush(Ink::Selection),
                                );
                            }
                        }
                        for &(a, b, ink) in &cell.tb.bgs {
                            for m in cell.tb.rects(a, b) {
                                rt.FillRectangle(
                                    &rect(
                                        ox + m.left - 2.0,
                                        oy + m.top + 1.0,
                                        ox + m.left + m.width + 2.0,
                                        oy + m.top + m.height - 1.0,
                                    ),
                                    self.brush(ink),
                                );
                            }
                        }
                        self.paint_find_hits(rt, i, &cell.tb, ox, oy);
                        rt.DrawTextLayout(
                            v2(ox, oy),
                            &cell.tb.layout,
                            self.brush(cell.tb.ink),
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                    }
                    if let Some(c) = active_cell.filter(|&c| c < t.col_x.len()) {
                        let cx = row.x + t.col_x[c];
                        rt.DrawRectangle(
                            &rect(
                                cx + 1.0,
                                row.y + 1.0,
                                cx + t.col_w[c] - 1.0,
                                row.y + h - 1.0,
                            ),
                            self.brush(Ink::Accent),
                            1.5 * z.max(1.0),
                            None,
                        );
                    }
                }
                Vis::Image(img, w, h) => {
                    let r = rect(row.x, row.y + row.top, row.x + w, row.y + row.top + h);
                    rt.DrawBitmap(
                        &img.bmp,
                        Some(&r),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                    // A selection covering the whole image tints it.
                    if sel.0 != sel.1 && sel.0 <= Pos::new(i, 0) && sel.1 >= Pos::new(i, line.len())
                    {
                        let b = self.brush(Ink::Selection);
                        b.SetOpacity(0.5);
                        rt.FillRectangle(&r, b);
                        b.SetOpacity(1.0);
                        rt.DrawRectangle(&r, self.brush(Ink::Accent), 2.0 * z, None);
                    }
                }
                Vis::None => {}
            }
        }
    }

    /// Highlights the find matches on line `i` in `tb` (a line, or a table cell
    /// whose layout maps to the same line), drawn at (ox, oy).
    fn paint_find_hits(
        &self,
        rt: &ID2D1HwndRenderTarget,
        i: usize,
        tb: &TextBox,
        ox: f32,
        oy: f32,
    ) {
        let Some(hits) = self.find_hits.get(&i) else {
            return;
        };
        for r in hits {
            let (a, b) = (tb.s2d(r.start), tb.s2d(r.end));
            if b <= a {
                continue;
            }
            let current = self.find_current.as_ref() == Some(&(i, r.clone()));
            let ink = if current {
                Ink::FindCurrent
            } else {
                Ink::FindMatch
            };
            for m in tb.rects(a, b) {
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect(
                        ox + m.left,
                        oy + m.top,
                        ox + m.left + m.width,
                        oy + m.top + m.height,
                    ),
                    radiusX: 2.0,
                    radiusY: 2.0,
                };
                unsafe { rt.FillRoundedRectangle(&rr, self.brush(ink)) };
            }
        }
    }

    /// The find widget: the query (and replacement) fields, the match count and
    /// the buttons, like VS Code's.
    unsafe fn paint_find(&mut self, rt: &ID2D1HwndRenderTarget, f: &FindView) {
        let k = self.ui();
        let ui = self.format(Family::Ui, 13.0, 400);
        let small = self.format(Family::Ui, 12.0, 400);
        let replace = f.replace.is_some();
        let line = |a: (f32, f32), b: (f32, f32), ink: Ink| unsafe {
            rt.DrawLine(v2(a.0, a.1), v2(b.0, b.1), self.brush(ink), 1.3 * k, None);
        };
        for (part, r) in self.find_rects(replace) {
            let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
            let icon = Ink::StatusText;
            unsafe {
                match part {
                    // Hangs from the top edge, so no shadow above it.
                    FindPart::Panel => self.paint_frame(rt, r, 6.0, 3, 2.0, true),
                    FindPart::Toggle => {
                        let d = 3.5 * k;
                        if replace {
                            line((cx - d, cy - d / 2.0), (cx, cy + d / 2.0), icon);
                            line((cx, cy + d / 2.0), (cx + d, cy - d / 2.0), icon);
                        } else {
                            line((cx - d / 2.0, cy - d), (cx + d / 2.0, cy), icon);
                            line((cx + d / 2.0, cy), (cx - d / 2.0, cy + d), icon);
                        }
                    }
                    FindPart::Find | FindPart::Replace => {
                        let in_replace = part == FindPart::Replace;
                        let (id, field, empty) = match f.replace {
                            Some(field) if in_replace => (FieldId::Replace, field, "Replace"),
                            _ => (FieldId::Find, f.find, "Find"),
                        };
                        self.paint_field(rt, id, r, field, empty, &ui);
                    }
                    FindPart::Count => {
                        let ink = if f.no_match {
                            Ink::Danger
                        } else {
                            Ink::StatusText
                        };
                        if let Some(l) =
                            self.panel_text(f.count, &small, r.right - r.left, r.bottom - r.top)
                        {
                            rt.DrawTextLayout(
                                v2(r.left, r.top),
                                &l,
                                self.brush(ink),
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                            );
                        }
                    }
                    FindPart::Prev | FindPart::Next => {
                        let (d, s) = (4.0 * k, if part == FindPart::Prev { -1.0 } else { 1.0 });
                        line((cx, cy - 5.0 * k * s), (cx, cy + 5.0 * k * s), icon);
                        line(
                            (cx - d, cy + (5.0 * k - d) * s),
                            (cx, cy + 5.0 * k * s),
                            icon,
                        );
                        line(
                            (cx + d, cy + (5.0 * k - d) * s),
                            (cx, cy + 5.0 * k * s),
                            icon,
                        );
                    }
                    FindPart::Close => {
                        let d = 4.0 * k;
                        line((cx - d, cy - d), (cx + d, cy + d), icon);
                        line((cx - d, cy + d), (cx + d, cy - d), icon);
                    }
                    FindPart::ReplaceOne | FindPart::ReplaceAll => {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: 3.0,
                            radiusY: 3.0,
                        };
                        rt.FillRoundedRectangle(&rr, self.brush(Ink::TableHeader));
                        rt.DrawRoundedRectangle(&rr, self.brush(Ink::Rule), 1.0, None);
                        let label = if part == FindPart::ReplaceOne {
                            "Replace"
                        } else {
                            "All"
                        };
                        if let Some(l) =
                            self.panel_text(label, &small, r.right - r.left, r.bottom - r.top)
                        {
                            let _ = l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                            rt.DrawTextLayout(
                                v2(r.left, r.top),
                                &l,
                                self.brush(Ink::Text),
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                            );
                        }
                    }
                }
            }
        }
    }

    /// A boxed text field in `r`, outlined while it has the keyboard, showing
    /// `empty` (dimmed) when it has no text.
    unsafe fn paint_field(
        &self,
        rt: &ID2D1HwndRenderTarget,
        id: FieldId,
        r: D2D_RECT_F,
        f: FieldView,
        empty: &str,
        format: &IDWriteTextFormat,
    ) {
        let rr = D2D1_ROUNDED_RECT {
            rect: r,
            radiusX: 3.0,
            radiusY: 3.0,
        };
        let border = if f.focused { Ink::Accent } else { Ink::Rule };
        unsafe {
            rt.FillRoundedRectangle(&rr, self.brush(Ink::Bg));
            rt.DrawRoundedRectangle(&rr, self.brush(border), 1.0, None);
            self.paint_input(rt, id, r, 6.0 * self.ui(), f, empty, format);
        }
    }

    /// The text, selection and caret of field `id` in `r`, inset by `pad` at the
    /// sides and scrolled to keep the caret in view.
    #[allow(clippy::too_many_arguments)]
    unsafe fn paint_input(
        &self,
        rt: &ID2D1HwndRenderTarget,
        id: FieldId,
        r: D2D_RECT_F,
        pad: f32,
        f: FieldView,
        empty: &str,
        format: &IDWriteTextFormat,
    ) {
        const CARET_W: f32 = 1.5;
        let text = f.field.text();
        let (shown, ink) = if text.is_empty() {
            (empty, Ink::Dim)
        } else {
            (text, Ink::Text)
        };
        let wide: Vec<u16> = shown.encode_utf16().collect();
        let w = (r.right - r.left - 2.0 * pad).max(1.0);
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&wide, format, w, r.bottom - r.top) else {
                return;
            };
            let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let at = |byte: usize| text[..byte].encode_utf16().count() as u32;
            let (cx, cy, ch) = layout_caret(&l, at(f.field.caret()));
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            let end = if text.is_empty() {
                0.0
            } else {
                m.widthIncludingTrailingWhitespace
            };
            let room = (w - CARET_W).max(0.0);
            let scroll = f
                .field
                .scroll
                .get()
                .clamp((cx - room).max(0.0), cx.max(0.0));
            let scroll = scroll.min((end - room).max(0.0));
            f.field.scroll.set(scroll);

            let x = r.left + pad - scroll;
            let clip = rect(r.left + pad - 1.0, r.top, r.right - pad + 1.0, r.bottom);
            rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            let sel = f.field.selection();
            if f.focused && !sel.is_empty() {
                for m in range_rects(&l, at(sel.start), at(sel.end)) {
                    let (a, b) = (x + m.left, r.top + m.top);
                    rt.FillRectangle(
                        &rect(a, b, a + m.width, b + m.height),
                        self.brush(Ink::Selection),
                    );
                }
            }
            rt.DrawTextLayout(
                v2(x, r.top),
                &l,
                self.brush(ink),
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
            if f.caret {
                let (a, b) = (x + cx, r.top + cy);
                rt.FillRectangle(&rect(a, b, a + CARET_W, b + ch), self.brush(Ink::Caret));
            }
            rt.PopAxisAlignedClip();
            if f.focused {
                self.field_caret.set((x + cx, r.top + cy));
            }
            self.fields.borrow_mut().push(PaintedField {
                id,
                rect: r,
                x,
                layout: l,
            });
        }
    }

    /// The text field at window point (x, y), if any.
    pub fn field_at(&self, x: f32, y: f32) -> Option<FieldId> {
        self.fields
            .borrow()
            .iter()
            .rev()
            .find(|f| {
                let r = &f.rect;
                x >= r.left && x < r.right && y >= r.top && y < r.bottom
            })
            .map(|f| f.id)
    }

    /// The UTF-16 index in field `id`'s text nearest to window x.
    pub fn field_hit(&self, id: FieldId, x: f32) -> Option<u32> {
        let fields = self.fields.borrow();
        let f = fields.iter().rev().find(|f| f.id == id)?;
        Some(layout_hit(&f.layout, x - f.x, (f.rect.bottom - f.rect.top) / 2.0).0)
    }

    /// Top-left (window coordinates) of a `w` x `h` panel hung below the caret
    /// line at `at`, or above it when it would not fit.
    fn below_line(&self, at: Pos, w: f32, h: f32, scroll: f32) -> Option<(f32, f32)> {
        let (cx, cy, ch) = self.caret_rect(at)?;
        let (head, view_h) = (self.header_h(), self.view_h());
        let (cy, ch) = (cy - scroll + head, ch.max(self.base()));
        let top = if cy + ch + 4.0 + h <= head + view_h || cy - 4.0 - h < head {
            cy + ch + 4.0
        } else {
            cy - 4.0 - h
        };
        let left = (cx - 12.0).clamp(8.0, (self.w - w - 8.0).max(8.0));
        Some((left, top))
    }

    /// A floating panel framed in the chosen popup style.
    unsafe fn paint_panel(&self, rt: &ID2D1HwndRenderTarget, r: D2D_RECT_F) {
        unsafe { self.paint_frame(rt, r, 6.0, 3, 2.0, false) }
    }

    /// A popup's background and frame. The shadow style draws `layers` soft
    /// rings dropped by `drop`; `flush_top` keeps them off the top edge.
    unsafe fn paint_frame(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: D2D_RECT_F,
        radius: f32,
        layers: u32,
        drop: f32,
        flush_top: bool,
    ) {
        let (border, width) = match self.popup_style {
            PopupStyle::Shadow | PopupStyle::Border => (Ink::Rule, 1.0),
            PopupStyle::BoldBorder => (Ink::Dim, 2.0),
            PopupStyle::AccentBorder => (Ink::Accent, 1.0),
        };
        unsafe {
            if self.popup_style == PopupStyle::Shadow {
                for k in 1..=layers {
                    let o = k as f32 * 1.5;
                    let top = if flush_top { r.top } else { r.top - o + drop };
                    let rr = D2D1_ROUNDED_RECT {
                        rect: rect(r.left - o, top, r.right + o, r.bottom + o + drop),
                        radiusX: radius + o,
                        radiusY: radius + o,
                    };
                    rt.FillRoundedRectangle(&rr, self.brush(Ink::Shadow));
                }
            }
            let panel = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            };
            rt.FillRoundedRectangle(&panel, self.brush(Ink::PaletteBg));
            rt.DrawRoundedRectangle(&panel, self.brush(border), width, None);
        }
    }

    /// The link editor: a "Text" and a "URL" field.
    unsafe fn paint_link(&mut self, rt: &ID2D1HwndRenderTarget, l: &LinkView, scroll: f32) {
        let k = self.ui();
        let (pw, row_h, pad, label_w) = (420.0 * k, FIND_ROW_H * k, 6.0 * k, 44.0 * k);
        let pw = pw.min(self.w - 16.0);
        let ph = 2.0 * row_h + 2.0 * pad;
        let Some((left, top)) = self.below_line(l.at, pw, ph, scroll) else {
            return;
        };
        let panel = rect(left, top, left + pw, top + ph);
        let field = |row: f32| {
            let y = top + pad + row * row_h;
            rect(
                left + pad + label_w,
                y + 3.0 * k,
                left + pw - pad,
                y + row_h - 3.0 * k,
            )
        };
        let geom = LinkGeom {
            panel,
            text: field(0.0),
            url: field(1.0),
        };
        self.link_geom = Some(geom);
        let ui = self.format(Family::Ui, 13.0, 400);
        let small = self.format(Family::Ui, 12.0, 400);
        unsafe {
            self.paint_panel(rt, panel);
            for (row, label) in ["Text", "URL"].into_iter().enumerate() {
                let y = top + pad + row as f32 * row_h;
                if let Some(t) = self.panel_text(label, &small, label_w - 6.0 * k, row_h) {
                    rt.DrawTextLayout(
                        v2(left + pad + 4.0 * k, y),
                        &t,
                        self.brush(Ink::StatusText),
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
            self.paint_field(rt, FieldId::LinkText, geom.text, l.text, "Link text", &ui);
            self.paint_field(
                rt,
                FieldId::LinkUrl,
                geom.url,
                l.url,
                "URL, or [[note]]",
                &ui,
            );
        }
    }

    fn preview_format(&mut self, family: &str, size: f32) -> IDWriteTextFormat {
        if let Some(f) = self.preview_formats.get(family) {
            return f.clone();
        }
        let size = size * self.ui();
        let f = unsafe {
            self.dw.CreateTextFormat(
                &HSTRING::from(family),
                self.collection_for(family),
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )
        };
        let f = f.unwrap_or_else(|_| self.format(Family::Ui, size / self.ui(), 400));
        self.preview_formats.insert(family.to_string(), f.clone());
        f
    }

    /// Draws a menu below the caret line at `p.at`, or above it when it would not fit.
    unsafe fn paint_popup(&mut self, rt: &ID2D1HwndRenderTarget, p: &PopupView, scroll: f32) {
        let k = self.ui();
        let (pw, hint_w) = if p.wide {
            (360.0, 140.0)
        } else {
            (240.0, 80.0)
        };
        let (pw, item_h, pad, hint_w) = (pw * k, 30.0 * k, 4.0 * k, hint_w * k);
        let ph = p.items.len() as f32 * item_h + 2.0 * pad;
        let Some((left, top)) = self.below_line(p.at, pw, ph, scroll) else {
            return;
        };
        let (right, bottom) = (left + pw, top + ph);
        self.popup_geom = Some(PaletteGeom {
            left,
            top,
            right,
            bottom,
            items_top: top + pad,
            item_h,
        });
        let label_f = self.format(Family::Ui, 14.0, 400);
        // Folders for the note menu; Markdown syntax for the `/` menu.
        let hint_f = if p.wide {
            self.format(Family::Ui, 12.5, 400)
        } else {
            self.format(Family::Mono, 12.5 * k, 400)
        };
        unsafe {
            self.paint_panel(rt, rect(left, top, right, bottom));
            let mut y = top + pad;
            for (i, item) in p.items.iter().enumerate() {
                if i == p.selected || p.hover == Some(i) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: rect(left + pad, y, right - pad, y + item_h),
                        radiusX: 4.0,
                        radiusY: 4.0,
                    };
                    let ink = if i == p.selected {
                        Ink::PaletteSel
                    } else {
                        Ink::TableHeader
                    };
                    rt.FillRoundedRectangle(&rr, self.brush(ink));
                }
                let wide: Vec<u16> = item.label.encode_utf16().collect();
                if let Ok(l) =
                    self.dw
                        .CreateTextLayout(&wide, &label_f, pw - hint_w - 10.0 * k, item_h)
                {
                    let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    self.trim(&l);
                    for &b in item.matches {
                        let Some(ch) = item.label[b..].chars().next() else {
                            continue;
                        };
                        let at = item.label[..b].encode_utf16().count() as u32;
                        let r = range(at, at + ch.len_utf16() as u32);
                        let _ = l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r);
                        let _ = l.SetDrawingEffect(self.brush(Ink::Accent), r);
                    }
                    rt.DrawTextLayout(
                        v2(left + 14.0 * k, y),
                        &l,
                        self.brush(Ink::Text),
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                let wide: Vec<u16> = item.detail.encode_utf16().collect();
                if let Ok(l) = self.dw.CreateTextLayout(&wide, &hint_f, hint_w, item_h) {
                    let _ = l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                    let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    self.trim(&l);
                    rt.DrawTextLayout(
                        v2(right - 14.0 * k - hint_w, y),
                        &l,
                        self.brush(Ink::Dim),
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                y += item_h;
            }
        }
    }

    /// Draws the command palette near the top of the window, or docked across the
    /// top of the editor area.
    unsafe fn paint_palette(&mut self, rt: &ID2D1HwndRenderTarget, p: &PaletteView) {
        let k = self.ui();
        let (input_h, item_h, pad) = self.palette_metrics();
        let (left, right, top, bottom) = if p.docked {
            (self.inset(), self.right(), 0.0, self.search_h())
        } else {
            let pw = (self.w - 48.0).clamp(240.0, 600.0 * k);
            let left = ((self.w - pw) / 2.0).floor();
            let top = self.palette_top();
            let rows = p.items.len().max(1);
            let bottom = top + input_h + pad + rows as f32 * item_h + pad;
            (left, left + pw, top, bottom)
        };
        let pw = right - left;
        self.palette_geom = Some(PaletteGeom {
            left,
            top,
            right,
            bottom,
            items_top: top + input_h + pad,
            item_h,
        });
        let ui = self.format(Family::Ui, 15.0, 400);
        let small = self.format(Family::Ui, 12.5, 400);
        let tx = left + 16.0 * k;
        let tw = pw - 32.0 * k;
        unsafe {
            if p.docked {
                rt.FillRectangle(&rect(left, top, right, bottom), self.brush(Ink::PaletteBg));
                rt.FillRectangle(
                    &rect(left, bottom - 1.0, right, bottom),
                    self.brush(Ink::Rule),
                );
            }
            if !p.docked {
                self.paint_frame(rt, rect(left, top, right, bottom), 8.0, 4, 3.0, false);
            }

            let row = rect(left, top, right, top + input_h);
            self.paint_input(
                rt,
                FieldId::Palette,
                row,
                16.0 * k,
                p.query,
                p.placeholder,
                &ui,
            );
            rt.FillRectangle(
                &rect(left + 1.0, top + input_h, right - 1.0, top + input_h + 1.0),
                self.brush(Ink::Rule),
            );

            let mut y = top + input_h + pad;
            if p.items.is_empty() {
                let wide: Vec<u16> = p.empty.encode_utf16().collect();
                if let Ok(l) = self.dw.CreateTextLayout(&wide, &small, tw, item_h) {
                    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    rt.DrawTextLayout(
                        v2(tx, y),
                        &l,
                        self.brush(Ink::Dim),
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
            for (i, item) in p.items.iter().enumerate() {
                if p.selected == Some(i) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: rect(left + pad, y, right - pad, y + item_h),
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    rt.FillRoundedRectangle(&rr, self.brush(Ink::PaletteSel));
                } else if p.hover == Some(i) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: rect(left + pad, y, right - pad, y + item_h),
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    rt.FillRoundedRectangle(&rr, self.brush(Ink::TableHeader));
                }
                let detail_w = if item.detail.is_empty() {
                    0.0
                } else {
                    (if p.docked { 320.0 } else { 170.0 } * k).min(tw * 0.4)
                };
                if !item.detail.is_empty() {
                    let wide: Vec<u16> = item.detail.encode_utf16().collect();
                    if let Ok(l) = self.dw.CreateTextLayout(&wide, &small, detail_w, item_h) {
                        let _ = l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                        let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                        let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                        // Clip a long detail instead of running over the label.
                        self.trim(&l);
                        rt.DrawTextLayout(
                            v2(right - 16.0 * k - detail_w, y),
                            &l,
                            self.brush(Ink::Dim),
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                }
                let f = match item.font {
                    Some(name) => self.preview_format(name, 15.0),
                    None => ui.clone(),
                };
                let wide: Vec<u16> = item.label.encode_utf16().collect();
                if let Ok(l) = self
                    .dw
                    .CreateTextLayout(&wide, &f, tw - detail_w - 8.0 * k, item_h)
                {
                    let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    self.trim(&l);
                    for &b in item.matches {
                        let Some(ch) = item.label[b..].chars().next() else {
                            continue;
                        };
                        let at = item.label[..b].encode_utf16().count() as u32;
                        let r = range(at, at + ch.len_utf16() as u32);
                        let _ = l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r);
                        let _ = l.SetDrawingEffect(self.brush(Ink::Accent), r);
                    }
                    rt.DrawTextLayout(
                        v2(tx, y),
                        &l,
                        self.brush(Ink::Text),
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
                y += item_h;
            }
            let (first, total) = p.scrolled;
            let y = top + input_h + pad;
            let track = p.items.len() as f32 * item_h;
            let (all, at) = (total as f32 * item_h, first as f32 * item_h);
            self.paint_thumb(rt, right, y, track, all, at);
        }
    }

    /// Draws the explorer: a header with the folder name, then the visible tree rows.
    unsafe fn paint_sidebar(&mut self, rt: &ID2D1HwndRenderTarget, sb: &SidebarView) {
        let k = self.ui();
        let (w, bottom) = (self.sidebar_w(), self.h - self.status_h());
        let (header_h, row_h) = (self.sidebar_header_h(), self.sidebar_row_h());
        let title_f = self.format(Family::Ui, 11.5, 600);
        let row_f = self.format(Family::Ui, 13.0, 400);
        let current_f = self.format(Family::Ui, 13.0, 600);
        unsafe {
            rt.FillRectangle(&rect(0.0, 0.0, w, bottom), self.brush(Ink::StatusBg));
            rt.FillRectangle(&rect(w - 1.0, 0.0, w, bottom), self.brush(Ink::Rule));
            self.paint_sidebar_buttons(rt, sb);
            let title: Vec<u16> = sb.title.to_uppercase().encode_utf16().collect();
            let title_w = SidebarButton::NewFile.x(w, k) - 18.0 * k;
            if let Ok(l) = self
                .dw
                .CreateTextLayout(&title, &title_f, title_w, header_h)
            {
                let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                self.trim(&l);
                rt.DrawTextLayout(
                    v2(14.0 * k, 0.0),
                    &l,
                    self.brush(Ink::StatusText),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            if sb.drop_root {
                rt.DrawRectangle(
                    &rect(1.0, 1.0, w - 2.0, bottom - 1.0),
                    self.brush(Ink::Accent),
                    1.5,
                    None,
                );
            }
            rt.PushAxisAlignedClip(
                &rect(0.0, header_h, w - 1.0, bottom),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            for (i, row) in sb.rows.iter().enumerate() {
                let y = header_h + i as f32 * row_h - sb.scroll;
                if y + row_h < header_h || y > bottom {
                    continue;
                }
                let r = rect(0.0, y, w - 1.0, y + row_h);
                if sb.selected == Some(i) {
                    let ink = if sb.focused {
                        Ink::PaletteSel
                    } else {
                        Ink::TableHeader
                    };
                    rt.FillRectangle(&r, self.brush(ink));
                } else if sb.hover == Some(i) {
                    rt.FillRectangle(&r, self.brush(Ink::TableHeader));
                }
                if sb.drop == Some(i) {
                    rt.DrawRectangle(
                        &rect(1.0, y + 0.5, w - 2.0, y + row_h - 0.5),
                        self.brush(Ink::Accent),
                        1.5,
                        None,
                    );
                }
                let x = (10.0 + row.depth as f32 * SIDEBAR_INDENT) * k;
                if row.is_dir {
                    // Chevron: pointing right when collapsed, down when expanded.
                    let (cx, cy, s) = (x + 4.0 * k, y + row_h / 2.0, 3.5 * k);
                    let b = self.brush(Ink::StatusText);
                    if row.expanded {
                        rt.DrawLine(v2(cx - s, cy - s / 2.0), v2(cx, cy + s / 2.0), b, 1.4, None);
                        rt.DrawLine(v2(cx, cy + s / 2.0), v2(cx + s, cy - s / 2.0), b, 1.4, None);
                    } else {
                        rt.DrawLine(v2(cx - s / 2.0, cy - s), v2(cx + s / 2.0, cy), b, 1.4, None);
                        rt.DrawLine(v2(cx + s / 2.0, cy), v2(cx - s / 2.0, cy + s), b, 1.4, None);
                    }
                }
                let name: Vec<u16> = row.name.encode_utf16().collect();
                let f = if row.current { &current_f } else { &row_f };
                let tx = x + 14.0 * k;
                if let Ok(l) = self
                    .dw
                    .CreateTextLayout(&name, f, (w - tx - 8.0).max(10.0), row_h)
                {
                    let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    self.trim(&l);
                    let ink = if row.cut {
                        Ink::Dim
                    } else if row.current {
                        Ink::Accent
                    } else {
                        Ink::Text
                    };
                    rt.DrawTextLayout(
                        v2(tx, y),
                        &l,
                        self.brush(ink),
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            }
            rt.PopAxisAlignedClip();
            let all = sb.rows.len() as f32 * row_h;
            self.paint_thumb(rt, w, header_h, bottom - header_h, all, sb.scroll);
        }
    }

    /// Ends text that does not fit its layout with an ellipsis.
    fn trim(&self, l: &IDWriteTextLayout) {
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        unsafe {
            let sign = self.dw.CreateEllipsisTrimmingSign(l).ok();
            let _ = l.SetTrimming(&trim, sign.as_ref());
        }
    }

    /// A thin scrollbar left of x `right`, along `y` to `y + track`, for a list
    /// `all` high scrolled by `at`. Nothing when it all fits.
    unsafe fn paint_thumb(
        &self,
        rt: &ID2D1HwndRenderTarget,
        right: f32,
        y: f32,
        track: f32,
        all: f32,
        at: f32,
    ) {
        if all <= track + 0.5 || track <= 0.0 {
            return;
        }
        let th = (track * track / all).max(20.0 * self.ui()).min(track);
        let ty = y + at / (all - track) * (track - th);
        let rr = D2D1_ROUNDED_RECT {
            rect: rect(right - 5.0, ty, right - 2.0, ty + th),
            radiusX: 1.5,
            radiusY: 1.5,
        };
        unsafe { rt.FillRoundedRectangle(&rr, self.brush(Ink::Scrollbar)) };
    }

    /// One line of panel text: no wrapping, cut with an ellipsis when too long.
    fn panel_text(
        &self,
        text: &str,
        f: &IDWriteTextFormat,
        w: f32,
        h: f32,
    ) -> Option<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let l = unsafe { self.dw.CreateTextLayout(&wide, f, w.max(1.0), h) }.ok()?;
        unsafe {
            let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            self.trim(&l);
        }
        Some(l)
    }

    /// A small box with `text` below and right of (x, y), kept inside the window.
    unsafe fn paint_tooltip(&mut self, rt: &ID2D1HwndRenderTarget, x: f32, y: f32, text: &str) {
        let k = self.ui();
        let f = self.format(Family::Ui, 12.0, 400);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let max_w = (self.w - 16.0).min(560.0 * k);
        let Ok(l) = (unsafe { self.dw.CreateTextLayout(&wide, &f, max_w, 1000.0) }) else {
            return;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
        }
        let pad = 6.0 * k;
        let (w, h) = (m.width + 2.0 * pad, m.height + 2.0 * pad);
        let left = (x + 12.0).min(self.w - w - 4.0).max(4.0);
        let top = if y + 22.0 + h < self.h {
            y + 22.0
        } else {
            y - 8.0 - h
        };
        let r = rect(left, top, left + w, top + h);
        unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 4.0,
                radiusY: 4.0,
            };
            rt.FillRoundedRectangle(&rr, self.brush(Ink::PaletteBg));
            rt.DrawRoundedRectangle(&rr, self.brush(Ink::Rule), 1.0, None);
            rt.DrawTextLayout(
                v2(left + pad, top + pad),
                &l,
                self.brush(Ink::Text),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    /// The file name bar across the top of the editor area, below the search panel.
    unsafe fn paint_header(&mut self, rt: &ID2D1HwndRenderTarget, hv: &HeaderView) {
        let k = self.ui();
        let (l, r, top, h) = (self.inset(), self.right(), self.search_h(), self.bar_h());
        let name_f = self.format(Family::Ui, 13.0, 600);
        let small = self.format(Family::Ui, 12.0, 400);
        // Line the name up with the text when there is room.
        let x = (self.x0).max(l + 12.0 * k).min(r - 40.0 * k).max(l + 4.0);
        unsafe {
            rt.FillRectangle(&rect(l, top, r, top + h), self.brush(Ink::StatusBg));
            rt.FillRectangle(&rect(l, top + h - 1.0, r, top + h), self.brush(Ink::Rule));
            let name = if hv.dirty {
                format!("{} \u{25cf}", hv.name)
            } else {
                hv.name.to_string()
            };
            let Some(nl) = self.panel_text(&name, &name_f, r - x - 8.0 * k, h) else {
                return;
            };
            rt.DrawTextLayout(
                v2(x, top),
                &nl,
                self.brush(Ink::Text),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            if hv.folder.is_empty() {
                return;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = nl.GetMetrics(&mut m);
            let fx = x + m.width + 10.0 * k;
            if let Some(fl) = self.panel_text(hv.folder, &small, r - fx - 8.0 * k, h) {
                rt.DrawTextLayout(
                    v2(fx, top),
                    &fl,
                    self.brush(Ink::StatusText),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }
    }

    /// The outline panel on the right: a title, then one row per heading.
    unsafe fn paint_outline(&mut self, rt: &ID2D1HwndRenderTarget, o: &OutlineView) {
        let k = self.ui();
        let (x0, bottom) = (self.right(), self.h - self.status_h());
        let (header_h, row_h) = (self.sidebar_header_h(), self.sidebar_row_h());
        let title_f = self.format(Family::Ui, 11.5, 600);
        let row_f = self.format(Family::Ui, 13.0, 400);
        let current_f = self.format(Family::Ui, 13.0, 600);
        let w = self.w - x0;
        unsafe {
            rt.FillRectangle(&rect(x0, 0.0, self.w, bottom), self.brush(Ink::StatusBg));
            rt.FillRectangle(&rect(x0, 0.0, x0 + 1.0, bottom), self.brush(Ink::Rule));
            if let Some(l) = self.panel_text("OUTLINE", &title_f, w - 28.0 * k, header_h) {
                rt.DrawTextLayout(
                    v2(x0 + 14.0 * k, 0.0),
                    &l,
                    self.brush(Ink::StatusText),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            rt.PushAxisAlignedClip(
                &rect(x0 + 1.0, header_h, self.w, bottom),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            if o.items.is_empty()
                && let Some(l) = self.panel_text("No headings", &row_f, w - 28.0 * k, row_h)
            {
                rt.DrawTextLayout(
                    v2(x0 + 14.0 * k, header_h - o.scroll),
                    &l,
                    self.brush(Ink::Dim),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            let min_level = o.items.iter().map(|i| i.0).min().unwrap_or(1);
            for (i, &(level, text)) in o.items.iter().enumerate() {
                let y = header_h + i as f32 * row_h - o.scroll;
                if y + row_h < header_h || y > bottom {
                    continue;
                }
                if o.hover == Some(i) {
                    rt.FillRectangle(
                        &rect(x0 + 1.0, y, self.w, y + row_h),
                        self.brush(Ink::TableHeader),
                    );
                }
                let current = o.current == Some(i);
                let tx = x0 + (14.0 + (level - min_level) as f32 * 12.0) * k;
                let f = if current { &current_f } else { &row_f };
                let text = if text.is_empty() { "(untitled)" } else { text };
                if let Some(l) = self.panel_text(text, f, self.w - tx - 8.0 * k, row_h) {
                    let ink = if current { Ink::Accent } else { Ink::Text };
                    rt.DrawTextLayout(
                        v2(tx, y),
                        &l,
                        self.brush(ink),
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            }
            let mut rows = o.items.len().max(1);
            if !o.backlinks.is_empty() {
                let first = rows;
                rows += 1 + o.backlinks.len();
                // A little lower than its row, clear of the last heading.
                let y = header_h + first as f32 * row_h - o.scroll + 5.0 * k;
                rt.FillRectangle(&rect(x0 + 1.0, y, self.w, y + 1.0), self.brush(Ink::Rule));
                let title = format!("BACKLINKS ({})", o.backlinks.len());
                if let Some(l) = self.panel_text(&title, &title_f, w - 28.0 * k, row_h) {
                    rt.DrawTextLayout(
                        v2(x0 + 14.0 * k, y),
                        &l,
                        self.brush(Ink::StatusText),
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                for (j, &(name, line)) in o.backlinks.iter().enumerate() {
                    let row = first + 1 + j;
                    let y = header_h + row as f32 * row_h - o.scroll;
                    if y + row_h < header_h || y > bottom {
                        continue;
                    }
                    if o.hover == Some(row) {
                        rt.FillRectangle(
                            &rect(x0 + 1.0, y, self.w, y + row_h),
                            self.brush(Ink::TableHeader),
                        );
                    }
                    let tx = x0 + 14.0 * k;
                    let Some(l) = self.panel_text(name, &current_f, self.w - tx - 8.0 * k, row_h)
                    else {
                        continue;
                    };
                    rt.DrawTextLayout(
                        v2(tx, y),
                        &l,
                        self.brush(Ink::Link),
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = l.GetMetrics(&mut m);
                    let lx = tx + m.width + 8.0 * k;
                    if lx < self.w - 16.0 * k
                        && let Some(l) = self.panel_text(line, &row_f, self.w - lx - 8.0 * k, row_h)
                    {
                        rt.DrawTextLayout(
                            v2(lx, y),
                            &l,
                            self.brush(Ink::Dim),
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                    }
                }
            }
            rt.PopAxisAlignedClip();
            let all = rows as f32 * row_h;
            self.paint_thumb(rt, self.w, header_h, bottom - header_h, all, o.scroll);
        }
    }

    /// New file, new folder and the notes-only filter, drawn as line icons.
    unsafe fn paint_sidebar_buttons(&self, rt: &ID2D1HwndRenderTarget, sb: &SidebarView) {
        let k = self.ui();
        let top = (SIDEBAR_HEADER_H - SIDEBAR_BUTTON) / 2.0 * k;
        let bw = SIDEBAR_BUTTON * k;
        // Icons are drawn at 100% around the button's center, then scaled.
        let line = |c: (f32, f32), a: (f32, f32), b: (f32, f32), ink: Ink| unsafe {
            let p = |q: (f32, f32)| v2(c.0 + (q.0 - c.0) * k, c.1 + (q.1 - c.1) * k);
            rt.DrawLine(p(a), p(b), self.brush(ink), 1.2 * k, None);
        };
        for b in SidebarButton::ALL {
            let (x, y) = (b.x(self.sidebar_w(), k), top);
            let on = b == SidebarButton::NotesOnly && sb.notes_only;
            if sb.hover_button == Some(b) || on {
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect(x, y, x + bw, y + bw),
                    radiusX: 4.0,
                    radiusY: 4.0,
                };
                let ink = if on {
                    Ink::PaletteSel
                } else {
                    Ink::TableHeader
                };
                unsafe { rt.FillRoundedRectangle(&rr, self.brush(ink)) };
            }
            let ink = if on { Ink::Accent } else { Ink::StatusText };
            let (cx, cy) = (x + bw / 2.0, y + bw / 2.0);
            let center = (cx, cy);
            let line = |a, b, ink| line(center, a, b, ink);
            match b {
                SidebarButton::NewFile => {
                    // A page with a folded corner, and a plus.
                    let (l, t, r, bt) = (cx - 5.0, cy - 7.0, cx + 4.0, cy + 6.0);
                    line((l, t), (r - 3.5, t), ink);
                    line((r - 3.5, t), (r, t + 3.5), ink);
                    line((r, t + 3.5), (r, cy - 1.0), ink);
                    line((l, t), (l, bt), ink);
                    line((l, bt), (cx - 1.0, bt), ink);
                    line((cx + 3.5, cy + 1.5), (cx + 3.5, cy + 8.5), ink);
                    line((cx, cy + 5.0), (cx + 7.0, cy + 5.0), ink);
                }
                SidebarButton::NewFolder => {
                    // A folder with a tab, and a plus.
                    let (l, t, r, bt) = (cx - 7.0, cy - 5.0, cx + 6.0, cy + 5.0);
                    line((l, t), (cx - 3.0, t), ink);
                    line((cx - 3.0, t), (cx - 1.5, t + 2.0), ink);
                    line((cx - 1.5, t + 2.0), (r, t + 2.0), ink);
                    line((r, t + 2.0), (r, cy - 1.0), ink);
                    line((l, t), (l, bt), ink);
                    line((l, bt), (cx - 1.0, bt), ink);
                    line((cx + 3.5, cy + 1.5), (cx + 3.5, cy + 8.5), ink);
                    line((cx, cy + 5.0), (cx + 7.0, cy + 5.0), ink);
                }
                SidebarButton::NotesOnly => {
                    // A funnel.
                    line((cx - 6.5, cy - 5.0), (cx + 6.5, cy - 5.0), ink);
                    line((cx - 6.5, cy - 5.0), (cx - 1.5, cy + 1.0), ink);
                    line((cx + 6.5, cy - 5.0), (cx + 1.5, cy + 1.0), ink);
                    line((cx - 1.5, cy + 1.0), (cx - 1.5, cy + 6.0), ink);
                    line((cx + 1.5, cy + 1.0), (cx + 1.5, cy + 4.5), ink);
                    line((cx - 1.5, cy + 6.0), (cx + 1.5, cy + 4.5), ink);
                }
            }
        }
    }

    unsafe fn paint_status(&mut self, rt: &ID2D1HwndRenderTarget, status: &Status) {
        let (w, h) = (self.w, self.h);
        let status_h = self.status_h();
        let y0 = h - status_h;
        unsafe {
            rt.FillRectangle(&rect(0.0, y0, w, h), self.brush(Ink::StatusBg));
            rt.FillRectangle(&rect(0.0, y0, w, y0 + 1.0), self.brush(Ink::Rule));
            let f = self.format(Family::Ui, 12.5, 400);
            let pad = 12.0 * self.ui();
            let label = status.prompt.map_or(status.left, |p| p.0);
            let left: Vec<u16> = label.encode_utf16().collect();
            let right: Vec<u16> = format!("{}     {}", status.right, status.mode)
                .encode_utf16()
                .collect();
            self.mode_geom = None;
            if let Ok(rl) = self.dw.CreateTextLayout(&right, &f, w / 2.0, status_h) {
                let _ = rl.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                let _ = rl.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = rl.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                // The mode is a button: find where it was laid out.
                let n = status.mode.encode_utf16().count() as u32;
                let (mut mx, mut my) = (0.0, 0.0);
                let mut m = DWRITE_HIT_TEST_METRICS::default();
                if rl
                    .HitTestTextPosition(right.len() as u32 - n, false, &mut mx, &mut my, &mut m)
                    .is_ok()
                {
                    let ox = w / 2.0 - pad;
                    let (x0, x1) = (ox + mx - 6.0, w - pad + 6.0);
                    self.mode_geom = Some((x0, x1));
                    if self.mode_hover {
                        rt.FillRectangle(&rect(x0, y0 + 1.0, x1, h), self.brush(Ink::Rule));
                    }
                }
                rt.DrawTextLayout(
                    v2(w / 2.0 - pad, y0),
                    &rl,
                    self.brush(Ink::StatusText),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            if let Ok(ll) = self.dw.CreateTextLayout(&left, &f, w / 2.0, status_h) {
                let _ = ll.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = ll.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                rt.DrawTextLayout(
                    v2(pad, y0),
                    &ll,
                    self.brush(Ink::StatusText),
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
                if let Some((_, field)) = status.prompt {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = ll.GetMetrics(&mut m);
                    let x = pad + m.widthIncludingTrailingWhitespace;
                    let r = rect(x - 2.0, y0, (w / 2.0).max(x + 40.0), h);
                    self.paint_input(rt, FieldId::Status, r, 2.0, field, "", &f);
                }
            }
        }
    }
}

fn callout_ink(first: &str) -> Ink {
    let t = first.trim_start().to_ascii_lowercase();
    let Some(rest) = t.strip_prefix("[!") else {
        return Ink::Quote;
    };
    let kind = rest.split(']').next().unwrap_or("");
    match kind {
        "note" | "info" | "abstract" | "summary" => Ink::Note,
        "tip" | "hint" | "success" | "check" | "done" => Ink::Tip,
        "warning" | "attention" => Ink::Warning,
        "caution" | "danger" | "error" | "bug" | "failure" => Ink::Danger,
        "important" | "question" | "example" => Ink::Important,
        _ => Ink::Quote,
    }
}

/// Column widths for a table too wide for `width`, shared out as browsers do: each
/// column gets its longest word (`min`), then the rest goes by how much more each
/// could use to reach its unwrapped width (`natural`). When even the words don't
/// fit, the widest columns are cut to a common width, no less than `floor`.
fn fit_columns(min: &[f32], natural: &[f32], width: f32, floor: f32) -> Vec<f32> {
    let min: Vec<f32> = min
        .iter()
        .zip(natural)
        .map(|(&m, &n)| m.max(floor).min(n))
        .collect();
    let spare = width - min.iter().sum::<f32>();
    if spare >= 0.0 {
        let want: f32 = natural.iter().sum::<f32>() - min.iter().sum::<f32>();
        let share = if want > 0.0 { spare / want } else { 0.0 };
        return min
            .iter()
            .zip(natural)
            .map(|(&m, &n)| m + (n - m) * share)
            .collect();
    }
    let mut sorted = min.clone();
    sorted.sort_by(f32::total_cmp);
    let (mut left, mut cap) = (width, floor);
    for (i, &m) in sorted.iter().enumerate() {
        cap = left / (sorted.len() - i) as f32;
        if m > cap {
            break;
        }
        left -= m;
    }
    min.iter().map(|&m| m.min(cap.max(floor))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_columns_keep_their_longest_word_when_squeezed() {
        // A short column beside a very long one keeps its word, plus a small share.
        let w = fit_columns(&[250.0, 80.0], &[500.0, 9000.0], 800.0, 60.0);
        assert!(w[0] > 250.0 && w[0] < 300.0, "{w:?}");
        assert!((w.iter().sum::<f32>() - 800.0).abs() < 0.1, "{w:?}");
        // Words that can't all fit: only the widest columns are cut.
        let w = fit_columns(&[100.0, 900.0, 700.0], &[100.0, 900.0, 800.0], 700.0, 60.0);
        assert_eq!(w, [100.0, 300.0, 300.0]);
        // Too many columns: none goes below the floor, or beyond its content.
        let w = fit_columns(&[200.0, 40.0, 200.0], &[300.0, 40.0, 300.0], 90.0, 60.0);
        assert_eq!(w, [60.0, 40.0, 60.0]);
    }

    #[test]
    fn wrap_end_stops_before_the_space_a_line_wrapped_at() {
        let mut v = View::new(false).unwrap();
        let text = "one two three four five six seven eight nine ten";
        let wide: Vec<u16> = text.encode_utf16().collect();
        let f = v.format(Family::Body, 16.0, 400);
        let layout = unsafe { v.dw.CreateTextLayout(&wide, &f, 120.0, 1.0e6) }.unwrap();
        let tb = TextBox {
            layout,
            d2s: (0..=wide.len() as u32).collect(),
            width: Cell::new(120.0),
            height: Cell::new(0.0),
            bgs: vec![],
            links: vec![],
            pre: None,
            bullet: None,
            marker: None,
            baseline: 0.0,
            ink: Ink::Text,
        };
        let end = tb.wrap_end(0).unwrap();
        assert!(end > 0 && (end as usize) < text.len(), "{end}");
        assert_eq!(&text[end as usize..end as usize + 1], " ");
        // The caret there draws on the first visual line.
        assert_eq!(tb.caret(end).1, tb.caret(0).1);
        // Already at that end, it stays put; on the last visual line there is none.
        assert_eq!(tb.wrap_end(end), Some(end));
        assert_eq!(tb.wrap_end(text.len() as u32), None);
        // Home's counterpart: the second visual line starts after that space.
        let last = text.len() as u32;
        let start = tb.wrap_start(last).unwrap();
        assert!(
            start > end && text[..start as usize].ends_with(' '),
            "{start}"
        );
        assert_eq!(tb.wrap_start(start), Some(start));
        assert_eq!(tb.caret(start).1, tb.caret(start + 1).1);
        assert_eq!(tb.wrap_start(end), None);
    }
}
