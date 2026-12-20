//! The terminal app: sheet stack, key commands, drawing.

use crate::engine::*;
use crate::loader::{self, Options, RelKind};
use duckdb::Connection;
use ratatui::backend::Backend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::Terminal;
use std::rc::Rc;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

/// (keystrokes separated by spaces, command, help)
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("j Down", "go-down", "move down"),
    ("k Up", "go-up", "move up"),
    ("h Left", "go-left", "move left"),
    ("l Right", "go-right", "move right"),
    ("^F PgDn", "page-down", "scroll one page down"),
    ("^B PgUp", "page-up", "scroll one page up"),
    ("gk gUp Home", "go-top", "go to the first row"),
    ("gj gDown End", "go-bottom", "go to the last row"),
    ("gh gLeft", "go-leftmost", "go to the first column"),
    ("gl gRight", "go-rightmost", "go to the last column"),
    ("zr", "go-row", "go to a row number (0-based)"),
    ("zc", "go-col-number", "go to a column number (0-based)"),
    ("c", "go-col-regex", "go to the next column whose name matches a regex"),
    ("<", "go-prev-value", "go up to the previous different value in this column"),
    (">", "go-next-value", "go down to the next different value in this column"),
    ("{", "go-prev-selected", "go to the previous selected row"),
    ("}", "go-next-selected", "go to the next selected row"),
    ("/", "search-col", "search this column forward (regex, case-insensitive)"),
    ("?", "search-col-back", "search this column backward"),
    ("g/", "search-all", "search all visible columns forward"),
    ("g?", "search-all-back", "search all visible columns backward"),
    ("n", "search-next", "repeat the last search"),
    ("N", "search-prev", "repeat the last search in the other direction"),
    ("!", "key-col", "toggle key column"),
    ("-", "hide-col", "hide this column"),
    ("gv", "unhide-cols", "show all hidden columns"),
    ("_", "width-full", "toggle this column's width between automatic and full"),
    ("g_", "width-full-all", "set every column to full width"),
    ("z_", "width-set", "set this column's width"),
    ("^", "rename-col", "rename this column"),
    ("=", "add-col-expr", "add a column computed by a SQL expression"),
    ("H", "move-col-left", "move this column left"),
    ("L", "move-col-right", "move this column right"),
    ("#", "type-int", "set type integer"),
    ("%", "type-float", "set type float"),
    ("$", "type-currency", "set type currency (strips symbols and separators)"),
    ("@", "type-date", "set type date"),
    ("~", "type-string", "set type string"),
    ("z~", "type-reset", "restore the type DuckDB detected"),
    ("(", "expand-col", "expand a JSON, struct or list column into columns"),
    ("+", "add-aggregator", "add or remove an aggregator on this column (used by F and W)"),
    ("z+", "show-aggregate", "show an aggregate of this column"),
    ("[", "sort-asc", "sort ascending by this column"),
    ("]", "sort-desc", "sort descending by this column"),
    ("z[", "sort-add-asc", "add this column, ascending, to the current sort"),
    ("z]", "sort-add-desc", "add this column, descending, to the current sort"),
    ("g[", "sort-keys-asc", "sort ascending by all key columns"),
    ("g]", "sort-keys-desc", "sort descending by all key columns"),
    ("s", "select-row", "select this row and move down"),
    ("t", "toggle-row", "toggle this row's selection and move down"),
    ("u", "unselect-row", "unselect this row and move down"),
    ("gs", "select-all", "select all rows"),
    ("gt", "toggle-all", "toggle the selection of all rows"),
    ("gu", "unselect-all", "unselect all rows"),
    ("|", "select-regex", "select rows where this column matches a regex"),
    ("\\", "unselect-regex", "unselect rows where this column matches a regex"),
    ("g|", "select-regex-all", "select rows where any visible column matches a regex"),
    ("g\\", "unselect-regex-all", "unselect rows where any visible column matches a regex"),
    (",", "select-equal", "select rows with this cell's value in this column"),
    ("g,", "select-equal-row", "select rows equal to this row in every visible column"),
    ("z|", "select-expr", "select rows matching a SQL condition"),
    ("z\\", "unselect-expr", "unselect rows matching a SQL condition"),
    ("\"", "open-selected", "open the selected rows as a new sheet (a view: no copy, follows their selection)"),
    ("z\"", "open-selected-copy", "open a copy of the selected rows as a new sheet (a table)"),
    ("g\"", "open-copy", "open a copy of this sheet"),
    ("e", "edit-cell", "edit this cell"),
    ("ge", "edit-selected", "set this column of every selected row"),
    ("d", "delete-row", "delete this row (it goes to the clipboard)"),
    ("gd", "delete-selected", "delete the selected rows (they go to the clipboard)"),
    ("y", "yank-row", "copy this row to the clipboard"),
    ("gy", "yank-selected", "copy the selected rows to the clipboard"),
    ("zy", "yank-cell", "copy this cell to the clipboard"),
    ("zp", "paste-cell", "set this cell to the copied cell"),
    ("gzp", "paste-cell-selected", "set this column of the selected rows to the copied cell"),
    ("Y", "syscopy-row", "copy this row to the system clipboard (tab-separated, with header)"),
    ("gY", "syscopy-selected", "copy the selected rows to the system clipboard (tab-separated, with header)"),
    ("zY", "syscopy-cell", "copy this cell to the system clipboard"),
    ("gzY", "syscopy-column", "copy this column of the selected rows to the system clipboard"),
    ("zP", "syspaste-cell", "set this cell to the system clipboard"),
    ("gzP", "syspaste-selected", "set this column of the selected rows to the system clipboard"),
    ("p", "paste-after", "paste the clipboard after this row"),
    ("P", "paste-before", "paste the clipboard before this row"),
    ("a", "add-row", "add a blank row after this one"),
    ("ga", "add-rows", "add N blank rows after this one"),
    ("Enter", "dive", "open this row, frequency bin (as a view), database table (as a view) or sheet"),
    ("zEnter", "dive-copy", "open this cell (JSON, struct, list) as a sheet; on a frequency bin or database table: a copy, not a view"),
    ("gEnter", "dive-selected", "on a frequency sheet: open the rows of all selected bins"),
    ("F", "freq-col", "frequency table of this column"),
    ("gF", "freq-keys", "frequency table of the key columns"),
    ("I", "describe", "statistics of every column"),
    ("C", "columns-sheet", "list the columns"),
    ("S", "sheets-sheet", "list the sheets"),
    ("W", "pivot", "pivot: key columns as rows, this column's values as columns"),
    ("M", "melt", "melt non-key columns into Variable/Value rows"),
    ("&", "join", "on the sheets sheet: join the selected sheets on their key columns"),
    ("o", "open-file", "open a file"),
    ("^S", "save", "save this sheet (csv tsv json jsonl parquet xlsx duckdb)"),
    ("^R", "reload", "reload this sheet from its file"),
    ("U", "undo", "undo the last change to rows or columns"),
    ("^G", "info", "show sheet info"),
    ("v", "toggle-multiline", "show whole cell contents on several lines (toggle)"),
    ("X", "sql", "run SQL: a query opens as a sheet, other statements just run (LOAD, SET, ATTACH...)"),
    ("zX", "load-extension", "list DuckDB extensions, core and community; Enter installs and loads one"),
    ("Q", "show-sql", "show the DuckDB SQL that built this sheet (save as .sql to keep it)"),
    ("^H F1 z?", "help", "list the commands"),
    ("q", "quit-sheet", "close this sheet"),
    ("gq ^Q", "quit-all", "quit"),
];

pub fn command_for(keys: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|(k, _, _)| k.split(' ').any(|k| k == keys)).map(|c| c.1)
}

/// Menu bar: (label, Alt+ hotkey, commands).
pub const MENU: &[(&str, char, &[&str])] = &[
    ("File", 'f', &["open-file", "save", "reload", "quit-sheet", "quit-all"]),
    (
        "Move",
        'm',
        &[
            "go-down", "go-up", "go-left", "go-right", "page-down", "page-up", "go-top", "go-bottom", "go-leftmost", "go-rightmost", "go-row",
            "go-col-number", "go-col-regex", "go-prev-value", "go-next-value", "go-prev-selected", "go-next-selected",
        ],
    ),
    ("Search", 's', &["search-col", "search-col-back", "search-all", "search-all-back", "search-next", "search-prev"]),
    (
        "Column",
        'c',
        &[
            "key-col", "hide-col", "unhide-cols", "rename-col", "add-col-expr", "move-col-left", "move-col-right", "type-int", "type-float",
            "type-currency", "type-date", "type-string", "type-reset", "expand-col", "width-full", "width-full-all", "width-set", "add-aggregator",
            "show-aggregate",
        ],
    ),
    (
        "Row",
        'r',
        &["edit-cell", "edit-selected", "add-row", "add-rows", "delete-row", "delete-selected", "yank-row", "yank-selected", "paste-after", "paste-before", "yank-cell", "paste-cell", "paste-cell-selected",
            "syscopy-row", "syscopy-selected", "syscopy-cell", "syscopy-column", "syspaste-cell", "syspaste-selected"],
    ),
    (
        "Select",
        'l',
        &[
            "select-row", "toggle-row", "unselect-row", "select-all", "toggle-all", "unselect-all", "select-regex", "unselect-regex", "select-regex-all",
            "unselect-regex-all", "select-equal", "select-equal-row", "select-expr", "unselect-expr", "open-selected", "open-selected-copy", "open-copy",
        ],
    ),
    ("Sort", 'o', &["sort-asc", "sort-desc", "sort-add-asc", "sort-add-desc", "sort-keys-asc", "sort-keys-desc"]),
    ("Data", 'd', &["freq-col", "freq-keys", "describe", "pivot", "melt", "join", "dive", "dive-copy", "dive-selected", "sql", "load-extension"]),
    ("Sheet", 't', &["toggle-multiline", "columns-sheet", "sheets-sheet", "show-sql", "undo", "info"]),
    ("Help", 'h', &["help"]),
];

