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

mod clipboard; // system clipboard
mod cmd_columns; // commands on columns and sorting
mod cmd_move; // commands moving the cursor and searching
mod cmd_rows; // commands on rows, cells and selection
mod cmd_sheets; // commands on sheets, data, files and SQL
mod commands; // command table
mod derive; // new sheets from a sheet: frequency, dive, pivot, melt, join, functions
mod draw; // screen drawing, prompt line, key names
mod edit; // editing cells, rows and columns; selection; JSON expand
mod exec; // the command dispatcher (turns a view into a table when needed)
mod files; // opening and saving files
mod history; // prompt history, kept between runs
mod line; // the prompt line editor (shell keys) and fuzzy history search
mod menu; // the menu bar and its submenus
pub(crate) mod graph; // graphs of columns against the key columns
mod mouse; // clicks and the wheel
mod options; // settings lists (save, copy, open, graph, regex)
mod plugins; // plugins (macros, commands, file formats), categories of rows, time zone
mod sheet; // Sheet: rows cache, columns, layout
mod sql; // X (run SQL), extensions
mod sqlparse; // column names in user SQL (DuckDB's parser), splitting scripts
mod table_ops; // background queries, creating tables and views, undo snapshots
mod theme; // colors and drawing characters

pub use commands::{command_for, COMMANDS};
pub use menu::{categories, MenuAct, MenuNode};
pub use draw::keyname;
pub use sheet::{Sheet, SheetKind, Undo};
pub use theme::{Glyphs, ASCII, UNICODE};
use commands::on_view;
use draw::clean;
use line::Line;
use mouse::{Geo, MenuBoxGeo};
use history::history_key;
pub use line::Popup;
pub use sqlparse::resolve_names;
use sqlparse::split_sql;
pub use sql::is_query;
// only the tests use these from outside their module
#[cfg(test)]
pub use {draw::scroll_to_cursor, menu::{menu_commands, MENU}};

