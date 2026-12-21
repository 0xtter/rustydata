//! A sheet: its table, columns, cursor, row cache and column layout.

use super::*;

pub enum SheetKind {
    /// `source` is the relation it was loaded from, for reload.
    Data { source: Option<String> },
    /// `parent`: the sheet counted; selecting bins selects their rows there.
    Freq { src: Rc<Table>, src_cols: Vec<Column>, keys: Vec<String>, names: Vec<String>, parent: u64 },
    Catalog,
    /// DuckDB extensions; Enter installs and loads one.
    Extensions,
    /// DuckDB functions; Enter uses one on the `parent` sheet.
    Functions { parent: u64 },
    /// A directory listing; Enter opens a file or a folder.
    Directory { path: std::path::PathBuf },
    Columns { parent: u64 },
    Sheets,
    Meta,
}

pub enum Undo {
    Snap { table: Rc<Table>, cols: Vec<Column>, nrows: u64, sort: Vec<(String, bool)>, history: Vec<String> },
    Cell { row: u64, base: String, ty: String, old: Option<String> },
}

pub(crate) struct Cache {
    pub(crate) start: u64,
    pub(crate) sig: Vec<String>,
    pub(crate) rows: Vec<Row>,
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
    /// Rows grow to show whole cell contents (`v`).
    pub multiline: bool,
    /// `App::data_gen` when this sheet's rows were last counted (for views).
    pub(crate) seen_gen: u64,
    pub(crate) cache: Option<Cache>,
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

    pub(super) fn clamp(&mut self) {
        self.cur_row = self.cur_row.min(self.nrows.saturating_sub(1));
        self.cur_col = self.cur_col.min(self.vis().len().saturating_sub(1));
    }

    pub(super) fn nkeys(&self) -> usize {
        self.cols.iter().filter(|c| c.key && !c.hidden).count()
    }

    /// Moves keys to the front, keeping relative order.
    pub(super) fn order_keys(&mut self) {
        let (k, n): (Vec<Column>, Vec<Column>) = self.cols.drain(..).partition(|c| c.key);
        self.cols = k.into_iter().chain(n).collect();
    }

    pub(super) fn ensure_cache(&mut self, conn: &Connection, body: u64) -> duckdb::Result<()> {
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
        let rows = fetch_tolerant(conn, &self.table.name, self.table.view, &cols, start, end)?;
        self.cache = Some(Cache { start, sig, rows });
        Ok(())
    }

    /// Widest display value of visible column `j` in the cached rows, header included.
    pub(super) fn full_width(&self, j: usize) -> u16 {
        let c = &self.cols[self.vis()[j]];
        let arrow = self.sort.iter().any(|(e, _)| *e == c.expr()) as usize;
        let head = (c.name.width() + c.kind().marker().len() + arrow) as u16;
        let cells = self.cache.iter().flat_map(|k| &k.rows).map(|r| r.cells.get(j).and_then(|v| v.as_deref()).map_or(1, |s| clean(s, &UNICODE).width()));
        cells.map(|w| w as u16).fold(head, u16::max).max(1)
    }

    pub(super) fn auto_widths(&mut self) {
        for (j, i) in self.vis().into_iter().enumerate() {
            if self.cols[i].width == 0 {
                self.cols[i].width = self.full_width(j).min(MAX_AUTO_WIDTH);
            }
        }
    }

    /// Places visible columns on screen: (index into vis, x, width). Scrolls to show the cursor.
    pub(super) fn layout(&mut self, width: u16) -> Vec<(usize, u16, u16)> {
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