/// Characters used to draw; `--ascii` swaps in plain ASCII ones (all one column wide).
pub struct Glyphs {
    pub col: &'static str,
    pub key: &'static str,
    pub null: &'static str,
    pub more: char,
    pub newline: char,
    pub ctrl: char,
    pub sel: &'static str,
    pub cur: &'static str,
    pub corners: [&'static str; 4],
    pub hline: &'static str,
    pub vline: &'static str,
    pub crumb: &'static str,
    pub asc: &'static str,
    pub desc: &'static str,
    pub hist: &'static str,
    pub nav: &'static str,
}

pub const UNICODE: Glyphs = Glyphs {
    col: "│",
    key: "┃",
    null: "∅",
    more: '…',
    newline: '↵',
    ctrl: '·',
    sel: "●",
    cur: "▸",
    corners: ["╭", "╮", "╰", "╯"],
    hline: "─",
    vline: "│",
    crumb: "›",
    asc: "▲",
    desc: "▼",
    hist: "█",
    nav: "←→ menu  ↑↓ command",
};

pub const ASCII: Glyphs = Glyphs {
    col: "|",
    key: "|",
    null: ".",
    more: '>',
    newline: '\\',
    ctrl: '?',
    sel: "*",
    cur: ">",
    corners: ["+", "+", "+", "+"],
    hline: "-",
    vline: "|",
    crumb: ">",
    asc: "^",
    desc: "v",
    hist: "*",
    nav: "<> menu  ^v command",
};

/// Commands that work on a view sheet as is; any other one first turns the view into a table.
const VIEW_OK: &[&str] = &[
    "go-down", "go-up", "go-left", "go-right", "page-down", "page-up", "go-top", "go-bottom", "go-leftmost", "go-rightmost", "go-row",
    "go-col-number", "go-col-regex", "key-col", "hide-col", "unhide-cols", "width-full", "width-full-all", "width-set", "rename-col",
    "add-col-expr", "move-col-left", "move-col-right", "type-int", "type-float", "type-currency", "type-date", "type-string", "type-reset",
    "expand-col", "add-aggregator", "show-aggregate", "open-selected", "open-selected-copy", "open-copy", "dive", "dive-copy", "dive-selected", "freq-col",
    "freq-keys", "describe", "columns-sheet", "sheets-sheet", "pivot", "open-file", "save", "undo", "info", "toggle-multiline", "sql",
    "load-extension", "show-sql", "help", "quit-sheet", "quit-all", "yank-cell", "syscopy-row", "syscopy-cell", "syscopy-selected", "syscopy-column",
];

pub enum MenuAct {
    Cmd(&'static str),
    /// Open the functions sheet, of one extension or all.
    Functions(Option<String>),
}

pub struct MenuItem {
    pub label: String,
    pub keys: String,
    pub act: MenuAct,
}

/// Menu bar categories: MENU, with the dynamic "Ext" category before Help.
pub fn categories() -> Vec<(&'static str, char)> {
    let mut c: Vec<(&'static str, char)> = MENU.iter().map(|m| (m.0, m.1)).collect();
    c.insert(MENU.len() - 1, ("Ext", 'x'));
    c
}

fn command_info(cmd: &str) -> (&'static str, &'static str) {
    COMMANDS.iter().find(|c| c.1 == cmd).map(|c| (c.0, c.2)).unwrap_or(("", ""))
}

/// Styles use only the 16 ANSI colors (plus the default), so the terminal's own theme
/// (Catppuccin, Gruvbox, Solarized...) decides the actual shades.
mod theme {
    use super::Kind;
    use ratatui::style::{Color, Modifier, Style};

    pub fn bar() -> Style {
        Style::new().bg(Color::DarkGray).fg(Color::White)
    }
    pub fn accent() -> Style {
        Style::new().bg(Color::Blue).fg(Color::Black).add_modifier(Modifier::BOLD)
    }
    pub fn hotkey() -> Style {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    }
    pub fn dim() -> Style {
        Style::new().fg(Color::DarkGray)
    }
    pub fn header(key: bool) -> Style {
        Style::new().fg(if key { Color::Magenta } else { Color::Blue }).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    }
    pub fn cell(kind: Kind, key: bool) -> Style {
        let s = Style::new();
        if key {
            return s.fg(Color::Magenta).add_modifier(Modifier::BOLD);
        }
        match kind {
            Kind::Int | Kind::Float | Kind::Currency => s.fg(Color::Cyan),
            Kind::Date => s.fg(Color::Green),
            Kind::Struct | Kind::List | Kind::Json => s.fg(Color::Blue),
            Kind::Str | Kind::Other => s,
        }
    }
    pub fn selected() -> Style {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    }
    pub fn cursor_row() -> Style {
        Style::new().bg(Color::DarkGray)
    }
    pub fn null() -> Style {
        Style::new().fg(Color::Gray).add_modifier(Modifier::DIM)
    }
    pub fn error() -> Style {
        Style::new().fg(Color::Red).add_modifier(Modifier::BOLD)
    }
    pub fn busy() -> Style {
        Style::new().fg(Color::Yellow)
    }
    pub fn prefix() -> Style {
        Style::new().bg(Color::Magenta).fg(Color::Black).add_modifier(Modifier::BOLD)
    }
    pub fn label() -> Style {
        Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
    }
    pub fn keys() -> Style {
        Style::new().fg(Color::Cyan)
    }
}

const UNDO_LIMIT: usize = 10;
/// Published by DuckDB: every community extension with its downloads of the last week.
const COMMUNITY_LIST: &str = "'https://community-extensions.duckdb.org/downloads-last-week.json'";
const MAX_AUTO_WIDTH: u16 = 40;

pub enum SheetKind {
    /// `source` is the relation it was loaded from, for reload.
    Data { source: Option<String> },
    Freq { src: Rc<Table>, src_cols: Vec<Column>, keys: Vec<String>, names: Vec<String> },
    Catalog,
    /// DuckDB extensions; Enter installs and loads one.
    Extensions,
    /// DuckDB functions; Enter uses one on the `parent` sheet.
    Functions { parent: u64 },
    Columns { parent: u64 },
    Sheets,
    Meta,
}

pub enum Undo {
    Snap { table: Rc<Table>, cols: Vec<Column>, nrows: u64, sort: Vec<(String, bool)>, history: Vec<String> },
    Cell { row: u64, base: String, ty: String, old: Option<String> },
}

struct Cache {
    start: u64,
    sig: Vec<String>,
    rows: Vec<Row>,
}

pub struct Sheet {
    pub id: u64,
    pub name: String,
    pub table: Rc<Table>,
    pub cols: Vec<Column>,
    pub nrows: u64,
    pub nsel: u64,
    pub kind: SheetKind,
    pub cur_row: u64,
    /// Index into `vis()`.
    pub cur_col: usize,
    pub top: u64,
    pub left: usize,
    pub sort: Vec<(String, bool)>,
    pub undo: Vec<Undo>,
    /// SQL statements that built this sheet, runnable in order in DuckDB.
    pub history: Vec<String>,
    /// Rows grow to show whole cell contents (VisiData `v`).
    pub multiline: bool,
    cache: Option<Cache>,
}

impl Sheet {
    /// The statements that built the sheet, then the query of what is on screen.
    pub fn sql_lines(&self) -> Vec<String> {
        let cols: Vec<String> = self.vis().iter().map(|&i| self.cols[i].aliased()).collect();
        let view = format!("SELECT {} FROM {}{};", if cols.is_empty() { "*".into() } else { cols.join(", ") }, self.table.q(), self.table.order());
        self.history.iter().cloned().chain([view]).collect()
    }

    /// Indexes of the visible columns; key columns always come first in `cols`.
    pub fn vis(&self) -> Vec<usize> {
        (0..self.cols.len()).filter(|&i| !self.cols[i].hidden).collect()
    }

    fn clamp(&mut self) {
        self.cur_row = self.cur_row.min(self.nrows.saturating_sub(1));
        self.cur_col = self.cur_col.min(self.vis().len().saturating_sub(1));
    }

    fn nkeys(&self) -> usize {
        self.cols.iter().filter(|c| c.key && !c.hidden).count()
    }

    /// Moves keys to the front, keeping relative order.
    fn order_keys(&mut self) {
        let (k, n): (Vec<Column>, Vec<Column>) = self.cols.drain(..).partition(|c| c.key);
        self.cols = k.into_iter().chain(n).collect();
    }

    fn ensure_cache(&mut self, conn: &Connection, body: u64) -> duckdb::Result<()> {
        let vis = self.vis();
        let sig: Vec<String> = vis.iter().map(|&i| self.cols[i].expr()).collect();
        let need = (self.top + body).min(self.nrows);
        if let Some(c) = &self.cache {
            if c.sig == sig && c.start <= self.top && c.start + c.rows.len() as u64 >= need {
                return Ok(());
            }
        }
        let start = self.top.saturating_sub(body);
        let end = (self.top + 2 * body).min(self.nrows);
        let cols: Vec<&Column> = vis.iter().map(|&i| &self.cols[i]).collect();
        let rows = fetch(conn, &self.table.name, self.table.view, &cols, start, end)?;
        self.cache = Some(Cache { start, sig, rows });
        Ok(())
    }

    /// Widest display value of visible column `j` in the cached rows, header included.
    fn full_width(&self, j: usize) -> u16 {
        let c = &self.cols[self.vis()[j]];
        let arrow = self.sort.iter().any(|(e, _)| *e == c.expr()) as usize;
        let head = (c.name.width() + c.kind().marker().len() + arrow) as u16;
        let cells = self.cache.iter().flat_map(|k| &k.rows).map(|r| r.cells.get(j).and_then(|v| v.as_deref()).map_or(1, |s| clean(s, &UNICODE).width()));
        cells.map(|w| w as u16).fold(head, u16::max).max(1)
    }

    fn auto_widths(&mut self) {
        for (j, i) in self.vis().into_iter().enumerate() {
            if self.cols[i].width == 0 {
                self.cols[i].width = self.full_width(j).min(MAX_AUTO_WIDTH);
            }
        }
    }

    /// Places visible columns on screen: (index into vis, x, width). Scrolls to show the cursor.
    fn layout(&mut self, width: u16) -> Vec<(usize, u16, u16)> {
        let vis = self.vis();
        let nkeys = self.nkeys();
        self.left = self.left.clamp(nkeys, vis.len().max(nkeys));
        if self.cur_col >= nkeys && self.cur_col < self.left {
            self.left = self.cur_col;
        }
        loop {
            let mut out = vec![];
            let mut x = 0u16;
            for j in (0..nkeys).chain(self.left..vis.len()) {
                if x >= width {
                    break;
                }
                let w = self.cols[vis[j]].width.max(1);
                out.push((j, x, w.min(width - x)));
                x = x.saturating_add(w).saturating_add(1);
            }
            let shown = out.iter().any(|&(j, _, w)| j == self.cur_col && (w == self.cols[vis[j]].width.max(1) || j == self.left));
            if shown || self.cur_col < nkeys || self.left >= self.cur_col || vis.is_empty() {
                return out;
            }
            self.left += 1;
        }
    }
}

/// Display form of a cell: control characters made visible.
fn clean(s: &str, g: &Glyphs) -> String {
    s.chars()
        .map(|c| match c {
            '\n' => g.newline,
            '\t' => ' ',
            c if c.is_control() => g.ctrl,
            c => c,
        })
        .collect()
}

/// Splits a value into lines of at most `w` display columns, keeping its own line breaks.
fn wrap(s: &str, w: usize, g: &Glyphs) -> Vec<String> {
    let w = w.max(1);
    let mut out = vec![];
    for line in s.split('\n') {
        let (mut cur, mut used) = (String::new(), 0);
        for c in clean(line, g).chars() {
            let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if used + cw > w && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                used = 0;
            }
            cur.push(c);
            used += cw;
        }
        out.push(cur);
    }
    out
}

/// Truncates to `w` display columns, with an ellipsis when cut.
fn fit(s: &str, w: usize, g: &Glyphs) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used + cw + 1 > w {
            break;
        }
        out.push(c);
        used += cw;
    }
    if w > 0 {
        out.push(g.more);
    }
    out
}

pub enum Ev {
    Event(Event),
    Timeout,
    /// Scripted input exhausted (tests).
    #[cfg_attr(not(test), allow(dead_code))]
    End,
}

pub struct App<B: Backend> {
    pub db: Db,
    pub sheets: Vec<Sheet>,
    pub term: Terminal<B>,
    events: Box<dyn FnMut(Duration) -> Ev>,
    pub status: String,
    status_err: bool,
    prefix: String,
    search: Option<(String, bool)>,
    /// Clipboard table and the statements that built it.
    clip: Option<(Rc<Table>, Vec<String>)>,
    next_id: u64,
    pub opts: Options,
    quit: bool,
    busy: Option<String>,
    /// (label, text, cursor byte offset in text)
    pub(crate) prompt_line: Option<(String, String, usize)>,
    /// Open menu: (category, item).
    pub menu: Option<(usize, usize)>,
    pub glyphs: &'static Glyphs,
    /// Extensions with functions, for the Ext menu: (name, number of functions).
    ext_list: Vec<(String, i64)>,
    /// Last cell copied with zy (None inside: a NULL).
    cell_clip: Option<Option<String>>,
    /// Commands for the system clipboard (RUSTYDATA_COPY / RUSTYDATA_PASTE); None: detected.
    pub clip_copy: Option<String>,
    pub clip_paste: Option<String>,
    /// Statements run outside any sheet (LOAD, SET, ATTACH...), replayed first in .sql scripts.
    pub setup: Vec<String>,
    /// Connection for background queries, kept so its session settings last.
    worker: Option<Connection>,
    /// Id of the sheet drawn last, to refresh a view when it comes back on top.
    last_top: u64,
    height: u16,
    /// Keys typed while a background query ran, replayed afterwards.
    pending: std::collections::VecDeque<Event>,
}

impl<B: Backend> App<B> {
    pub fn new(db: Db, term: Terminal<B>, events: Box<dyn FnMut(Duration) -> Ev>, opts: Options) -> Self {
        App {
            db,
            sheets: vec![],
            term,
            events,
            status: String::new(),
            status_err: false,
            prefix: String::new(),
            search: None,
            clip: None,
            next_id: 0,
            opts,
            quit: false,
            busy: None,
            prompt_line: None,
            menu: None,
            glyphs: &UNICODE,
            ext_list: vec![],
            cell_clip: None,
            clip_copy: None,
            clip_paste: None,
            setup: vec![],
            worker: None,
            last_top: 0,
            height: 24,
            pending: Default::default(),
        }
    }

    pub fn run(&mut self) {
        while !self.quit && !self.sheets.is_empty() {
            self.draw();
            match self.next_event() {
                Ev::Event(Event::Key(k)) if k.kind == KeyEventKind::Press => {
                    if let Some(name) = keyname(&k) {
                        if self.menu.is_some() {
                            self.menu_key(&name);
                        } else {
                            self.key(&name);
                        }
                    }
                }
                Ev::End => break,
                _ => {}
            }
        }
    }

    pub fn key(&mut self, key: &str) {
        if key == "F10" || key == "Bksp" || self.menu_hotkey(key).is_some() {
            self.prefix.clear();
            self.refresh_ext_list();
            self.menu = Some((self.menu_hotkey(key).unwrap_or(0), 0));
            return;
        }
        // Prefixes: g, z, and gz (as in VisiData's gzy, gzp...).
        if (self.prefix.is_empty() && (key == "g" || key == "z")) || (self.prefix == "g" && key == "z") {
            self.prefix.push_str(key);
            return;
        }
        let keys = format!("{}{key}", std::mem::take(&mut self.prefix));
        if key == "Esc" || key == "^C" {
            return;
        }
        match command_for(&keys) {
            Some(cmd) => self.run_cmd(cmd),
            None => self.error(format!("no command on {keys}")),
        }
    }

    fn run_cmd(&mut self, cmd: &str) {
        self.status.clear();
        self.status_err = false;
        if let Err(e) = self.exec(cmd) {
            self.error(e);
        }
    }

    /// Category opened by an Alt+letter key.
    fn menu_hotkey(&self, key: &str) -> Option<usize> {
        let c = key.strip_prefix("M-")?.chars().next()?.to_ascii_lowercase();
        categories().iter().position(|m| m.1 == c)
    }

    /// Items of menu category `c`; the Ext category lists the loaded extensions.
    pub fn menu_items(&self, c: usize) -> Vec<MenuItem> {
        let ext = MENU.len() - 1;
        if c == ext {
            let mut items = vec![MenuItem { label: "all functions".into(), keys: String::new(), act: MenuAct::Functions(None) }];
            items.extend(self.ext_list.iter().map(|(e, n)| MenuItem {
                label: format!("{e} functions ({n})"),
                keys: String::new(),
                act: MenuAct::Functions(Some(e.clone())),
            }));
            let (keys, _) = command_info("load-extension");
            items.push(MenuItem { label: "list and load extensions".into(), keys: keys.into(), act: MenuAct::Cmd("load-extension") });
            return items;
        }
        let m = if c < ext { c } else { c - 1 };
        MENU[m].2.iter().map(|cmd| command_info(cmd)).zip(MENU[m].2).map(|((k, h), cmd)| MenuItem { label: h.into(), keys: k.into(), act: MenuAct::Cmd(cmd) }).collect()
    }

    /// Extensions that brought functions, with how many.
    fn refresh_ext_list(&mut self) {
        let sql = "SELECT extension_name, count(DISTINCT function_name) FROM duckdb_functions() \
                   WHERE coalesce(extension_name, '') <> '' GROUP BY 1 ORDER BY 1";
        self.ext_list = self
            .db
            .conn
            .prepare(sql)
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .unwrap_or_default();
    }

    fn menu_key(&mut self, key: &str) {
        let Some((c, i)) = self.menu else { return };
        let n = self.menu_items(c).len();
        let cats = categories().len();
        self.menu = match key {
            "Left" | "h" => Some(((c + cats - 1) % cats, 0)),
            "Right" | "l" | "Tab" => Some(((c + 1) % cats, 0)),
            "Up" | "k" => Some((c, (i + n - 1) % n)),
            "Down" | "j" => Some((c, (i + 1) % n)),
            "Home" => Some((c, 0)),
            "End" => Some((c, n - 1)),
            "Enter" => {
                self.menu = None;
                match self.menu_items(c).swap_remove(i).act {
                    MenuAct::Cmd(cmd) => self.run_cmd(cmd),
                    MenuAct::Functions(ext) => {
                        self.status.clear();
                        if let Err(e) = self.open_functions(ext.as_deref()) {
                            self.error(e);
                        }
                    }
                }
                return;
            }
            "Esc" | "q" | "F10" | "Bksp" | "^C" => None,
            k => match self.menu_hotkey(k) {
                Some(c) => Some((c, 0)),
                None => self.menu,
            },
        };
    }

    fn next_event(&mut self) -> Ev {
        match self.pending.pop_front() {
            Some(e) => Ev::Event(e),
            None => (self.events)(Duration::from_secs(3600)),
        }
    }

    fn msg(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.status_err = false;
    }

    fn error(&mut self, s: impl Into<String>) {
        self.status = s.into().replace('\n', " ");
        self.status_err = true;
    }

    fn sh(&self) -> &Sheet {
        self.sheets.last().expect("no sheet")
    }

    fn shm(&mut self) -> &mut Sheet {
        self.sheets.last_mut().expect("no sheet")
    }

    fn t(&self) -> String {
        self.sh().table.q()
    }