/// The error of a command the user cancelled (Esc in a prompt, ^C during a query).
const CANCELLED: &str = "cancelled";
const UNDO_LIMIT: usize = 10;
/// At most this many rows in the old tables kept for undo, per sheet (they take disk space).
const UNDO_ROWS: u64 = if cfg!(test) { 30 } else { 20_000_000 };
/// Published by DuckDB: every community extension with its downloads of the last week.
const COMMUNITY_LIST: &str = "'https://community-extensions.duckdb.org/downloads-last-week.json'";
/// Where that list is kept for the session (downloaded on the first zX).
const COMMUNITY_TABLE: &str = "__rd_community";
const MAX_AUTO_WIDTH: u16 = 40;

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
    pub(crate) status_err: bool,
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
    /// History window above the prompt (Up/Down, Ctrl-R).
    pub(crate) prompt_popup: Option<line::Popup>,
    /// Where the last draw put things, for the mouse.
    pub(crate) geo: Geo,
    /// Keys from the config file: (keys, command), before the built-in ones.
    pub user_keys: Vec<(String, &'static str)>,
    /// A graph shown over the sheet (`.`), until q or Esc.
    pub(crate) graph: Option<graph::Graph>,
    /// The graph a sheet of its rows was opened from (Enter): (that sheet's id, the graph), shown
    /// again when the sheet is closed.
    graph_under: Option<(u64, graph::Graph)>,
    /// Graph settings (`z.`), kept for the session.
    pub(crate) graph_opts: graph::GraphOpts,
    /// How every regex command matches (`z/`), kept for the session.
    pub(crate) re_opts: options::RegexOpts,
    /// Values to pick from in the settings list being shown, by field (the sheet's columns...).
    pub(crate) form_choices: Vec<(String, Vec<String>)>,
    /// Loaded plugins, in loading order.
    pub(crate) plugins: Vec<crate::plugin::Plugin>,
    /// Where plugins are looked for by name (`NAME.yaml`), besides the bundled ones.
    pub plugin_dir: Option<std::path::PathBuf>,
    /// Plugin repositories (URLs or folders with an index.yaml), in the order they are searched.
    pub plugin_repos: Vec<String>,
    /// Where plugins downloaded from repositories are kept.
    pub plugin_cache: Option<std::path::PathBuf>,
    /// No network (config.yaml `offline`, --offline): plugins from the cache only.
    pub offline: bool,
    /// Categories of rows (b), in the order they were first seen: their colors.
    pub(crate) categories: Vec<String>,
    /// Where sessions are kept (a folder of .sql scripts each, rewritten after every change).
    pub backup_dir: Option<std::path::PathBuf>,
    /// This session's folder name, and what was last written there.
    session: Option<(String, String)>,
    /// Open menu: [category, index in each open level...].
    pub menu: Option<Vec<usize>>,
    pub glyphs: &'static Glyphs,
    /// Functions of the loaded extensions, for the Ext menu.
    ext_funcs: Vec<menu::ExtFunction>,
    /// Prompt history per prompt label, oldest first.
    history: std::collections::HashMap<String, Vec<String>>,
    /// File the prompt history is kept in between runs (None: this run only).
    pub history_path: Option<std::path::PathBuf>,
    /// Last cell copied with zy (None inside: a NULL).
    cell_clip: Option<Option<String>>,
    /// Commands for the system clipboard (RUSTYDATA_COPY / RUSTYDATA_PASTE); None: detected.
    pub clip_copy: Option<String>,
    pub clip_paste: Option<String>,
    /// Statements run outside any sheet (LOAD, SET, ATTACH...), replayed first in .sql scripts.
    pub setup: Vec<String>,
    /// Connection for background queries, kept so its session settings last.
    worker: Option<Connection>,
    /// Goes up at every change of data in any sheet; a view whose `seen_gen` is behind is
    /// recounted and read again (it follows its source).
    pub(crate) data_gen: u64,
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
            prompt_popup: None,
            geo: Geo::default(),
            graph: None,
            graph_under: None,
            graph_opts: Default::default(),
            re_opts: Default::default(),
            form_choices: vec![],
            plugins: vec![],
            plugin_dir: None,
            plugin_repos: vec![],
            plugin_cache: None,
            offline: false,
            categories: vec![],
            backup_dir: None,
            session: None,
            user_keys: vec![],
            menu: None,
            glyphs: &UNICODE,
            ext_funcs: vec![],
            history: Default::default(),
            history_path: None,
            cell_clip: None,
            clip_copy: None,
            clip_paste: None,
            setup: vec![],
            worker: None,
            data_gen: 0,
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
                Ev::Event(Event::Mouse(m)) => self.mouse(m),
                Ev::End => break,
                _ => {}
            }
            self.backup();
        }
    }

    pub fn key(&mut self, key: &str) {
        if let Some(g) = &mut self.graph {
            if matches!(key, "+" | "-" | "Enter" | "s") {
                let r = match key {
                    "Enter" => self.graph_rows(),
                    "s" => self.save_graph(),
                    _ => self.zoom(key == "+"),
                };
                match r {
                    Err(e) if e == CANCELLED => self.msg(CANCELLED),
                    Err(e) => self.error(e),
                    Ok(()) => {}
                }
            } else if !g.key(key) && matches!(key, "q" | "Esc" | "^C") {
                self.graph = None;
                self.status.clear();
            }
            return;
        }
        if key == "F10" || key == "Bksp" || self.menu_hotkey(key).is_some() {
            self.prefix.clear();
            self.refresh_ext_list();
            self.menu = Some(vec![self.menu_hotkey(key).unwrap_or(0), 0]);
            return;
        }
        // Prefixes: g, z, and gz (as in gzy, gzp...).
        if (self.prefix.is_empty() && (key == "g" || key == "z")) || (self.prefix == "g" && key == "z") {
            self.prefix.push_str(key);
            return;
        }
        let keys = format!("{}{key}", std::mem::take(&mut self.prefix));
        if key == "Esc" || key == "^C" {
            return;
        }
        let user = self.user_keys.iter().find(|(k, _)| *k == keys).map(|k| k.1);
        match user.or_else(|| command_for(&keys)) {
            Some(cmd) => self.run_cmd(cmd),
            None => match self.plugin_key(&keys) {
                Some((p, c)) => self.run_plugin(p, c),
                None => self.error(format!("no command on {keys}")),
            },
        }
    }

    fn run_cmd(&mut self, cmd: &str) {
        self.status.clear();
        self.status_err = false;
        let r = self.exec(cmd);
        self.report(r);
    }

    /// A command's outcome on the status line.
    fn report(&mut self, r: Res<()>) {
        match r {
            Ok(()) => {}
            // Esc in a prompt, ^C on a query: said, not shown as an error
            Err(e) if e == CANCELLED => self.msg(CANCELLED),
            Err(e) => self.error(e),
        }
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

    /// The current sheet. Commands always have one: `exec` refuses to run without, and the app
    /// stops when the last sheet is closed.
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

    /// Table column `col` of the cursor row, as text (empty for NULL); tables and views.
    fn cursor_value(&self, col: &str) -> Res<String> {
        let s = self.sh();
        let sql = format!("SELECT CAST({} AS VARCHAR) FROM {}", q(col), s.table.row(s.cur_row));
        let v: Option<String> = self.db.conn.query_row(&sql, [], |r| r.get(0)).map_err(err)?;
        Ok(v.unwrap_or_default())
    }

    /// Condition for the rows a command works on: the selected ones, or the cursor row.
    /// By rowid: for tables (commands that change rows turn a view into a table first).
    fn rows_cond(&self, selected: bool) -> String {
        if selected { q(SEL) } else { format!("rowid = {}", self.sh().cur_row) }
    }

    fn body(&self) -> u64 {
        // menu bar, header, status line
        self.height.saturating_sub(3).max(1) as u64
    }


    /// A prompt; its history is the one of its kind (sql, regex, path...: `history_key`).
    fn ask(&mut self, label: &str, init: &str) -> Res<String> {
        self.prompt(label, init, history_key(label)).ok_or_else(|| CANCELLED.to_string())
    }

    /// A prompt for a cell value (its label names the column): the "value" history.
    fn ask_value(&mut self, label: &str, init: &str) -> Res<String> {
        self.prompt(label, init, Some("value")).ok_or_else(|| CANCELLED.to_string())
    }

    fn ask_num(&mut self, label: &str) -> Res<u64> {
        let v = self.ask(label, "")?;
        v.trim().parse().map_err(|_| format!("not a number: {v}"))
    }
}