    /// Index in `cols` of the cursor column.
    fn ci(&self) -> Res<usize> {
        self.sh().vis().get(self.sh().cur_col).copied().ok_or_else(|| "no visible column".to_string())
    }

    fn col(&self) -> Res<Column> {
        Ok(self.sh().cols[self.ci()?].clone())
    }

    fn body(&self) -> u64 {
        // menu bar, header, status line
        self.height.saturating_sub(3).max(1) as u64
    }

    // ---------- background queries ----------

    /// Runs `f` on a worker connection while the screen shows progress; ^C interrupts it.
    fn bg<T: Send + 'static>(&mut self, what: &str, f: impl FnOnce(&Connection) -> duckdb::Result<T> + Send + 'static) -> Res<T> {
        // One long-lived worker connection, so session settings (SET ...) made on it stay.
        let c = match self.worker.take() {
            Some(c) => c,
            None => {
                let c = self.db.conn.try_clone().map_err(err)?;
                c.set_query_progress_tracking(true).map_err(err)?;
                c
            }
        };
        let int = c.interrupt_handle();
        let prog = c.progress_handle();
        let job = std::thread::spawn(move || {
            let r = f(&c);
            (c, r)
        });
        let start = Instant::now();
        let mut cancelled = false;
        while !job.is_finished() {
            if start.elapsed() > Duration::from_millis(200) {
                let p = prog.query_progress();
                let pct = p.percentage().filter(|_| p.is_available()).map(|p| format!(" {p:.0}%")).unwrap_or_default();
                let what = if cancelled { "cancelling" } else { what };
                self.busy = Some(format!("{what}…{pct}  (^C to cancel)"));
                self.draw();
            }
            match (self.events)(Duration::from_millis(100)) {
                Ev::Event(Event::Key(k)) if keyname(&k).as_deref() == Some("^C") => {
                    int.interrupt();
                    cancelled = true;
                }
                Ev::End => std::thread::sleep(Duration::from_millis(2)),
                Ev::Event(e) => self.pending.push_back(e),
                Ev::Timeout => {}
            }
        }
        self.busy = None;
        match job.join() {
            Ok((c, r)) => {
                self.worker = Some(c);
                r.map_err(|e| if cancelled { "cancelled".into() } else { e.to_string() })
            }
            Err(_) => Err("worker panicked".into()),
        }
    }

    fn bg_exec(&mut self, what: &str, sql: String) -> Res<()> {
        self.bg(what, move |c| c.execute_batch(&sql))
    }

    fn bg_rowid(&mut self, what: &str, sql: String) -> Res<Option<u64>> {
        self.bg(what, move |c| {
            let mut s = c.prepare(&sql)?;
            let mut r = s.query([])?;
            Ok(match r.next()? {
                Some(row) => Some(row.get::<_, i64>(0)? as u64),
                None => None,
            })
        })
    }

    /// Also returns the statement, for the sheet's SQL history.
    fn create(&mut self, what: &str, select: String) -> Res<(Rc<Table>, NewTable, String)> {
        let name = self.db.fresh_name();
        let (n, stmt) = (name.clone(), create_sql(&name, &select));
        let nt = self.bg(what, move |c| create_table(c, &n, &select))?;
        Ok((self.db.adopt(name), nt, stmt))
    }

    /// Records a statement that changed the current sheet.
    fn log(&mut self, stmt: String) {
        self.shm().history.push(stmt);
    }

    /// Like `create`, for a view reading the `deps` tables.
    fn create_view(&mut self, what: &str, select: String, deps: Vec<Rc<Table>>) -> Res<(Rc<Table>, NewTable, String)> {
        let name = self.db.fresh_name().replacen('t', "v", 1);
        let (n, stmt) = (name.clone(), view_sql(&name, &select));
        let nt = self.bg(what, move |c| crate::engine::create_view(c, &n, &select))?;
        Ok((self.db.adopt_view(name, deps), nt, stmt))
    }

    /// Creates a table and pushes it as a new sheet. `like` gives column settings to keep.
    fn push_new(&mut self, what: &str, name: String, select: String, kind: SheetKind, like: &[Column], history: Vec<String>) -> Res<()> {
        let made = self.create(what, select)?;
        self.push_made(made, name, kind, like, history)
    }

    /// Pushes a new sheet that is a view of `select` (no copy of the data).
    fn push_view(&mut self, what: &str, name: String, select: String, kind: SheetKind, like: &[Column], history: Vec<String>, deps: Vec<Rc<Table>>) -> Res<()> {
        let made = self.create_view(what, select, deps)?;
        self.push_made(made, name, kind, like, history)
    }

    fn push_made(&mut self, made: (Rc<Table>, NewTable, String), name: String, kind: SheetKind, like: &[Column], mut history: Vec<String>) -> Res<()> {
        let (table, nt, stmt) = made;
        history.push(stmt);
        self.next_id += 1;
        let mut cols = sync_cols(like, &nt.schema);
        if let SheetKind::Freq { keys, .. } = &kind {
            cols.iter_mut().take(keys.len()).for_each(|c| c.key = true);
        }
        let nsel = count_sel(&self.db.conn, &table.name).map_err(err)?;
        self.sheets.push(Sheet {
            id: self.next_id,
            name,
            table,
            cols,
            nrows: nt.nrows,
            nsel,
            kind,
            cur_row: 0,
            cur_col: 0,
            top: 0,
            left: 0,
            sort: vec![],
            undo: vec![],
            history,
            multiline: false,
            cache: None,
        });
        Ok(())
    }

    fn snap(&self) -> Undo {
        let s = self.sh();
        Undo::Snap { table: s.table.clone(), cols: s.cols.clone(), nrows: s.nrows, sort: s.sort.clone(), history: s.history.clone() }
    }

    fn push_undo(&mut self, u: Undo) {
        let s = self.shm();
        s.undo.push(u);
        if s.undo.len() > UNDO_LIMIT {
            s.undo.remove(0);
        }
    }

    /// Saves an undo step, then applies a change to the columns.
    fn change_cols(&mut self, f: impl FnOnce(&mut Sheet)) {
        let u = self.snap();
        self.push_undo(u);
        let s = self.shm();
        f(s);
        s.order_keys();
        s.clamp();
    }

    /// Replaces the sheet's table with `select` over it (rows in the new display order).
    fn replace_table(&mut self, what: &str, select: String) -> Res<()> {
        let (table, nt, stmt) = self.create(what, select)?;
        let u = self.snap();
        self.push_undo(u);
        self.log(stmt);
        let nsel = count_sel(&self.db.conn, &table.name).map_err(err)?;
        let s = self.shm();
        s.cols = sync_cols(&s.cols, &nt.schema);
        s.table = table;
        s.nrows = nt.nrows;
        s.nsel = nsel;
        s.cache = None;
        s.clamp();
        Ok(())
    }

    /// After an UPDATE of the current table.
    fn changed(&mut self) -> Res<()> {
        let n = count_sel(&self.db.conn, &self.sh().table.name).map_err(err)?;
        let s = self.shm();
        s.nsel = n;
        s.cache = None;
        Ok(())
    }

    // ---------- commands ----------

    pub fn exec(&mut self, cmd: &str) -> Res<()> {
        if !(self.sh().table.view && !VIEW_OK.contains(&cmd)) {
            return self.exec_on(cmd);
        }
        // Selections, edits, sorts... need a real table: turn the view into one first.
        self.replace_table("materializing the view", format!("SELECT * FROM {}", self.t()))?;
        let (id, mark, table) = (self.sh().id, self.sh().undo.len(), self.sh().table.clone());
        let res = self.exec_on(cmd);
        // One undo step back to the view, not two (the command's own snapshot is of the copy).
        if let Some(s) = self.sheets.iter_mut().find(|s| s.id == id) {
            if matches!(s.undo.get(mark), Some(Undo::Snap { table: t, .. }) if Rc::ptr_eq(t, &table)) {
                s.undo.remove(mark);
            }
        }
        res
    }

    fn exec_on(&mut self, cmd: &str) -> Res<()> {
        let body = self.body();
        match cmd {
            "go-down" => self.shm().cur_row += 1,
            "go-up" => self.shm().cur_row = self.sh().cur_row.saturating_sub(1),
            "go-left" => self.shm().cur_col = self.sh().cur_col.saturating_sub(1),
            "go-right" => self.shm().cur_col += 1,
            "page-down" => {
                let s = self.shm();
                s.cur_row += body;
                s.top += body;
                s.top = s.top.min(s.nrows.saturating_sub(body));
            }
            "page-up" => {
                let s = self.shm();
                s.cur_row = s.cur_row.saturating_sub(body);
                s.top = s.top.saturating_sub(body);
            }
            "go-top" => self.shm().cur_row = 0,
            "go-bottom" => self.shm().cur_row = u64::MAX,
            "go-leftmost" => self.shm().cur_col = 0,
            "go-rightmost" => self.shm().cur_col = usize::MAX,
            "go-row" => {
                let n = self.ask_num("go to row: ")?;
                self.shm().cur_row = n;
            }
            "go-col-number" => {
                let n = self.ask_num("go to column: ")?;
                self.shm().cur_col = n as usize;
            }
            "go-col-regex" => {
                let re = self.ask("column name regex: ", "")?;
                let re = regex::RegexBuilder::new(&re).case_insensitive(true).build().map_err(err)?;
                let s = self.sh();
                let vis = s.vis();
                let n = vis.len();
                let hit = (1..=n).map(|d| (s.cur_col + d) % n).find(|&j| re.is_match(&s.cols[vis[j]].name));
                match hit {
                    Some(j) => self.shm().cur_col = j,
                    None => return Err("no matching column".into()),
                }
            }
            "go-prev-value" | "go-next-value" => {
                let e = self.col()?.expr();
                let (t, r) = (self.t(), self.sh().cur_row);
                let (op, dir) = if cmd == "go-next-value" { (">", "") } else { ("<", "DESC") };
                let sql = format!(
                    "SELECT rowid FROM {t} WHERE rowid {op} {r} AND {e} IS DISTINCT FROM (SELECT {e} FROM {t} WHERE rowid = {r}) ORDER BY rowid {dir} LIMIT 1"
                );
                match self.bg_rowid("searching", sql)? {
                    Some(r) => self.shm().cur_row = r,
                    None => return Err("no different value".into()),
                }
            }
            "go-prev-selected" => self.find(q(SEL), false)?,
            "go-next-selected" => self.find(q(SEL), true)?,
            "search-col" | "search-col-back" | "search-all" | "search-all-back" => {
                let re = self.ask("search regex: ", "")?;
                let cols: Vec<Column> = if cmd.starts_with("search-all") {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let cond = cols.iter().map(|c| format!("regexp_matches(CAST({} AS VARCHAR), {}, 'i')", c.expr(), lit(&re))).collect::<Vec<_>>();
                if cond.is_empty() {
                    return Err("no visible column".into());
                }
                let cond = format!("({})", cond.join(" OR "));
                let fwd = !cmd.ends_with("back");
                self.search = Some((cond.clone(), fwd));
                self.find(cond, fwd)?;
            }
            "search-next" | "search-prev" => {
                let (cond, fwd) = self.search.clone().ok_or("no previous search")?;
                self.find(cond, fwd == (cmd == "search-next"))?;
            }
            "key-col" => {
                let i = self.ci()?;
                self.change_cols(|s| {
                    s.cols[i].key = !s.cols[i].key;
                    let name = s.cols[i].name.clone();
                    let key = s.cols[i].key;
                    // A new key goes after the existing ones, an old one first among the rest.
                    let c = s.cols.remove(i);
                    let at = s.cols.iter().filter(|c| c.key).count();
                    s.cols.insert(at, c);
                    s.cur_col = s.vis().iter().position(|&j| s.cols[j].name == name && s.cols[j].key == key).unwrap_or(0);
                });
            }
            "hide-col" => {
                let i = self.ci()?;
                self.change_cols(|s| s.cols[i].hidden = true);
            }
            "unhide-cols" => self.change_cols(|s| s.cols.iter_mut().for_each(|c| c.hidden = false)),
            "width-full" => {
                let (i, j) = (self.ci()?, self.sh().cur_col);
                let full = self.sh().full_width(j);
                let s = self.shm();
                s.cols[i].width = if s.cols[i].width == full { full.min(MAX_AUTO_WIDTH) } else { full };
            }
            "width-full-all" => {
                let s = self.shm();
                for (j, i) in s.vis().into_iter().enumerate() {
                    s.cols[i].width = s.full_width(j);
                }
            }
            "width-set" => {
                let i = self.ci()?;
                let w = self.ask_num("width: ")?;
                self.shm().cols[i].width = w.clamp(1, 1000) as u16;
            }
            "rename-col" => {
                let i = self.ci()?;
                let old = self.sh().cols[i].name.clone();
                let name = self.ask("rename column: ", &old)?;
                if name.is_empty() {
                    return Err("empty name".into());
                }
                if self.sh().cols.iter().enumerate().any(|(j, c)| j != i && c.name.eq_ignore_ascii_case(&name)) {
                    return Err(format!("a column is already named {name}"));
                }
                self.change_cols(|s| s.cols[i].name = name);
            }
            "add-col-expr" => {
                let e = self.ask("new column = (SQL expression) ", "")?;
                self.add_col_expr(e)?;
            }
            "move-col-left" | "move-col-right" => {
                let s = self.sh();
                let vis = s.vis();
                let j = s.cur_col;
                let k = if cmd == "move-col-left" { j.checked_sub(1) } else { Some(j + 1).filter(|&k| k < vis.len()) };
                let Some(k) = k else { return Ok(()) };
                let (a, b) = (vis[j], vis[k]);
                if s.cols[a].key != s.cols[b].key {
                    return Err("key columns stay before the others".into());
                }
                self.change_cols(|s| {
                    s.cols.swap(a, b);
                    s.cur_col = k;
                });
            }
            "type-int" | "type-float" | "type-currency" | "type-date" | "type-string" | "type-reset" => {
                let i = self.ci()?;
                let cast = match cmd {
                    "type-int" => Some(Cast::Int),
                    "type-float" => Some(Cast::Float),
                    "type-currency" => Some(Cast::Currency),
                    "type-date" => Some(Cast::Date),
                    "type-string" => Some(Cast::Str),
                    _ => None,
                };
                self.change_cols(|s| {
                    s.cols[i].cast = cast;
                    s.cols[i].width = 0;
                });
            }
            "expand-col" => self.expand()?,
            "add-aggregator" => {
                let i = self.ci()?;
                let a = self.ask(&format!("aggregator ({AGGREGATORS}): "), "")?;
                agg_sql(&a, "x").ok_or(format!("unknown aggregator {a}"))?;
                self.change_cols(|s| {
                    let aggs = &mut s.cols[i].aggs;
                    match aggs.iter().position(|x| *x == a) {
                        Some(p) => drop(aggs.remove(p)),
                        None => aggs.push(a),
                    }
                });
                let c = self.col()?;
                self.msg(format!("{} aggregators: {}", c.name, c.aggs.join(" ")));
            }
            "show-aggregate" => {
                let c = self.col()?;
                let a = self.ask(&format!("aggregate ({AGGREGATORS}): "), "")?;
                let e = agg_sql(&a, &c.expr()).ok_or(format!("unknown aggregator {a}"))?;
                let sql = format!("SELECT CAST({e} AS VARCHAR) FROM {}", self.t());
                let v: Option<String> = self.bg("aggregating", move |c| c.query_row(&sql, [], |r| r.get(0)))?;
                self.msg(format!("{a} of {} = {}", c.name, v.unwrap_or_else(|| "null".into())));
            }
            "sort-asc" | "sort-desc" | "sort-add-asc" | "sort-add-desc" | "sort-keys-asc" | "sort-keys-desc" => {
                let desc = cmd.ends_with("desc");
                let mut sort = if cmd.starts_with("sort-add") { self.sh().sort.clone() } else { vec![] };
                if cmd.starts_with("sort-keys") {
                    let s = self.sh();
                    sort.extend(s.vis().iter().filter(|&&i| s.cols[i].key).map(|&i| (s.cols[i].expr(), desc)));
                    if sort.is_empty() {
                        return Err("no key columns".into());
                    }
                } else {
                    sort.push((self.col()?.expr(), desc));
                }
                let order: Vec<String> = sort.iter().map(|(e, d)| format!("{e} {} NULLS LAST", if *d { "DESC" } else { "ASC" })).collect();
                self.replace_table("sorting", format!("SELECT * FROM {} ORDER BY {}, rowid", self.t(), order.join(", ")))?;
                let s = self.shm();
                // widen sorted columns that have an automatic width, for the arrow
                for c in s.cols.iter_mut().filter(|c| sort.iter().any(|(e, _)| *e == c.expr())) {
                    if c.width <= MAX_AUTO_WIDTH {
                        c.width = 0;
                    }
                }
                s.sort = sort;
            }
            "select-row" | "toggle-row" | "unselect-row" => {
                let v = match cmd {
                    "select-row" => "true".into(),
                    "unselect-row" => "false".into(),
                    _ => format!("NOT {}", q(SEL)),
                };
                let r = self.sh().cur_row;
                let stmt = format!("UPDATE {} SET {} = {v} WHERE rowid = {r};", self.t(), q(SEL));
                self.db.conn.execute_batch(&stmt).map_err(err)?;
                self.log(stmt);
                self.changed()?;
                self.shm().cur_row += 1;
            }
            "select-all" => self.select("true", "true")?,
            "unselect-all" => self.select("false", "true")?,
            "toggle-all" => self.select(&format!("NOT {}", q(SEL)), "true")?,
            "select-regex" | "unselect-regex" | "select-regex-all" | "unselect-regex-all" => {
                let re = self.ask(if cmd.starts_with("un") { "unselect regex: " } else { "select regex: " }, "")?;
                let cols: Vec<Column> = if cmd.ends_with("all") {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let cond: Vec<String> = cols.iter().map(|c| format!("regexp_matches(CAST({} AS VARCHAR), {}, 'i')", c.expr(), lit(&re))).collect();
                if cond.is_empty() {
                    return Err("no visible column".into());
                }
                self.select(if cmd.starts_with("un") { "false" } else { "true" }, &cond.join(" OR "))?;
            }
            "select-equal" | "select-equal-row" => {
                let cols: Vec<Column> = if cmd == "select-equal-row" {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let (t, r) = (self.t(), self.sh().cur_row);
                let cond: Vec<String> =
                    cols.iter().map(|c| format!("{e} IS NOT DISTINCT FROM (SELECT {e} FROM {t} WHERE rowid = {r})", e = c.expr())).collect();
                if cond.is_empty() {
                    return Err("no visible column".into());
                }
                self.select("true", &cond.join(" AND "))?;
            }
            "select-expr" | "unselect-expr" => {
                let un = cmd.starts_with("un");
                let e = self.ask(if un { "unselect where (SQL): " } else { "select where (SQL): " }, "")?;
                self.select(if un { "false" } else { "true" }, &format!("({e})"))?;
            }
            "open-selected" | "open-selected-copy" | "open-copy" => {
                let all = cmd == "open-copy";
                if !all && self.sh().nsel == 0 {
                    return Err("no rows selected".into());
                }
                let s = self.sh();
                let w = if all { String::new() } else { format!(" WHERE {}", q(SEL)) };
                let name = format!("{}_{}", s.name, if all { "copy" } else { "selected" });
                let (cols, history, src) = (s.cols.clone(), s.history.clone(), s.table.clone());
                let kind = SheetKind::Data { source: None };
                if cmd == "open-selected" {
                    let select = format!("{}{w}", copy_select(&src.name));
                    self.push_view("opening", name, select, kind, &cols, history, vec![src])?;
                    self.msg("view of the selected rows: it follows their selection; z\" makes a copy instead");
                } else {
                    let select = format!("{}{w}{}", copy_select(&src.name), src.order());
                    self.push_new("copying", name, select, kind, &cols, history)?;
                }
            }
            "edit-cell" => {
                let (c, base) = self.editable_col()?;
                let old = self.base_value(&base)?;
                let v = self.ask(&format!("{}: ", c.name), old.as_deref().unwrap_or(""))?;
                self.set_current_cell(Some(v))?;
            }
            "edit-selected" => {
                let (c, _) = self.editable_col()?;
                if self.sh().nsel == 0 {
                    return Err("no rows selected".into());
                }
                let v = self.ask(&format!("set {} of selected rows to: ", c.name), "")?;
                self.set_selected_cells(Some(v))?;
            }
            "yank-cell" => {
                let v = self.cell_value()?;
                self.msg(format!("copied {}", v.as_deref().unwrap_or("null")));
                self.cell_clip = Some(v);
            }
            "paste-cell" | "paste-cell-selected" => {
                let v = self.cell_clip.clone().ok_or("no cell copied (zy copies one)")?;
                if cmd == "paste-cell" { self.set_current_cell(v)? } else { self.set_selected_cells(v)? }
            }
            "syspaste-cell" | "syspaste-selected" => {
                let text = self.sys_paste()?;
                let v = text.strip_suffix('\n').unwrap_or(&text).to_string();
                if cmd == "syspaste-cell" { self.set_current_cell(Some(v))? } else { self.set_selected_cells(Some(v))? }
            }
            "syscopy-cell" => {
                let v = self.cell_value()?.unwrap_or_default();
                self.sys_copy(&v)?;
                self.msg("copied the cell to the system clipboard");
            }
            "syscopy-row" | "syscopy-selected" | "syscopy-column" => {
                let s = self.sh();
                let cols: Vec<String> = if cmd == "syscopy-column" {
                    vec![self.col()?.aliased()]
                } else {
                    s.vis().iter().map(|&i| s.cols[i].aliased()).collect()
                };
                if cols.is_empty() {
                    return Err("no visible column".into());
                }
                let rows = if cmd == "syscopy-row" {
                    if s.table.view { format!(" LIMIT 1 OFFSET {}", s.cur_row) } else { format!(" WHERE rowid = {}", s.cur_row) }
                } else if s.nsel == 0 {
                    return Err("no rows selected".into());
                } else {
                    format!(" WHERE {}{}", q(SEL), s.table.order())
                };
                let select = format!("SELECT {} FROM {}{rows}", cols.join(", "), s.table.q());
                // Rows as tab-separated text with a header, like VisiData; a column: one value per line.
                let header = cmd != "syscopy-column";
                let tmp = std::env::temp_dir().join(format!("rustydata-clip-{}.tsv", std::process::id()));
                let sql = format!("COPY ({select}) TO {} (FORMAT csv, DELIMITER '\t', HEADER {header})", lit(&tmp.to_string_lossy()));
                self.bg_exec("copying", sql)?;
                let text = std::fs::read_to_string(&tmp).map_err(err);
                let _ = std::fs::remove_file(&tmp);
                let text = text?;
                let n = text.lines().count().saturating_sub(header as usize);
                self.sys_copy(&text)?;
                self.msg(format!("copied {n} {} to the system clipboard", if cmd == "syscopy-column" { "values" } else { "rows" }));
            }
            "delete-row" | "delete-selected" => {
                let w = if cmd == "delete-row" { format!("rowid = {}", self.sh().cur_row) } else { q(SEL) };
                if self.sh().nrows == 0 || (cmd == "delete-selected" && self.sh().nsel == 0) {
                    return Err("nothing to delete".into());
                }
                self.yank(&w)?;
                let n = self.sh().nrows;
                self.replace_table("deleting", format!("SELECT * FROM {} WHERE NOT ({w}) ORDER BY rowid", self.t()))?;
                let d = n - self.sh().nrows;
                self.msg(format!("deleted {d} rows"));
            }
            "yank-row" | "yank-selected" => {
                let w = if cmd == "yank-row" { format!("rowid = {}", self.sh().cur_row) } else { q(SEL) };
                let n = self.yank(&w)?;
                self.msg(format!("copied {n} rows"));
            }
            "paste-after" | "paste-before" => {
                let (clip, h) = self.clip.clone().ok_or("clipboard is empty")?;
                let s = self.shm();
                for stmt in h {
                    if !s.history.contains(&stmt) {
                        s.history.push(stmt);
                    }
                }
                self.paste(&clip.q(), "rowid", cmd == "paste-after")?;
            }
            "add-row" => self.paste(&format!("(SELECT false AS {})", q(SEL)), "0", true)?,
            "add-rows" => {
                let n = self.ask_num("add rows: ")?;
                self.paste(&format!("(SELECT false AS {} FROM range({n}))", q(SEL)), "0", true)?;
            }
            "dive" => self.dive(false, false)?,
            "dive-copy" => self.dive(false, true)?,
            "dive-selected" => self.dive(true, false)?,
            "freq-col" | "freq-keys" => self.freq(cmd == "freq-keys")?,
            "describe" => {
                let s = self.sh();
                let cols: Vec<String> = s.vis().iter().map(|&i| s.cols[i].aliased()).collect();
                if cols.is_empty() {
                    return Err("no visible column".into());
                }
                let select = format!("SELECT *, false AS {} FROM (SUMMARIZE (SELECT {} FROM {}))", q(SEL), cols.join(", "), s.table.q());
                let name = format!("{}_describe", s.name);
                self.push_new("describing", name, select, SheetKind::Meta, &[], self.sh().history.clone())?;
            }
            "columns-sheet" => {
                let s = self.sh();
                let rows: Vec<Vec<String>> = s
                    .cols
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let src = match &c.src {
                            Src::Base(b) => b.clone(),
                            Src::Expr(e) => e.clone(),
                        };
                        let ty = match c.cast {
                            Some(_) => format!("{:?}", c.kind()).to_lowercase(),
                            None => c.ty.clone(),
                        };
                        vec![i.to_string(), c.name.clone(), ty, c.width.to_string(), c.hidden.to_string(), c.key.to_string(), c.aggs.join(" "), src]
                    })
                    .collect();
                let select = values_select(&["#", "name", "type", "width", "hidden", "key", "aggregators", "source"], &rows);
                let (name, id) = (format!("{}_columns", s.name), s.id);
                self.push_new("listing", name, select, SheetKind::Columns { parent: id }, &[], vec![])?;
                self.shm().cols[0].hidden = true;
            }
            "sheets-sheet" => {
                let rows: Vec<Vec<String>> =
                    self.sheets.iter().map(|s| vec![s.id.to_string(), s.name.clone(), s.nrows.to_string(), s.cols.len().to_string()]).collect();
                let select = values_select(&["id", "name", "rows", "columns"], &rows);
                self.push_new("listing", "sheets".into(), select, SheetKind::Sheets, &[], vec![])?;
                self.shm().cols[0].hidden = true;
            }
            "pivot" => self.pivot()?,
            "melt" => self.melt()?,
            "join" => self.join()?,
            "open-file" => {
                let p = self.ask("open: ", "")?;
                self.open(&p)?;
            }
            "save" => self.save()?,
            "reload" => {
                let SheetKind::Data { source: Some(src) } = &self.sh().kind else { return Err("this sheet has no file to reload".into()) };
                let select = format!("SELECT *, false AS {} FROM {src}", q(SEL));
                self.replace_table("reloading", select)?;
                let cols = sync_cols(&[], &schema(&self.db.conn, &self.sh().table.name).map_err(err)?);
                let s = self.shm();
                s.sort.clear();
                s.cols = cols;
                self.msg("reloaded");
            }
            "undo" => {
                let u = self.shm().undo.pop().ok_or("nothing to undo")?;
                match u {
                    Undo::Snap { table, cols, nrows, sort, history } => {
                        let s = self.shm();
                        (s.table, s.cols, s.nrows, s.sort, s.history) = (table, cols, nrows, sort, history);
                        s.clamp();
                        self.changed()?;
                    }
                    Undo::Cell { row, base, ty, old } => self.set_cell(row, &base, &ty, old)?,
                }
                self.msg("undone");
            }
            "info" => {
                let s = self.sh();
                let msg = format!(
                    "{}: {} rows, {} columns ({} hidden), {} selected, table {}",
                    s.name,
                    s.nrows,
                    s.cols.len(),
                    s.cols.iter().filter(|c| c.hidden).count(),
                    s.nsel,
                    s.table.name
                );
                self.msg(msg);
            }
            "show-sql" => {
                let s = self.sh();
                let rows: Vec<Vec<String>> = self.setup.iter().cloned().chain(s.sql_lines()).enumerate().map(|(i, l)| vec![(i + 1).to_string(), l]).collect();
                let name = format!("{}_sql", s.name);
                self.push_new("listing", name, values_select(&["step", "sql"], &rows), SheetKind::Meta, &[], vec![])?;
                let w = self.term.size().map(|s| s.width).unwrap_or(80);
                self.shm().cols[1].width = w.saturating_sub(6).max(20);
            }
            "toggle-multiline" => {
                let s = self.shm();
                s.multiline = !s.multiline;
                let on = s.multiline;
                self.msg(if on { "multiline rows" } else { "one line per row" });
            }
            "sql" => {
                let sql = self.ask("SQL: ", "")?;
                self.run_sql(&sql)?;
            }
            "load-extension" => self.open_extensions(None)?,
            "help" => {
                let rows: Vec<Vec<String>> = COMMANDS.iter().map(|(k, c, h)| vec![k.to_string(), c.to_string(), h.to_string()]).collect();
                let select = values_select(&["keys", "command", "description"], &rows);
                self.push_new("listing", "help".into(), select, SheetKind::Meta, &[], vec![])?;
            }
            "quit-sheet" => drop(self.sheets.pop()),
            "quit-all" => self.quit = true,
            _ => return Err(format!("unknown command {cmd}")),
        }
        if let Some(s) = self.sheets.last_mut() {
            s.clamp();
        }
        Ok(())
    }

    /// Adds a column computed by `e`, after the cursor column.
    fn add_col_expr(&mut self, e: String) -> Res<()> {
        let t = self.t();
        let ty: String = self
            .db
            .conn
            .query_row(&format!("SELECT column_type FROM (DESCRIBE SELECT ({e}) FROM {t})"), [], |r| r.get(0))
            .map_err(err)?;
        let at = self.ci().map(|i| i + 1).unwrap_or(self.sh().cols.len());
        let mut name = e.clone();
        while self.sh().cols.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
            name.push('_');
        }
        let col = Column { name, src: Src::Expr(e), ty, ..Column::base("", "") };
        self.change_cols(|s| {
            let at = at.max(s.cols.iter().filter(|c| c.key).count());
            s.cols.insert(at, col);
            s.cur_col = s.vis().iter().position(|&j| j == at).unwrap_or(s.cur_col);
        });
        Ok(())
    }

    /// The cursor column and its table column, if it can be edited.
    fn editable_col(&self) -> Res<(Column, String)> {
        let c = self.col()?;
        match &c.src {
            Src::Base(b) => {
                let b = b.clone();
                Ok((c, b))
            }
            Src::Expr(_) => Err("computed columns cannot be edited".into()),
        }
    }

    /// Stored value of column `base` on the cursor row.
    fn base_value(&self, base: &str) -> Res<Option<String>> {
        let (t, r) = (self.t(), self.sh().cur_row);
        if r >= self.sh().nrows {
            return Err("no row".into());
        }
        self.db.conn.query_row(&format!("SELECT CAST({} AS VARCHAR) FROM {t} WHERE rowid = {r}", q(base)), [], |x| x.get(0)).map_err(err)
    }

    /// Displayed value of the cursor cell (works on views too).
    fn cell_value(&self) -> Res<Option<String>> {
        let s = self.sh();
        let c = self.col()?;
        let rows = fetch(&self.db.conn, &s.table.name, s.table.view, &[&c], s.cur_row, s.cur_row + 1).map_err(err)?;
        rows.into_iter().next().map(|r| r.cells.into_iter().next().flatten()).ok_or_else(|| "no row".to_string())
    }

    /// Sets the cursor cell (None: NULL), undoable.
    fn set_current_cell(&mut self, v: Option<String>) -> Res<()> {
        let (c, base) = self.editable_col()?;
        let old = self.base_value(&base)?;
        let r = self.sh().cur_row;
        self.set_cell(r, &base, &c.ty, v)?;
        self.push_undo(Undo::Cell { row: r, base, ty: c.ty, old });
        Ok(())
    }

    /// Sets the cursor column of every selected row (None: NULL).
    fn set_selected_cells(&mut self, v: Option<String>) -> Res<()> {
        let (c, base) = self.editable_col()?;
        if self.sh().nsel == 0 {
            return Err("no rows selected".into());
        }
        let val = v.map(|v| value_sql(&v, &c.ty)).unwrap_or_else(|| "NULL".into());
        let sql = format!(
            "SELECT * REPLACE (CASE WHEN {s} THEN {val} ELSE {b} END AS {b}) FROM {} ORDER BY rowid",
            self.t(),
            s = q(SEL),
            b = q(&base)
        );
        self.replace_table("editing", sql)
    }

    /// Copies to the system clipboard: RUSTYDATA_COPY, else wl-copy / xclip / xsel / pbcopy,
    /// else the terminal itself through the OSC 52 escape sequence.
    fn sys_copy(&mut self, text: &str) -> Res<()> {
        if let Some(cmd) = &self.clip_copy {
            return pipe_to(&["sh", "-c", cmd], text).map_err(|e| format!("{cmd}: {e}"));
        }
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let tools: [&[&str]; 4] = [&["wl-copy"], &["xclip", "-selection", "clipboard"], &["xsel", "--clipboard", "--input"], &["pbcopy"]];
        for tool in tools.iter().filter(|t| wayland || t[0] != "wl-copy") {
            if pipe_to(tool, text).is_ok() {
                return Ok(());
            }
        }
        use std::io::Write;
        let mut out = std::io::stdout();
        write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes())).and_then(|_| out.flush()).map_err(err)
    }

    /// Reads the system clipboard: RUSTYDATA_PASTE, else wl-paste / xclip / xsel / pbpaste.
    fn sys_paste(&mut self) -> Res<String> {
        let custom: Vec<String>;
        let tools: Vec<Vec<&str>> = match &self.clip_paste {
            Some(cmd) => {
                custom = vec!["sh".into(), "-c".into(), cmd.clone()];
                vec![custom.iter().map(String::as_str).collect()]
            }
            None => vec![
                vec!["wl-paste", "--no-newline"],
                vec!["xclip", "-selection", "clipboard", "-o"],
                vec!["xsel", "--clipboard", "--output"],
                vec!["pbpaste"],
            ],
        };
        for tool in &tools {
            if let Ok(out) = std::process::Command::new(tool[0]).args(&tool[1..]).stderr(std::process::Stdio::null()).output() {
                if out.status.success() {
                    return String::from_utf8(out.stdout).map_err(|_| "the clipboard is not text".into());
                }
            }
        }
        Err("cannot read the system clipboard: install wl-clipboard or xclip, or set RUSTYDATA_PASTE".into())
    }

    /// Sheet of DuckDB functions (of one extension, or all); Enter uses one on the sheet below.
    pub fn open_functions(&mut self, ext: Option<&str>) -> Res<()> {
        let parent = self.sheets.last().map(|s| s.id).unwrap_or(0);
        let filter = ext.map(|e| format!(" AND extension_name = {}", lit(e))).unwrap_or_default();
        let select = format!(
            "SELECT function_name AS function, coalesce(extension_name, '') AS extension, function_type AS type, \
               function_name || '(' || array_to_string(list_transform(range(coalesce(len(parameters), 0)), \
                 lambda i: coalesce(parameters[i + 1], '?') || coalesce(' ' || parameter_types[i + 1], '')), ', ') || ')' AS signature, \
               return_type AS returns, description, array_to_string(examples, '  ') AS examples, false AS {} \
             FROM duckdb_functions() \
             WHERE database_name = 'system' AND schema_name = 'main' \
               AND function_type IN ('scalar', 'aggregate', 'macro', 'table', 'table_macro') \
               AND NOT starts_with(function_name, '__'){filter} \
             ORDER BY function_name, signature",
            q(SEL)
        );
        let name = format!("{}_functions", ext.unwrap_or("all"));
        self.push_new("listing functions", name, select, SheetKind::Functions { parent }, &[], vec![])?;
        let s = self.shm();
        s.cols[0].key = true;
        if s.nrows == 0 {
            self.msg("no functions found");
        }
        Ok(())
    }

    fn ask(&mut self, label: &str, init: &str) -> Res<String> {
        self.prompt(label, init).ok_or_else(|| "cancelled".to_string())
    }

    fn ask_num(&mut self, label: &str) -> Res<u64> {
        let v = self.ask(label, "")?;
        v.trim().parse().map_err(|_| format!("not a number: {v}"))
    }

    /// Moves to the next (or previous) row matching `cond`, wrapping around.
    fn find(&mut self, cond: String, fwd: bool) -> Res<()> {
        let (t, r) = (self.t(), self.sh().cur_row);
        let order = if fwd { format!("(rowid <= {r}), rowid") } else { format!("(rowid >= {r}), rowid DESC") };
        let sql = format!("SELECT rowid FROM {t} WHERE {cond} ORDER BY {order} LIMIT 1");
        match self.bg_rowid("searching", sql)? {
            Some(r) => {
                self.shm().cur_row = r;
                Ok(())
            }
            None => Err("no match".into()),
        }
    }

    fn select(&mut self, value: &str, cond: &str) -> Res<()> {
        let before = self.sh().nsel;
        let stmt = format!("UPDATE {} SET {} = {value} WHERE {cond};", self.t(), q(SEL));
        self.bg_exec("selecting", stmt.clone())?;
        self.log(stmt);
        self.changed()?;
        let n = self.sh().nsel;
        let d = n as i64 - before as i64;
        self.msg(format!("{} {} rows, {n} selected", if d >= 0 { "selected" } else { "unselected" }, d.abs()));
        Ok(())
    }

    fn set_cell(&mut self, row: u64, base: &str, ty: &str, v: Option<String>) -> Res<()> {
        let val = match v {
            Some(v) => value_sql(&v, ty),
            None => "NULL".into(),
        };
        let stmt = format!("UPDATE {} SET {} = {val} WHERE rowid = {row};", self.t(), q(base));
        self.db.conn.execute_batch(&stmt).map_err(err)?;
        self.log(stmt);
        self.changed()
    }

    fn yank(&mut self, cond: &str) -> Res<u64> {
        let select = format!("{} WHERE {cond} ORDER BY rowid", copy_select(&self.sh().table.name));
        let (t, nt, stmt) = self.create("copying", select)?;
        let mut h = self.sh().history.clone();
        h.push(stmt);
        self.clip = Some((t, h));
        Ok(nt.nrows)
    }

    /// Inserts the rows of `rows` (ordered by `order`) after or before the cursor row.
    fn paste(&mut self, rows: &str, order: &str, after: bool) -> Res<()> {
        let (t, r) = (self.t(), self.sh().cur_row);
        let empty = self.sh().nrows == 0;
        let (a, b) = if after && !empty { ("<=", ">") } else { ("<", ">=") };
        let sql = format!(
            "SELECT * EXCLUDE (__k1, __k2) FROM (\
               SELECT *, 0 AS __k1, rowid AS __k2 FROM {t} WHERE rowid {a} {r} \
               UNION ALL BY NAME SELECT *, 1 AS __k1, {order} AS __k2 FROM {rows} \
               UNION ALL BY NAME SELECT *, 2 AS __k1, rowid AS __k2 FROM {t} WHERE rowid {b} {r}) \
             ORDER BY __k1, __k2"
        );
        let n = self.sh().nrows;
        self.replace_table("pasting", sql)?;
        let added = self.sh().nrows - n;
        if after && !empty {
            self.shm().cur_row += 1;
        }
        self.msg(format!("added {added} rows"));
        Ok(())
    }

    fn expand(&mut self) -> Res<()> {
        let (i, c) = (self.ci()?, self.col()?);
        let (e, t) = (c.expr(), self.t());
        let new: Vec<Column> = match c.kind() {
            Kind::Struct => {
                let sql = format!("SELECT column_name, column_type FROM (DESCRIBE SELECT unnest({e}) FROM {t})");
                let fields: Vec<(String, String)> = self.bg("expanding", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())?;
                fields
                    .into_iter()
                    .map(|(f, ty)| Column { name: format!("{}.{f}", c.name), src: Src::Expr(format!("struct_extract({e}, {})", lit(&f))), ty, ..Column::base("", "") })
                    .collect()
            }
            Kind::List => {
                const MAX: i64 = 100;
                let sql = format!("SELECT coalesce(max(len({e})), 0), (SELECT column_type FROM (DESCRIBE SELECT ({e})[1] FROM {t})) FROM {t}");
                let (n, ty): (i64, String) = self.bg("expanding", move |c| c.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?))))?;
                if n > MAX {
                    self.msg(format!("expanding the first {MAX} of {n} items"));
                }
                (1..=n.min(MAX)).map(|k| Column { name: format!("{}[{k}]", c.name), src: Src::Expr(format!("({e})[{k}]")), ty: ty.clone(), ..Column::base("", "") }).collect()
            }
            // JSON, or text holding JSON: one column per object key, else per array position.
            Kind::Json | Kind::Str => {
                const MAX: usize = 200;
                let j = if c.kind() == Kind::Json { e.clone() } else { format!("TRY_CAST({e} AS JSON)") };
                // keys in order of first appearance
                let sql = format!(
                    "SELECT ks[i + 1] AS k FROM (SELECT json_keys({j}) AS ks, row_number() OVER () AS rn FROM {t} \
                     WHERE json_type({j}) = 'OBJECT'), unnest(range(len(ks))) AS u(i) \
                     GROUP BY k ORDER BY min(rn * 1000000 + i) LIMIT {}",
                    MAX + 1
                );
                let mut keys: Vec<String> = self.bg("expanding", move |c| c.prepare(&sql)?.query_map([], |r| r.get(0))?.collect())?;
                if keys.len() > MAX {
                    keys.truncate(MAX);
                    self.msg(format!("expanding the first {MAX} keys"));
                }
                let json_col = |name: String, path: String| Column { name, src: Src::Expr(format!("json_extract({j}, {})", lit(&path))), ty: "JSON".into(), ..Column::base("", "") };
                if !keys.is_empty() {
                    keys.into_iter().map(|k| json_col(format!("{}.{k}", c.name), json_pointer(&k))).collect()
                } else {
                    let sql = format!("SELECT CAST(coalesce(max(json_array_length({j})), 0) AS BIGINT) FROM {t} WHERE json_type({j}) = 'ARRAY'");
                    let n: i64 = self.bg("expanding", move |c| c.query_row(&sql, [], |r| r.get(0)))?;
                    if n == 0 {
                        return Err("only struct, list and JSON columns can be expanded".into());
                    }
                    if n > MAX as i64 {
                        self.msg(format!("expanding the first {MAX} of {n} items"));
                    }
                    (1..=n.min(MAX as i64)).map(|k| json_col(format!("{}[{k}]", c.name), format!("/{}", k - 1))).collect()
                }
            }
            _ => return Err("only struct, list and JSON columns can be expanded".into()),
        };
        self.change_cols(|s| {
            s.cols[i].hidden = true;
            let key = s.cols[i].key;
            for (k, mut col) in new.into_iter().enumerate() {
                col.key = key;
                s.cols.insert(i + 1 + k, col);
            }
        });
        Ok(())
    }

    /// VisiData's zEnter: the cursor cell (JSON object or array, struct, list) as a sheet.
    /// An object gives key/value rows, an array one row per element; values stay JSON.
    fn open_cell(&mut self) -> Res<()> {
        let c = self.col()?;
        let e = c.expr();
        let json = match c.kind() {
            Kind::Struct | Kind::List => format!("to_json({e})"),
            Kind::Json => e,
            _ => format!("TRY_CAST({e} AS JSON)"),
        };
        let s = self.sh();
        let raw = Column { name: "v".into(), src: Src::Expr(format!("CAST({json} AS VARCHAR)")), ty: "VARCHAR".into(), ..Column::base("", "") };
        let rows = fetch(&self.db.conn, &s.table.name, s.table.view, &[&raw], s.cur_row, s.cur_row + 1).map_err(err)?;
        let text = rows.into_iter().next().and_then(|r| r.cells.into_iter().next().flatten());
        let not_nested = || "this cell is not a JSON object or array, a struct or a list".to_string();
        let text = text.ok_or_else(not_nested)?;
        let json_type = |j: &str| -> Res<Option<String>> { self.db.conn.query_row(&format!("SELECT json_type({j})"), [], |r| r.get(0)).map_err(|_| not_nested()) };
        let mut j = format!("{}::JSON", lit(&text));
        let mut ty = json_type(&j)?;
        if ty.as_deref() == Some("VARCHAR") {
            // A JSON string whose text is JSON itself (a text column holding JSON): unwrap it once.
            let inner: Option<String> = self.db.conn.query_row(&format!("SELECT json_extract_string({j}, '$')"), [], |r| r.get(0)).map_err(err)?;
            if let Some(inner) = inner {
                let ij = format!("TRY_CAST({} AS JSON)", lit(&inner));
                if let Ok(t @ Some(_)) = json_type(&ij) {
                    (j, ty) = (ij, t);
                }
            }
        }
        let select = match ty.as_deref() {
            Some("OBJECT") => format!(
                // unnest in the select list keeps the keys in document order
                "SELECT k AS key, json_extract(j, '/' || replace(replace(k, '~', '~0'), '/', '~1')) AS value, false AS {} \
                 FROM (SELECT j, unnest(json_keys(j)) AS k FROM (SELECT {j} AS j))",
                q(SEL)
            ),
            Some("ARRAY") => format!("SELECT unnest(json_extract({j}, '$[*]')) AS value, false AS {}", q(SEL)),
            _ => return Err(not_nested()),
        };
        let name = format!("{}[{}].{}", s.name, s.cur_row, c.name);
        let history = s.history.clone();
        self.push_new("opening", name, select, SheetKind::Data { source: None }, &[], history)
    }

    fn freq(&mut self, keys: bool) -> Res<()> {
        let s = self.sh();
        let kcols: Vec<Column> = if keys {
            s.vis().iter().filter(|&&i| s.cols[i].key).map(|&i| s.cols[i].clone()).collect()
        } else {
            vec![self.col()?]
        };
        if kcols.is_empty() {
            return Err("no key columns".into());
        }
        let aggs: Vec<(String, String)> = s
            .vis()
            .iter()
            .map(|&i| &s.cols[i])
            .filter(|c| !kcols.iter().any(|k| k.name == c.name))
            .flat_map(|c| c.aggs.iter().map(move |a| (format!("{a}_{}", c.name), agg_sql(a, &c.expr()).unwrap())))
            .collect();
        let mut names: Vec<String> = kcols.iter().map(|c| c.name.clone()).chain(["count", "percent", "histogram"].map(String::from)).collect();
        names.extend(aggs.iter().map(|a| a.0.clone()));
        dedupe(&mut names);
        let k = kcols.len();
        let mut sel: Vec<String> = kcols.iter().zip(&names).map(|(c, n)| format!("{} AS {}", c.expr(), q(n))).collect();
        sel.push(format!("count(*) AS {}", q(&names[k])));
        sel.push(format!("CAST(round(100.0 * count(*) / sum(count(*)) OVER (), 2) AS DOUBLE) AS {}", q(&names[k + 1])));
        sel.push(format!("repeat({}, CAST(ceil(50.0 * count(*) / max(count(*)) OVER ()) AS INTEGER)) AS {}", lit(self.glyphs.hist), q(&names[k + 2])));
        sel.extend(aggs.iter().zip(&names[k + 3..]).map(|((_, e), n)| format!("{e} AS {}", q(n))));
        sel.push(format!("false AS {}", q(SEL)));
        let groups: Vec<String> = (1..=k).map(|i| i.to_string()).collect();
        let select = format!(
            "SELECT {} FROM {} GROUP BY {g} ORDER BY {} DESC, {g}",
            sel.join(", "),
            s.table.q(),
            q(&names[k]),
            g = groups.join(", ")
        );
        let label: Vec<&str> = kcols.iter().map(|c| c.name.as_str()).collect();
        let name = format!("{}_{}_freq", s.name, label.join("_"));
        let kind = SheetKind::Freq { src: s.table.clone(), src_cols: s.cols.clone(), keys: kcols.iter().map(|c| c.expr()).collect(), names: names[..k].to_vec() };
        self.push_new("counting", name, select, kind, &[], self.sh().history.clone())
    }

    /// `copy`: make a table instead of a view where the result would be a view.
    fn dive(&mut self, selected: bool, copy: bool) -> Res<()> {
        let s = self.sh();
        let (t, r) = (s.table.q(), s.cur_row);
        if s.nrows == 0 {
            return Err("no rows".into());
        }
        match &s.kind {
            SheetKind::Freq { src, src_cols, keys, names } => {
                let fsel: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("{} AS __f{i}", q(n))).collect();
                let cond: Vec<String> = keys.iter().enumerate().map(|(i, e)| format!("{e} IS NOT DISTINCT FROM f.__f{i}")).collect();
                let which = if selected { q(SEL) } else { format!("rowid = {r}") };
                let select = format!(
                    "{} WHERE EXISTS (SELECT 1 FROM (SELECT {} FROM {t} WHERE {which}) f WHERE {}){}",
                    copy_select(&src.name),
                    fsel.join(", "),
                    cond.join(" AND "),
                    if copy { src.order() } else { "" }
                );
                let name = format!("{}_{}", s.name, if selected { "selected".into() } else { r.to_string() });
                let (cols, history, src) = (src_cols.clone(), s.history.clone(), src.clone());
                let kind = SheetKind::Data { source: None };
                if copy {
                    self.push_new("filtering", name, select, kind, &cols, history)
                } else {
                    // the view reads this frequency table too (its bins, or its selection)
                    let freq = s.table.clone();
                    self.push_view("filtering", name, select, kind, &cols, history, vec![src, freq])
                }
            }
            SheetKind::Functions { parent } => {
                let get = |c: &str| -> Res<String> {
                    self.db.conn.query_row(&format!("SELECT {} FROM {t} WHERE rowid = {r}", q(c)), [], |x| x.get(0)).map_err(err)
                };
                let (f, ty) = (get("function")?, get("type")?);
                let parent = *parent;
                self.sheets.pop();
                let p = self.sheets.iter().position(|s| s.id == parent).ok_or("the sheet the functions were opened from is closed")?;
                let s = self.sheets.remove(p);
                self.sheets.push(s);
                let arg = self.col().map(|c| c.expr()).unwrap_or_default();
                match ty.as_str() {
                    "scalar" | "macro" => {
                        let e = self.ask("new column = (SQL expression) ", &format!("{f}({arg})"))?;
                        self.add_col_expr(e)
                    }
                    "aggregate" => {
                        let sql = self.ask("SQL: ", &format!("SELECT {f}({arg}) FROM {}", self.t()))?;
                        self.run_sql(&sql)
                    }
                    _ => {
                        let sql = self.ask("SQL: ", &format!("FROM {f}()"))?;
                        self.run_sql(&sql)
                    }
                }
            }
            SheetKind::Extensions => {
                let which = if selected { q(SEL) } else { format!("rowid = {r}") };
                let sql = format!("SELECT name, repository FROM {t} WHERE {which} ORDER BY rowid");
                let picked: Vec<(String, String)> = {
                    let mut st = self.db.conn.prepare(&sql).map_err(err)?;
                    st.query_map([], |x| Ok((x.get(0)?, x.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
                };
                if picked.is_empty() {
                    return Err("no extensions selected".into());
                }
                let mut loaded = vec![];
                let mut failed = None;
                for (name, repo) in &picked {
                    match self.load_ext(name, Some(repo == "community")) {
                        Ok(()) => loaded.push(name.clone()),
                        Err(e) => {
                            failed = Some(format!("{name}: {}", e.lines().next().unwrap_or("")));
                            break;
                        }
                    }
                }
                // Rebuild the list so the installed/loaded columns are current.
                self.sheets.pop();
                self.open_extensions(Some(r))?;
                match failed {
                    Some(e) => Err(e),
                    None => {
                        self.msg(format!("loaded extension {}", loaded.join(", ")));
                        Ok(())
                    }
                }
            }
            SheetKind::Catalog => {
                let get = |c: &str| -> Res<String> {
                    self.db.conn.query_row(&format!("SELECT {} FROM {t} WHERE rowid = {r}", q(c)), [], |x| x.get(0)).map_err(err)
                };
                let (db, schema, name) = (get("database")?, get("schema")?, get("name")?);
                let rel = format!("{}.{}.{}", q(&db), q(&schema), q(&name));
                self.open_rel(name.clone(), rel, RelKind::Data, self.sh().history.clone(), !copy)
            }
            SheetKind::Columns { parent } => {
                let i: String = self.db.conn.query_row(&format!("SELECT \"#\" FROM {t} WHERE rowid = {r}"), [], |x| x.get(0)).map_err(err)?;
                let i: usize = i.parse().map_err(err)?;
                let parent = *parent;
                let p = self.sheets.iter().position(|s| s.id == parent).ok_or("its sheet is closed")?;
                self.sheets.pop();
                let s = self.sheets.remove(p);
                self.sheets.push(s);
                let s = self.shm();
                let pos = s.vis().iter().position(|&j| j == i).ok_or("that column is hidden")?;
                s.cur_col = pos;
                Ok(())
            }
            SheetKind::Sheets => {
                let id: String = self.db.conn.query_row(&format!("SELECT id FROM {t} WHERE rowid = {r}"), [], |x| x.get(0)).map_err(err)?;
                let id: u64 = id.parse().map_err(err)?;
                self.sheets.pop();
                let p = self.sheets.iter().position(|s| s.id == id).ok_or("that sheet is closed")?;
                let s = self.sheets.remove(p);
                self.sheets.push(s);
                Ok(())
            }
            SheetKind::Data { .. } | SheetKind::Meta if copy => self.open_cell(),
            SheetKind::Data { .. } | SheetKind::Meta => {
                // Values as JSON, not text: nested ones (structs, lists, JSON) can then be opened
                // with zEnter or expanded with (, and plain ones still display as themselves.
                let cols: Vec<Column> = s.vis().iter().map(|&i| s.cols[i].clone()).collect();
                if cols.is_empty() {
                    return Err("no visible column".into());
                }
                let names: Vec<String> = cols.iter().map(|c| lit(&c.name)).collect();
                let values: Vec<String> = cols.iter().map(|c| format!("to_json({})", c.expr())).collect();
                let row = if s.table.view { format!("(SELECT * FROM {t} LIMIT 1 OFFSET {r})") } else { format!("(SELECT * FROM {t} WHERE rowid = {r})") };
                let select = format!(
                    "SELECT unnest([{}]) AS \"column\", unnest([{}]) AS value, false AS {} FROM {row}",
                    names.join(", "),
                    values.join(", "),
                    q(SEL)
                );
                let name = format!("{}[{r}]", s.name);
                let history = s.history.clone();
                self.push_new("opening", name, select, SheetKind::Meta, &[], history)
            }
        }
    }

    fn pivot(&mut self) -> Res<()> {
        let s = self.sh();
        let vis = s.vis();
        let keys: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| c.key).collect();
        let p = self.col()?;
        if keys.is_empty() || p.key {
            return Err("pivot needs key columns and the cursor on a non-key column".into());
        }
        let vals: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| !c.key && !c.aggs.is_empty() && c.name != p.name).collect();
        let mut inner: Vec<String> = keys.iter().map(|c| c.aliased()).collect();
        inner.push(p.aliased());
        inner.extend(vals.iter().map(|c| c.aliased()));
        let using: Vec<String> = if vals.is_empty() {
            vec!["count(*)".into()]
        } else {
            vals.iter().flat_map(|c| c.aggs.iter().map(move |a| format!("{} AS {}", agg_sql(a, &q(&c.name)).unwrap(), q(&format!("{a}_{}", c.name))))).collect()
        };
        let knames: Vec<String> = keys.iter().map(|c| q(&c.name)).collect();
        let select = format!(
            "SELECT *, false AS {} FROM (PIVOT (SELECT {} FROM {}) ON {} USING {} GROUP BY {k}) ORDER BY {k}",
            q(SEL),
            inner.join(", "),
            s.table.q(),
            q(&p.name),
            using.join(", "),
            k = knames.join(", ")
        );
        let name = format!("{}_pivot_{}", s.name, p.name);
        let kcols: Vec<Column> = keys.iter().map(|c| Column { src: Src::Base(c.name.clone()), cast: None, width: 0, aggs: vec![], ..(*c).clone() }).collect();
        self.push_new("pivoting", name, select, SheetKind::Data { source: None }, &kcols, self.sh().history.clone())
    }

    fn melt(&mut self) -> Res<()> {
        let s = self.sh();
        let vis = s.vis();
        let keys: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| c.key).collect();
        let vals: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| !c.key).collect();
        if vals.is_empty() {
            return Err("no non-key columns to melt".into());
        }
        let mut names: Vec<String> = keys.iter().map(|c| c.name.clone()).chain(["Variable".into(), "Value".into()]).collect();
        dedupe(&mut names);
        let k = keys.len();
        let kpart: Vec<String> = keys.iter().zip(&names).map(|(c, n)| format!("{} AS {}, ", c.expr(), q(n))).collect();
        let parts: Vec<String> = vals
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "SELECT {}{} AS {}, CAST({} AS VARCHAR) AS {}, rowid AS __r, {i} AS __c FROM {}",
                    kpart.concat(),
                    lit(&c.name),
                    q(&names[k]),
                    c.expr(),
                    q(&names[k + 1]),
                    s.table.q()
                )
            })
            .collect();
        let select = format!("SELECT * EXCLUDE (__r, __c), false AS {} FROM ({}) ORDER BY __r, __c", q(SEL), parts.join(" UNION ALL "));
        let name = format!("{}_melted", s.name);
        let kcols: Vec<Column> = names[..k].iter().zip(&keys).map(|(n, c)| Column { key: true, ..Column::base(n, &c.ty) }).collect();
        self.push_new("melting", name, select, SheetKind::Data { source: None }, &kcols, self.sh().history.clone())
    }

    fn join(&mut self) -> Res<()> {
        let s = self.sh();
        if !matches!(s.kind, SheetKind::Sheets) {
            return Err("join works on the sheets sheet (S): select sheets, then &".into());
        }
        let ids: Vec<u64> = {
            let sql = format!("SELECT id FROM {} WHERE {} ORDER BY rowid", s.table.q(), q(SEL));
            let mut st = self.db.conn.prepare(&sql).map_err(err)?;
            let ids: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
            ids.iter().filter_map(|i| i.parse().ok()).collect()
        };
        let sheets: Vec<&Sheet> = ids.iter().filter_map(|id| self.sheets.iter().find(|s| s.id == *id)).collect();
        if sheets.len() < 2 {
            return Err("select at least two sheets".into());
        }
        if let Some(v) = sheets.iter().find(|s| s.table.view) {
            return Err(format!("{} is a view: open it and press g\" to make a table copy first", v.name));
        }
        let how = self.ask("join type (inner outer full append): ", "inner")?;
        let sheets: Vec<&Sheet> = ids.iter().filter_map(|id| self.sheets.iter().find(|s| s.id == *id)).collect();
        let subs: Vec<String> = sheets
            .iter()
            .map(|s| {
                let cols: Vec<String> = s.vis().iter().map(|&i| s.cols[i].aliased()).collect();
                format!("(SELECT {}, rowid AS __r FROM {})", cols.join(", "), s.table.q())
            })
            .collect();
        let vis_cols = |s: &Sheet| -> Vec<Column> { s.vis().iter().map(|&i| s.cols[i].clone()).collect() };
        let name = sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("+");
        let select = if how == "append" {
            let parts: Vec<String> = subs.iter().enumerate().map(|(i, sub)| format!("SELECT *, {i} AS __i FROM {sub}")).collect();
            format!("SELECT * EXCLUDE (__i, __r), false AS {} FROM ({}) ORDER BY __i, __r", q(SEL), parts.join(" UNION ALL BY NAME "))
        } else {
            let jt = match how.as_str() {
                "inner" => "JOIN",
                "outer" => "LEFT JOIN",
                "full" => "FULL JOIN",
                _ => return Err(format!("unknown join type {how}")),
            };
            let keys: Vec<Vec<Column>> = sheets.iter().map(|s| vis_cols(s).into_iter().filter(|c| c.key).collect()).collect();
            let nk = keys[0].len();
            if nk == 0 || keys.iter().any(|k| k.len() != nk) {
                return Err("every sheet needs the same number of key columns".into());
            }
            let mut names: Vec<String> = keys[0].iter().map(|c| c.name.clone()).collect();
            let mut sel: Vec<String> = (0..nk)
                .map(|j| {
                    let all: Vec<String> = (0..sheets.len()).map(|i| format!("s{i}.{}", q(&keys[i][j].name))).collect();
                    if how == "full" { format!("COALESCE({})", all.join(", ")) } else { all[0].clone() }
                })
                .collect();
            for (i, s) in sheets.iter().enumerate() {
                for c in vis_cols(s).into_iter().filter(|c| !c.key) {
                    sel.push(format!("s{i}.{}", q(&c.name)));
                    names.push(c.name);
                }
            }
            dedupe(&mut names);
            let sel: Vec<String> = sel.iter().zip(&names).map(|(e, n)| format!("{e} AS {}", q(n))).collect();
            let mut from = format!("{} s0", subs[0]);
            for (i, sub) in subs.iter().enumerate().skip(1) {
                let on: Vec<String> = (0..nk).map(|j| format!("s0.{} = s{i}.{}", q(&keys[0][j].name), q(&keys[i][j].name))).collect();
                from.push_str(&format!(" {jt} {sub} s{i} ON {}", on.join(" AND ")));
            }
            let order: Vec<String> = (0..sheets.len()).map(|i| format!("s{i}.__r NULLS LAST")).collect();
            format!("SELECT {}, false AS {} FROM {from} ORDER BY {}", sel.join(", "), q(SEL), order.join(", "))
        };
        let kcols: Vec<Column> = if how == "append" {
            vec![]
        } else {
            vis_cols(sheets[0]).into_iter().filter(|c| c.key).map(|c| Column { key: true, ..Column::base(&c.name, &c.ty) }).collect()
        };
        let mut history: Vec<String> = vec![];
        for stmt in sheets.iter().flat_map(|s| s.history.iter()) {
            if !history.contains(stmt) {
                history.push(stmt.clone());
            }
        }
        self.push_new("joining", name, select, SheetKind::Data { source: None }, &kcols, history)
    }

    fn save(&mut self) -> Res<()> {
        let s = self.sh();
        let default = format!("{}.csv", s.name);
        let cols: Vec<String> = s.vis().iter().map(|&i| s.cols[i].aliased()).collect();
        if cols.is_empty() {
            return Err("no visible column".into());
        }
        let select = format!("SELECT {} FROM {}{}", cols.join(", "), s.table.q(), s.table.order());
        let tname = s.name.clone();
        let script = self.setup.iter().cloned().chain(s.sql_lines()).collect::<Vec<_>>().join("\n") + "\n";
        let path = self.ask("save to: ", &default)?;
        let sql = if loader::extension(&path) == "sql" { None } else { Some(export_sql(&path, &select, &tname)?) };
        if std::path::Path::new(&path).exists() && self.ask(&format!("{path} exists, overwrite? (y/n) "), "")? != "y" {
            return Err("not saved".into());
        }
        match sql {
            Some(sql) => self.bg_exec("saving", sql)?,
            None => std::fs::write(&path, script).map_err(err)?,
        }
        self.msg(format!("saved {path}"));
        Ok(())
    }

    /// A query opens as a new sheet; any other statement runs and is kept for .sql scripts.
    pub fn run_sql(&mut self, sql: &str) -> Res<()> {
        let sql = sql.trim().trim_end_matches(';').trim().to_string();
        let first = sql.split_whitespace().next().unwrap_or("").to_lowercase();
        if first.is_empty() {
            return Err("no SQL given".into());
        }
        const QUERY: &[&str] = &["select", "from", "with", "values", "table", "pivot", "unpivot", "summarize", "describe", "show"];
        if QUERY.contains(&first.as_str()) {
            let mut history = self.setup.clone();
            for stmt in self.sheets.iter().flat_map(|s| s.history.iter()) {
                if !history.contains(stmt) {
                    history.push(stmt.clone());
                }
            }
            let select = format!("SELECT *, false AS {} FROM ({sql})", q(SEL));
            self.push_new("querying", "query".into(), select, SheetKind::Data { source: None }, &[], history)
        } else {
            self.run_statement(&sql)?;
            self.msg("done");
            Ok(())
        }
    }

    /// Runs one non-query statement, kept for .sql scripts. Session settings (SET, RESET, USE)
    /// belong to a connection, so they go to both the screen and the worker connections;
    /// everything else (LOAD, ATTACH, CREATE...) runs once and applies to the whole database.
    fn run_statement(&mut self, sql: &str) -> Res<()> {
        let stmt = format!("{};", sql.trim().trim_end_matches(';'));
        self.bg_exec("running", stmt.clone())?;
        let first = stmt.split_whitespace().next().unwrap_or("").to_lowercase();
        if ["set", "reset", "use"].contains(&first.as_str()) {
            self.db.conn.execute_batch(&stmt).map_err(err)?;
        }
        self.setup.push(stmt);
        Ok(())
    }

    /// Runs a startup script statement by statement.
    pub fn run_init(&mut self, sql: &str) -> Res<()> {
        for stmt in split_sql(sql) {
            self.run_statement(&stmt)?;
        }
        Ok(())
    }

    /// INSTALL + LOAD, from the core repository or else the community one.
    pub fn load_extension(&mut self, name: &str) -> Res<()> {
        self.load_ext(name, None)?;
        self.msg(format!("loaded extension {}", name.trim()));
        Ok(())
    }

    /// `community`: which repository; None tries core, then community.
    fn load_ext(&mut self, name: &str, community: Option<bool>) -> Res<()> {
        let n = name.trim().to_string();
        if n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("not an extension name: {n}"));
        }
        let core = format!("INSTALL {n}; LOAD {n};");
        let comm = format!("INSTALL {n} FROM community; LOAD {n};");
        let used = self.bg(&format!("installing {n}"), move |c| match community {
            Some(true) => c.execute_batch(&comm).map(|_| comm),
            Some(false) => c.execute_batch(&core).map(|_| core),
            None => match c.execute_batch(&core) {
                Ok(()) => Ok(core),
                Err(_) => c.execute_batch(&comm).map(|_| comm),
            },
        })?;
        if !self.setup.contains(&used) {
            self.setup.push(used);
        }
        Ok(())
    }

    /// The extensions sheet: DuckDB's own list, plus the community list downloaded by DuckDB.
    /// Offline, it falls back to the core list.
    fn open_extensions(&mut self, cursor: Option<u64>) -> Res<()> {
        let core = "SELECT extension_name AS name, installed, loaded, extension_version AS version, installed_from, description FROM duckdb_extensions()";
        let full = format!(
            "WITH core AS ({core}), community AS (\
               SELECT k AS name, CAST(json_extract_string(j, '$.\"' || k || '\"') AS BIGINT) AS downloads \
               FROM (SELECT content::JSON AS j FROM read_text({COMMUNITY_LIST})) s, unnest(json_keys(s.j)) AS t(k) \
               WHERE k <> '_last_update') \
             SELECT coalesce(c.name, m.name) AS name, \
               CASE WHEN c.name IS NULL OR c.installed_from = 'community' THEN 'community' ELSE 'core' END AS repository, \
               coalesce(c.installed, false) AS installed, coalesce(c.loaded, false) AS loaded, c.version, \
               m.downloads AS weekly_downloads, c.description, false AS {sel} \
             FROM core c FULL JOIN community m ON c.name = m.name \
             ORDER BY loaded DESC, installed DESC, repository DESC, weekly_downloads DESC NULLS LAST, name",
            sel = q(SEL)
        );
        let offline = format!(
            "SELECT name, CASE WHEN installed_from = 'community' THEN 'community' ELSE 'core' END AS repository, \
               installed, loaded, version, NULL::BIGINT AS weekly_downloads, description, false AS {sel} \
             FROM ({core}) ORDER BY loaded DESC, installed DESC, name",
            sel = q(SEL)
        );
        let kind = || SheetKind::Extensions;
        let fallback = match self.push_new("listing extensions", "extensions".into(), full, kind(), &[], vec![]) {
            Ok(()) => None,
            Err(e) => {
                self.push_new("listing extensions", "extensions".into(), offline, kind(), &[], vec![])?;
                Some(e)
            }
        };
        let s = self.shm();
        if let Some(r) = cursor {
            s.cur_row = r;
        }
        if let Some(i) = s.cols.iter().position(|c| c.name == "name") {
            s.cols[i].key = true;
        }
        if let Some(e) = fallback {
            self.error(format!("community list unavailable, showing core extensions only ({})", e.lines().next().unwrap_or("")));
        }
        Ok(())
    }

    pub fn open(&mut self, path: &str) -> Res<()> {
        let rels = loader::open(&self.db.conn, path, &self.opts)?;
        for r in rels {
            self.open_rel(r.title, r.sql, r.kind, r.setup.clone(), r.lazy)?;
        }
        Ok(())
    }

    /// `lazy`: a view over the relation instead of a copy (for tables of attached databases).
    fn open_rel(&mut self, title: String, sql: String, kind: RelKind, setup: Vec<String>, lazy: bool) -> Res<()> {
        let select = format!("SELECT *, false AS {} FROM {sql}", q(SEL));
        let kind = match kind {
            RelKind::Data => SheetKind::Data { source: Some(sql) },
            RelKind::Catalog => SheetKind::Catalog,
        };
        let what = format!("loading {title}");
        if lazy && matches!(kind, SheetKind::Data { .. }) {
            self.push_view(&what, title, select, kind, &[], setup, vec![])
        } else {
            self.push_new(&what, title, select, kind, &[], setup)
        }
    }

    // ---------- drawing ----------

    pub fn draw(&mut self) {
        let size = self.term.size().unwrap_or_default();
        let (w, h) = (size.width, size.height);
        self.height = h;
        let body = self.body();
        let mut ops: Vec<(u16, u16, String, Style)> = vec![];
        let g = self.glyphs;
        let mut fetch_err = None;
        // Table: header on row 1, rows from row 2.
        // Column 0 is a gutter marking the cursor and selected rows.
        if let Some(s) = self.sheets.last_mut() {
            // A view follows its source: recount it when it comes back on top.
            if s.id != self.last_top {
                self.last_top = s.id;
                if s.table.view {
                    let sql = format!("SELECT count(*) FROM {}", s.table.q());
                    if let Ok(n) = self.db.conn.query_row(&sql, [], |r| r.get::<_, i64>(0)) {
                        s.nrows = n as u64;
                        s.cache = None;
                    }
                }
            }
            s.clamp();
            if s.cur_row < s.top {
                s.top = s.cur_row;
            }
            if s.cur_row >= s.top + body {
                s.top = s.cur_row + 1 - body;
            }
            if let Err(e) = s.ensure_cache(&self.db.conn, body) {
                fetch_err = Some(e.to_string());
                s.cache = None;
            }
            s.auto_widths();
            let placed: Vec<(usize, u16, u16)> = s.layout(w.saturating_sub(1)).into_iter().map(|(j, x, cw)| (j, x + 1, cw)).collect();
            let vis = s.vis();
            let nkeys = s.nkeys();
            // Lines of every placed cell of row r (one line unless multiline).
            let lines_of = |s: &Sheet, r: u64| -> Option<Vec<Vec<String>>> {
                let cache = s.cache.as_ref()?;
                let row = cache.rows.get(r.checked_sub(cache.start)? as usize)?;
                Some(
                    placed
                        .iter()
                        .map(|&(j, _, cw)| match &row.cells[j] {
                            None => vec![g.null.to_string()],
                            Some(v) if s.multiline => wrap(v, cw as usize, g),
                            Some(v) => vec![fit(&clean(v, g), cw as usize, g)],
                        })
                        .collect(),
                )
            };
            let height = |cells: &Vec<Vec<String>>| cells.iter().map(Vec::len).max().unwrap_or(1).clamp(1, body as usize) as u64;
            if s.multiline {
                // Scroll until the cursor row fits on screen with all its lines.
                loop {
                    let used: u64 = (s.top..=s.cur_row).map(|r| lines_of(s, r).map_or(1, |c| height(&c))).sum();
                    if used <= body || s.top >= s.cur_row {
                        break;
                    }
                    s.top += 1;
                }
                if let Err(e) = s.ensure_cache(&self.db.conn, body) {
                    fetch_err = Some(e.to_string());
                    s.cache = None;
                }
            }
            for &(j, x, cw) in &placed {
                let c = &s.cols[vis[j]];
                let st = if j == s.cur_col { theme::accent() } else { theme::header(c.key) };
                let sorted = s.sort.iter().find(|(e, _)| *e == c.expr()).map(|(_, d)| if *d { g.desc } else { g.asc });
                let suffix = format!("{}{}", sorted.unwrap_or(""), c.kind().marker());
                let name = fit(&c.name, (cw as usize).saturating_sub(suffix.width()), g);
                let pad = (cw as usize).saturating_sub(name.width() + suffix.width());
                ops.push((x, 1, fit(&format!("{name}{}{suffix}", " ".repeat(pad)), cw as usize, g), st));
                ops.push((x + cw, 1, if j + 1 == nkeys { g.key } else { " " }.into(), theme::dim()));
            }
            let mut y = 0u64;
            let mut r = s.top;
            while y < body && r < s.nrows {
                let Some(cells) = lines_of(s, r) else { break };
                let sel = s.cache.as_ref().and_then(|c| c.rows.get((r - c.start) as usize)).is_some_and(|row| row.sel);
                let hgt = height(&cells).min(body - y);
                let on_cursor = r == s.cur_row;
                let line = if on_cursor { theme::cursor_row() } else { Style::new() };
                for k in 0..hgt {
                    let sy = (y + k) as u16 + 2;
                    if on_cursor {
                        ops.push((0, sy, " ".repeat(w as usize), line));
                    }
                    if k == 0 && sel {
                        ops.push((0, sy, g.sel.into(), line.patch(theme::selected())));
                    } else if k == 0 && on_cursor {
                        ops.push((0, sy, g.cur.into(), line.patch(theme::keys())));
                    }
                    for (&(j, x, cw), lines) in placed.iter().zip(&cells) {
                        let c = &s.cols[vis[j]];
                        let text = lines.get(k as usize).map(String::as_str).unwrap_or("");
                        let null = s.cache.as_ref().and_then(|cc| cc.rows.get((r - cc.start) as usize)).is_some_and(|row| row.cells[j].is_none());
                        let mut st = if null { theme::null() } else { theme::cell(c.kind(), c.key) };
                        if sel {
                            st = st.patch(theme::selected());
                        }
                        st = line.patch(st);
                        if on_cursor && j == s.cur_col {
                            st = st.patch(theme::accent());
                        }
                        let pad = " ".repeat((cw as usize).saturating_sub(text.width()));
                        let cell = if c.kind().numeric() { format!("{pad}{text}") } else { format!("{text}{pad}") };
                        ops.push((x, sy, cell, st));
                        let sep = if j + 1 == nkeys { g.key } else { g.col };
                        ops.push((x + cw, sy, sep.into(), line.patch(theme::dim())));
                    }
                }
                y += hgt;
                r += 1;
            }
            if s.nrows == 0 {
                ops.push((1, 2, "(no rows)".into(), theme::dim()));
            }
        }
        if let Some(e) = fetch_err {
            self.error(e);
        }

        // Menu bar on row 0.
        ops.push((0, 0, " ".repeat(w as usize), theme::bar()));
        let mut x = 1u16;
        let mut cat_x = vec![];
        for (i, (label, hot)) in categories().into_iter().enumerate() {
            cat_x.push(x);
            let open = self.menu.map(|m| m.0) == Some(i);
            let base = if open { theme::accent() } else { theme::bar() };
            ops.push((x, 0, format!(" {label} "), base));
            if let Some(p) = label.to_lowercase().find(hot) {
                ops.push((x + 1 + p as u16, 0, label[p..p + 1].to_string(), if open { base } else { theme::bar().patch(theme::hotkey()) }));
            }
            x += label.width() as u16 + 2;
        }
        let hint = "F10 menu  ^H help ";
        if x + hint.len() as u16 + 1 < w {
            ops.push((w - hint.len() as u16, 0, hint.into(), theme::bar()));
        }

        // Status line.
        let status_y = h.saturating_sub(1);
        let mut cursor = None;
        if let Some((label, text, pos)) = &self.prompt_line {
            ops.push((0, status_y, " ".repeat(w as usize), Style::new()));
            // A long label gives way to the text, but keeps at least a third of the line.
            let label = fit(label, (w as usize / 3).max(label.width().min(w as usize / 2)), g);
            let lw = label.width() as u16;
            ops.push((0, status_y, label, theme::label()));
            let (shown, cx) = scroll_to_cursor(text, *pos, w.saturating_sub(lw + 1) as usize, g);
            ops.push((lw, status_y, shown, Style::new()));
            cursor = Some(Position::new((lw + cx as u16).min(w.saturating_sub(1)), status_y));
        } else if let Some((c, i)) = self.menu {
            let item = self.menu_items(c).swap_remove(i);
            let what = match &item.act {
                MenuAct::Cmd(cmd) => format!("{cmd}  [{}]", item.keys),
                MenuAct::Functions(_) => "open the functions sheet: Enter on a function adds it as a column".into(),
            };
            let msg = format!("{}  Enter run  Esc close    {what}", g.nav);
            ops.push((0, status_y, fit(&msg, w as usize, g), theme::dim()));
        } else if let Some(s) = self.sheets.last() {
            let mut x = 0u16;
            let chip = format!(" {} ", s.name);
            let depth = self.sheets.len();
            if depth > 1 {
                let back = format!(" {}{} ", depth - 1, g.crumb);
                ops.push((x, status_y, back.clone(), theme::bar()));
                x += back.width() as u16;
            }
            ops.push((x, status_y, chip.clone(), theme::accent()));
            x += chip.width() as u16 + 1;
            let mut right: Vec<(String, Style)> = vec![];
            if !self.prefix.is_empty() {
                right.push((format!(" {} ", self.prefix), theme::prefix()));
                right.push((" ".into(), Style::new()));
            }
            if s.nsel > 0 {
                right.push((format!("{} selected  ", s.nsel), theme::selected()));
            }
            right.push((format!("{}/{} rows ", (s.cur_row + 1).min(s.nrows), s.nrows), theme::bar()));
            let rw: u16 = right.iter().map(|(t, _)| t.width() as u16).sum();
            let (msg, st) = match &self.busy {
                Some(b) => (b.clone(), theme::busy()),
                None => (self.status.clone(), if self.status_err { theme::error() } else { Style::new() }),
            };
            ops.push((x, status_y, fit(&msg, w.saturating_sub(x + rw + 1) as usize, g), st));
            let mut rx = w.saturating_sub(rw);
            for (t, st) in right {
                let tw = t.width() as u16;
                ops.push((rx, status_y, t, st));
                rx += tw;
            }
        }

        // Open menu: a box under its category, drawn last so it covers the table.
        if let Some((c, i)) = self.menu {
            let owned = self.menu_items(c);
            let items: Vec<(&str, &str)> = owned.iter().map(|m| (m.label.as_str(), m.keys.as_str())).collect();
            let hw = items.iter().map(|(h, _)| h.width()).max().unwrap_or(0);
            let kw = items.iter().map(|(_, k)| k.width()).max().unwrap_or(0);
            let bw = (hw + kw + 5) as u16;
            let bx = cat_x[c].min(w.saturating_sub(bw + 2));
            let room = h.saturating_sub(4) as usize;
            let first = i.saturating_sub(room.saturating_sub(1));
            let shown = &items[first..items.len().min(first + room)];
            let border = Style::new().fg(Color::Blue);
            let [tl, tr, bl, br] = g.corners;
            ops.push((bx, 1, format!("{tl}{}{tr}", g.hline.repeat(bw as usize)), border));
            for (k, (help, keys)) in shown.iter().enumerate() {
                let y = 2 + k as u16;
                let sel = first + k == i;
                let st = if sel { theme::accent() } else { Style::new() };
                ops.push((bx, y, g.vline.into(), border));
                ops.push((bx + 1, y, format!(" {help:<hw$}  "), st));
                ops.push((bx + 1 + hw as u16 + 3, y, format!("{keys:>kw$}  "), if sel { st } else { theme::keys() }));
                ops.push((bx + bw + 1, y, g.vline.into(), border));
            }
            ops.push((bx, 2 + shown.len() as u16, format!("{bl}{}{br}", g.hline.repeat(bw as usize)), border));
        }

        let _ = self.term.draw(|f| {
            let area = f.area();
            let buf = f.buffer_mut();
            for (x, y, s, st) in &ops {
                if *y < area.height && *x < area.width {
                    // Styles are complete: reset first so nothing from a layer below (the cursor band) leaks through.
                    let cw = (s.width() as u16).min(area.width - x);
                    buf.set_style(Rect::new(*x, *y, cw, 1), Style::reset());
                    buf.set_stringn(*x, *y, s, (area.width - x) as usize, *st);
                }
            }
            if let Some(p) = cursor {
                f.set_cursor_position(p);
            }
        });
    }

    /// Line editor on the status line. None when cancelled.
    fn prompt(&mut self, label: &str, init: &str) -> Option<String> {
        let mut text: Vec<char> = init.chars().collect();
        let mut pos = text.len();
        loop {
            let s: String = text.iter().collect();
            let before = text[..pos].iter().map(|c| c.len_utf8()).sum();
            self.prompt_line = Some((label.to_string(), s, before));
            self.draw();
            let ev = self.next_event();
            let k = match ev {
                Ev::Event(Event::Key(k)) if k.kind == KeyEventKind::Press => k,
                Ev::Event(Event::Paste(p)) => {
                    for c in p.chars().filter(|c| !c.is_control()) {
                        text.insert(pos, c);
                        pos += 1;
                    }
                    continue;
                }
                Ev::End => {
                    self.prompt_line = None;
                    return None;
                }
                _ => continue,
            };
            let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
            match k.code {
                KeyCode::Enter => break,
                KeyCode::Esc => {
                    self.prompt_line = None;
                    return None;
                }
                KeyCode::Char('c') if ctrl => {
                    self.prompt_line = None;
                    return None;
                }
                KeyCode::Char('u') if ctrl => {
                    text.drain(..pos);
                    pos = 0;
                }
                KeyCode::Char('a') if ctrl => pos = 0,
                KeyCode::Char('e') if ctrl => pos = text.len(),
                KeyCode::Char(c) if !ctrl => {
                    text.insert(pos, c);
                    pos += 1;
                }
                KeyCode::Backspace if pos > 0 => {
                    pos -= 1;
                    text.remove(pos);
                }
                KeyCode::Delete if pos < text.len() => drop(text.remove(pos)),
                KeyCode::Left => pos = pos.saturating_sub(1),
                KeyCode::Right => pos = (pos + 1).min(text.len()),
                KeyCode::Home => pos = 0,
                KeyCode::End => pos = text.len(),
                _ => {}
            }
        }
        self.prompt_line = None;
        Some(text.into_iter().collect())
    }
}

/// JSON pointer to an object key ("~" and "/" escaped).
fn json_pointer(key: &str) -> String {
    format!("/{}", key.replace('~', "~0").replace('/', "~1"))
}

/// The part of `text` to show in `room` columns so the cursor (byte offset `pos`) is visible,
/// and the cursor's column in it. Cut parts are marked with the ellipsis glyph.
pub fn scroll_to_cursor(text: &str, pos: usize, room: usize, g: &Glyphs) -> (String, usize) {
    let room = room.max(2);
    let chars: Vec<char> = text.chars().collect();
    let cur = text[..pos].chars().count();
    let width = |cs: &[char]| cs.iter().map(|&c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)).sum::<usize>();
    if width(&chars) < room {
        return (text.to_string(), width(&chars[..cur]));
    }
    let cw = |i: usize| chars.get(i).map_or(1, |&c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0));
    // Columns needed from `start` to show the cursor cell, with a leading "…" if cut
    // and a trailing one if text follows the cursor character.
    let need = |start: usize| usize::from(start > 0) + width(&chars[start..cur]) + cw(cur) + usize::from(cur + 1 < chars.len());
    let mut start = 0;
    while start < cur && need(start) > room {
        start += 1;
    }
    let lead = usize::from(start > 0);
    let mut out: String = if lead == 1 { g.more.to_string() } else { String::new() };
    let mut used = lead;
    for i in start..chars.len() {
        let more_after = usize::from(i + 1 < chars.len());
        if used + cw(i) + more_after > room {
            out.push(g.more);
            break;
        }
        out.push(chars[i]);
        used += cw(i);
    }
    (out, lead + width(&chars[start..cur]))
}

/// Runs a command with `text` on its stdin; Err if it is missing or fails.
fn pipe_to(cmd: &[&str], text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(cmd[0]).args(&cmd[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    child.stdin.take().expect("piped stdin").write_all(text.as_bytes())?;
    let status = child.wait()?;
    if status.success() { Ok(()) } else { Err(std::io::Error::other(format!("exited with {status}"))) }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Splits a script on `;` outside quotes and `--` comments.
pub fn split_sql(sql: &str) -> Vec<String> {
    let (mut out, mut cur) = (vec![], String::new());
    let mut quote: Option<char> = None;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(qc), _) if c == qc => quote = None,
            (None, '-') if chars.peek() == Some(&'-') => {
                // comment to end of line
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                cur.push('\n');
                continue;
            }
            (None, ';') => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// SQL literal for a typed-in value of a column of type `ty`; empty means NULL except for text.
fn value_sql(v: &str, ty: &str) -> String {
    if v.is_empty() && ty != "VARCHAR" {
        "NULL".into()
    } else {
        format!("CAST({} AS {ty})", lit(v))
    }
}

/// The statement saving `select` to `path`, by extension.
pub fn export_sql(path: &str, select: &str, table: &str) -> Res<String> {
    let opts = match loader::extension(path).as_str() {
        "csv" | "txt" => "FORMAT csv, HEADER true",
        "tsv" | "tab" => "FORMAT csv, HEADER true, DELIMITER '\t'",
        "json" => "FORMAT json, ARRAY true",
        "jsonl" | "ndjson" => "FORMAT json",
        "parquet" | "pq" => "FORMAT parquet",
        "xlsx" => "FORMAT xlsx, HEADER true",
        "duckdb" | "ddb" | "db" => {
            return Ok(format!(
                "ATTACH {} AS __rd_out; CREATE OR REPLACE TABLE __rd_out.{} AS {select}; DETACH __rd_out;",
                lit(path),
                q(table)
            ));
        }
        e => return Err(format!("cannot save .{e} files (csv tsv json jsonl parquet xlsx duckdb)")),
    };
    Ok(format!("COPY ({select}) TO {} ({opts})", lit(path)))
}

pub fn keyname(k: &KeyEvent) -> Option<String> {
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    Some(match k.code {
        KeyCode::Char(c) if alt => format!("M-{c}"),
        KeyCode::Char(c) if ctrl => format!("^{}", c.to_ascii_uppercase()),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "Enter".into(),
        KeyCode::Esc => "Esc".into(),
        KeyCode::Backspace => "Bksp".into(),
        KeyCode::Tab => "Tab".into(),
        KeyCode::Up => "Up".into(),
        KeyCode::Down => "Down".into(),
        KeyCode::Left => "Left".into(),
        KeyCode::Right => "Right".into(),
        KeyCode::PageUp => "PgUp".into(),
        KeyCode::PageDown => "PgDn".into(),
        KeyCode::Home => "Home".into(),
        KeyCode::End => "End".into(),
        KeyCode::Delete => "Del".into(),
        KeyCode::F(n) => format!("F{n}"),
        _ => return None,
    })
}
