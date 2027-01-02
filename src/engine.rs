//! DuckDB-backed sheets.
//!
//! Every sheet is a DuckDB table whose `rowid` is 0..n-1 in display order, plus a
//! hidden BOOLEAN selection column. Operations that reorder or remove rows build
//! a new table (`CREATE TABLE AS ... ORDER BY`); edits and selections are UPDATEs
//! that keep rowids. Paging is then a rowid range scan, whatever the size.

use duckdb::Connection;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

/// Hidden selection column present in every sheet table.
pub const SEL: &str = "__rd_sel";

pub fn q(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

pub fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub type Res<T> = Result<T, String>;

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The working database: a temporary DuckDB file, so tables larger than memory spill to disk.
pub struct Db {
    pub conn: Rc<Connection>,
    next: Cell<u64>,
    path: Option<PathBuf>,
}

impl Db {
    /// `None` opens an in-memory database (tests).
    pub fn open(path: Option<PathBuf>) -> Res<Db> {
        let conn = match &path {
            Some(p) => {
                let _ = std::fs::remove_file(p);
                Connection::open(p)
            }
            None => Connection::open_in_memory(),
        }
        .map_err(err)?;
        conn.execute_batch("SET preserve_insertion_order = true;").map_err(err)?;
        Ok(Db { conn: Rc::new(conn), next: Cell::new(0), path })
    }

    pub fn fresh_name(&self) -> String {
        self.next.set(self.next.get() + 1);
        format!("t{}", self.next.get())
    }

    pub fn adopt(&self, name: String) -> Rc<Table> {
        Rc::new(Table { name, view: false, deps: vec![], conn: self.conn.clone() })
    }

    /// A view; `deps` are the tables it reads, kept alive as long as it is.
    pub fn adopt_view(&self, name: String, deps: Vec<Rc<Table>>) -> Rc<Table> {
        Rc::new(Table { name, view: true, deps, conn: self.conn.clone() })
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
            let _ = std::fs::remove_file(p.with_extension("duckdb.wal"));
        }
    }
}

/// A sheet table, dropped when the last sheet or undo step using it goes away.
pub struct Table {
    pub name: String,
    /// A DuckDB VIEW: no data of its own, no rowid; paged with LIMIT/OFFSET.
    pub view: bool,
    #[allow(dead_code)]
    deps: Vec<Rc<Table>>,
    conn: Rc<Connection>,
}

impl Table {
    pub fn q(&self) -> String {
        q(&self.name)
    }

    /// Row `r` alone, as a relation to read from: by rowid in a table, by position in a view.
    pub fn row(&self, r: u64) -> String {
        if self.view { format!("(SELECT * FROM {} LIMIT 1 OFFSET {r})", self.q()) } else { format!("(SELECT * FROM {} WHERE rowid = {r})", self.q()) }
    }

    /// Clause keeping display order when reading the whole relation (views keep scan order).
    pub fn order(&self) -> &'static str {
        if self.view { "" } else { " ORDER BY rowid" }
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        let kind = if self.view { "VIEW" } else { "TABLE" };
        let _ = self.conn.execute_batch(&format!("DROP {kind} IF EXISTS {}", q(&self.name)));
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cast {
    Int,
    Float,
    Currency,
    Date,
    /// Date and time in UTC: a time with a zone, shown in the one set with zT.
    DateUtc,
    Str,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Int,
    Float,
    Currency,
    Date,
    Str,
    Struct,
    /// DuckDB JSON values (objects, arrays or scalars).
    Json,
    List,
    Other,
}

impl Kind {
    pub fn of_sql(ty: &str) -> Kind {
        let t = ty.to_uppercase();
        if t == "JSON" {
            Kind::Json
        // lists first: a list of structs is `STRUCT(...)[]` (a struct ending with a list field ends with `)`)
        } else if t.ends_with(']') || t.starts_with("LIST") {
            Kind::List
        } else if t.starts_with("STRUCT") || t.starts_with("UNION") {
            Kind::Struct
        } else if t.starts_with("MAP") {
            Kind::Other
        } else if t.contains("INT") {
            Kind::Int
        } else if t.starts_with("DOUBLE") || t.starts_with("FLOAT") || t.starts_with("REAL") || t.starts_with("DECIMAL") {
            Kind::Float
        } else if t.starts_with("DATE") || t.starts_with("TIME") {
            Kind::Date
        } else {
            Kind::Str
        }
    }

    pub fn numeric(self) -> bool {
        matches!(self, Kind::Int | Kind::Float | Kind::Currency)
    }

    /// Marker shown after the column name: a character for the type.
    pub fn marker(self) -> &'static str {
        match self {
            Kind::Int => "#",
            Kind::Float => "%",
            Kind::Currency => "$",
            Kind::Date => "@",
            Kind::Struct | Kind::Json => "{}",
            Kind::List => "[]",
            Kind::Str | Kind::Other => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Src {
    /// A real column of the sheet table.
    Base(String),
    /// A SQL expression over the table's columns.
    Expr(String),
}

#[derive(Clone, Debug)]
pub struct Column {
    pub name: String,
    pub src: Src,
    /// SQL type of the source (before `cast`).
    pub ty: String,
    pub cast: Option<Cast>,
    /// 0 = automatic.
    pub width: u16,
    pub hidden: bool,
    pub key: bool,
    pub aggs: Vec<String>,
    /// Display format: strftime for dates and times, printf for numbers. None: the default.
    pub format: Option<String>,
    /// Made by `(` from the column with this expression: `)` folds it back.
    pub expanded_from: Option<String>,
}

impl Column {
    pub fn base(name: &str, ty: &str) -> Column {
        Column { name: name.into(), src: Src::Base(name.into()), ty: ty.into(), cast: None, width: 0, hidden: false, key: false, aggs: vec![], format: None, expanded_from: None }
    }

    pub fn raw(&self) -> String {
        match &self.src {
            Src::Base(n) => q(n),
            Src::Expr(e) => format!("({e})"),
        }
    }

    /// The SQL expression of the displayed value.
    pub fn expr(&self) -> String {
        let r = self.raw();
        match self.cast {
            None => r,
            Some(Cast::Int) => format!("TRY_CAST({r} AS BIGINT)"),
            Some(Cast::Float) => format!("TRY_CAST({r} AS DOUBLE)"),
            // date and time: a date alone becomes midnight
            Some(Cast::Date) => format!("TRY_CAST({r} AS TIMESTAMP)"),
            // a time without a zone is taken as UTC; one with a zone (or an offset written after it) is kept
            Some(Cast::DateUtc) => format!(
                "CASE WHEN typeof({r}) = 'TIMESTAMP WITH TIME ZONE' OR regexp_matches(CAST({r} AS VARCHAR), '\\d:\\d{{2}}(:\\d{{2}}(\\.\\d+)?)?\\s*(Z|[+-]\\d{{2}}(:?\\d{{2}})?)$') \
                 THEN TRY_CAST({r} AS TIMESTAMPTZ) ELSE TRY_CAST(CAST(TRY_CAST({r} AS TIMESTAMP) AS VARCHAR) || '+00' AS TIMESTAMPTZ) END"
            ),
            // a JSON string becomes its text, without the JSON quotes
            Some(Cast::Str) if Kind::of_sql(&self.ty) == Kind::Json => format!("CASE json_type({r}) WHEN 'VARCHAR' THEN json_extract_string({r}, '$') ELSE CAST({r} AS VARCHAR) END"),
            Some(Cast::Str) => format!("CAST({r} AS VARCHAR)"),
            // Strips currency symbols and thousands separators.
            Some(Cast::Currency) => format!("TRY_CAST(regexp_replace(CAST({r} AS VARCHAR), '[^0-9.eE+-]', '', 'g') AS DOUBLE)"),
        }
    }

    pub fn kind(&self) -> Kind {
        match self.cast {
            None => Kind::of_sql(&self.ty),
            Some(Cast::Int) => Kind::Int,
            Some(Cast::Float) => Kind::Float,
            Some(Cast::Currency) => Kind::Currency,
            Some(Cast::Date | Cast::DateUtc) => Kind::Date,
            Some(Cast::Str) => Kind::Str,
        }
    }

    /// The value as text on screen: JSON strings without their quotes.
    pub fn display(&self) -> String {
        let e = self.expr();
        if let Some(f) = self.effective_format() {
            return match self.kind() {
                Kind::Date => format!("strftime({e}, {})", lit(&f)),
                _ => format!("printf({}, {e})", lit(&f)),
            };
        }
        if self.kind() == Kind::Json {
            // JSON strings without quotes, JSON null as an empty cell
            format!("CASE json_type({e}) WHEN 'VARCHAR' THEN json_extract_string({e}, '$') WHEN 'NULL' THEN NULL ELSE CAST({e} AS VARCHAR) END")
        } else {
            format!("CAST({e} AS VARCHAR)")
        }
    }

    /// The format used on screen: the column's own, else full date and time for `@` columns.
    pub fn effective_format(&self) -> Option<String> {
        match (&self.format, self.kind()) {
            (Some(f), Kind::Date | Kind::Int | Kind::Float | Kind::Currency) => Some(f.clone()),
            (None, _) if self.cast == Some(Cast::Date) => Some(DATETIME.into()),
            (None, _) if self.cast == Some(Cast::DateUtc) => Some(format!("{DATETIME} %z")),
            _ => None,
        }
    }

    /// `expr AS "name"`, for building derived tables and exports.
    pub fn aliased(&self) -> String {
        format!("{} AS {}", self.expr(), q(&self.name))
    }
}

/// SQL for an aggregator applied to an expression.
/// How `@` columns are shown unless a format is set.
pub const DATETIME: &str = "%Y-%m-%d %H:%M:%S";

pub fn agg_sql(agg: &str, e: &str) -> Option<String> {
    Some(match agg {
        "sum" | "min" | "max" | "count" | "median" | "mode" | "first" | "last" => format!("{agg}({e})"),
        "mean" | "avg" => format!("avg({e})"),
        "distinct" => format!("count(DISTINCT {e})"),
        "stdev" => format!("stddev_samp({e})"),
        "list" => format!("list({e})"),
        "list_distinct" => format!("list(DISTINCT {e})"),
        _ => return None,
    })
}

/// Name and description, as offered by `+` and `z+`.
pub const AGGREGATORS: &[(&str, &str)] = &[
    ("sum", "total"),
    ("mean", "average"),
    ("min", "smallest value"),
    ("max", "largest value"),
    ("count", "values that are not null"),
    ("distinct", "number of different values"),
    ("median", "middle value"),
    ("mode", "most frequent value"),
    ("stdev", "standard deviation"),
    ("first", "first value"),
    ("last", "last value"),
    ("list", "every value, as a list"),
    ("list_distinct", "every different value, as a list"),
];

/// A freshly created sheet table.
pub struct NewTable {
    pub schema: Vec<(String, String)>,
    pub nrows: u64,
}

pub fn create_sql(name: &str, select: &str) -> String {
    format!("CREATE TABLE {} AS {select};", q(name))
}

pub fn view_sql(name: &str, select: &str) -> String {
    format!("CREATE VIEW {} AS {select};", q(name))
}

/// Creates view `name`; its rows are in the scan order of `select`.
pub fn create_view(c: &Connection, name: &str, select: &str) -> duckdb::Result<NewTable> {
    c.execute_batch(&view_sql(name, select))?;
    let info = (|| -> duckdb::Result<NewTable> {
        let schema = schema(c, name)?;
        let nrows = c.query_row(&format!("SELECT count(*) FROM {}", q(name)), [], |r| r.get::<_, i64>(0))? as u64;
        Ok(NewTable { schema, nrows })
    })();
    if info.is_err() {
        let _ = c.execute_batch(&format!("DROP VIEW IF EXISTS {}", q(name)));
    }
    info
}

/// Creates `name` from a SELECT that must yield the SEL column, rows in display order.
/// Runs on a worker connection.
pub fn create_table(c: &Connection, name: &str, select: &str) -> duckdb::Result<NewTable> {
    c.execute_batch(&create_sql(name, select))?;
    let info = (|| -> duckdb::Result<NewTable> {
        let schema = schema(c, name)?;
        let nrows = c.query_row(&format!("SELECT count(*) FROM {}", q(name)), [], |r| r.get::<_, i64>(0))? as u64;
        Ok(NewTable { schema, nrows })
    })();
    if info.is_err() {
        let _ = c.execute_batch(&format!("DROP TABLE IF EXISTS {}", q(name)));
    }
    info
}

pub fn schema(c: &Connection, table: &str) -> duckdb::Result<Vec<(String, String)>> {
    let mut s = c.prepare("SELECT name, type FROM pragma_table_info(?) ORDER BY cid")?;
    s.query_map([table], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
}

/// Builds the sheet columns of a new table, keeping the settings of `old` columns that still exist.
pub fn sync_cols(old: &[Column], schema: &[(String, String)]) -> Vec<Column> {
    let real = |n: &str| schema.iter().find(|(s, _)| s == n);
    let mut cols: Vec<Column> = old
        .iter()
        .filter_map(|c| match &c.src {
            Src::Base(b) => real(b).map(|(_, t)| Column { ty: t.clone(), ..c.clone() }),
            Src::Expr(_) => Some(c.clone()),
        })
        .collect();
    for (n, t) in schema {
        if n != SEL && !old.iter().any(|c| c.src == Src::Base(n.clone())) {
            cols.push(Column::base(n, t));
        }
    }
    cols
}

pub struct Row {
    pub sel: bool,
    pub cells: Vec<Option<String>>,
    /// Indexes of cells holding an error message instead of a value.
    pub errs: Vec<usize>,
}

/// Rows `start..end` of the given columns, as display strings.
pub fn fetch(c: &Connection, t: &str, view: bool, cols: &[&Column], start: u64, end: u64) -> duckdb::Result<Vec<Row>> {
    let shown: Vec<String> = cols.iter().map(|c| c.display()).collect();
    fetch_exprs(c, t, view, &shown, start, end)
}

/// Rows `start..end` of the given display expressions (text).
fn fetch_exprs(c: &Connection, t: &str, view: bool, exprs: &[String], start: u64, end: u64) -> duckdb::Result<Vec<Row>> {
    let mut sel = vec![q(SEL)];
    sel.extend(exprs.iter().cloned());
    // A view keeps the scan order of its tables (preserve_insertion_order), so LIMIT/OFFSET is stable.
    let (sql, a, b) = if view {
        (format!("SELECT {} FROM {} LIMIT ? OFFSET ?", sel.join(", "), q(t)), (end - start) as i64, start as i64)
    } else {
        (format!("SELECT {} FROM {} WHERE rowid >= ? AND rowid < ? ORDER BY rowid", sel.join(", "), q(t)), start as i64, end as i64)
    };
    let mut s = c.prepare(&sql)?;
    let n = exprs.len();
    s.query_map([a, b], |r| {
        Ok(Row { sel: r.get(0)?, cells: (1..=n).map(|i| r.get(i)).collect::<duckdb::Result<_>>()?, errs: vec![] })
    })?
    .collect()
}

pub fn count_sel(c: &Connection, t: &str) -> duckdb::Result<u64> {
    c.query_row(&format!("SELECT count(*) FROM {} WHERE {}", q(t), q(SEL)), [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
}

/// `SELECT` of every column with the selection reset, for derived sheets.
pub fn copy_select(t: &str) -> String {
    format!("SELECT * REPLACE (false AS {}) FROM {}", q(SEL), q(t))
}

/// Builds a VALUES relation of strings, for small meta sheets.
pub fn values_select(names: &[&str], rows: &[Vec<String>]) -> String {
    let cols: Vec<String> = names.iter().map(|n| q(n)).collect();
    if rows.is_empty() {
        let nulls: Vec<String> = cols.iter().map(|c| format!("NULL::VARCHAR AS {c}")).collect();
        return format!("SELECT {}, false AS {} WHERE false", nulls.join(", "), q(SEL));
    }
    let vals: Vec<String> =
        rows.iter().map(|r| format!("({})", r.iter().map(|v| lit(v)).collect::<Vec<_>>().join(", "))).collect();
    format!("SELECT *, false AS {} FROM (VALUES {}) v({})", q(SEL), vals.join(", "), cols.join(", "))
}

/// Makes names unique by suffixing duplicates.
pub fn dedupe(names: &mut [String]) {
    let mut seen = std::collections::HashSet::new();
    for n in names.iter_mut() {
        let base = n.clone();
        let mut i = 1;
        while !seen.insert(n.to_lowercase()) {
            i += 1;
            *n = format!("{base}_{i}");
        }
    }
}


/// Like `fetch`, but a column whose expression fails (a computed column calling a function that
/// errors on some values) does not hide the others: its failing cells hold the error message,
/// listed in `Row::errs`. Per failing column: one query with TRY() for the cells that work, then
/// one query for each cell TRY left empty, to tell an empty value from an error.
pub fn fetch_tolerant(c: &Connection, t: &str, view: bool, cols: &[&Column], start: u64, end: u64) -> duckdb::Result<Vec<Row>> {
    match fetch(c, t, view, cols, start, end) {
        Ok(rows) => return Ok(rows),
        Err(e) if cols.is_empty() => return Err(e),
        Err(_) => {}
    }
    // The rows themselves (and their selection) must be readable; the columns are tried one by one.
    let mut rows = fetch_exprs(c, t, view, &[], start, end)?;
    let cell = |e: &str, at: u64| -> Result<Option<String>, String> {
        fetch_exprs(c, t, view, &[e.to_string()], at, at + 1)
            .map(|mut one| one.pop().and_then(|mut o| o.cells.pop().flatten()))
            .map_err(|e| e.to_string().lines().next().unwrap_or("error").to_string())
    };
    for (j, col) in cols.iter().enumerate() {
        let shown = col.display();
        if let Ok(one) = fetch_exprs(c, t, view, std::slice::from_ref(&shown), start, end) {
            rows.iter_mut().zip(one).for_each(|(r, mut o)| r.cells.push(o.cells.pop().flatten()));
            continue;
        }
        // TRY gives the working cells at once (not every function allows it: then all cell by cell)
        let tried: Vec<Option<String>> = match fetch_exprs(c, t, view, &[format!("TRY({shown})")], start, end) {
            Ok(one) => one.into_iter().map(|mut o| o.cells.pop().flatten()).collect(),
            Err(_) => vec![None; rows.len()],
        };
        for (k, r) in rows.iter_mut().enumerate() {
            match tried.get(k).cloned().flatten() {
                Some(v) => r.cells.push(Some(v)),
                None => match cell(&shown, start + k as u64) {
                    Ok(v) => r.cells.push(v),
                    Err(msg) => {
                        r.cells.push(Some(msg));
                        r.errs.push(j);
                    }
                },
            }
        }
    }
    Ok(rows)
}

/// Deletes the temporary files (working database, piped input, clipboard) that rustydata
/// processes no longer running left in `dir`, after a crash. Their names hold the process id;
/// a process is known to be gone when Linux's /proc has no entry for it (elsewhere: nothing is
/// deleted). Returns how many files were removed.
pub fn clean_stale_temp_files(dir: &std::path::Path) -> usize {
    if !std::path::Path::new("/proc/self").exists() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut removed = 0;
    for e in entries.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix("rustydata-").map(|r| r.strip_prefix("clip-").unwrap_or(r)) else { continue };
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let tail = &rest[digits.len()..];
        let ours = tail.starts_with(".duckdb") || tail.starts_with("-stdin.") || tail == ".tsv";
        let Ok(pid) = digits.parse::<u32>() else { continue };
        if ours && pid != std::process::id() && !std::path::Path::new(&format!("/proc/{pid}")).exists() && std::fs::remove_file(e.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    #[test]
    fn stale_temp_files_are_removed() {
        let dir = std::env::temp_dir().join(format!("rustydata-cleanup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let me = std::process::id();
        let gone = 4_000_000_000u32; // above any real pid
        for n in [format!("rustydata-{gone}.duckdb"), format!("rustydata-{gone}.duckdb.wal"), format!("rustydata-{gone}-stdin.json"), format!("rustydata-clip-{gone}.tsv"), format!("rustydata-{me}.duckdb"), "rustydata-notes.txt".into(), format!("other-{gone}.duckdb")] {
            std::fs::write(dir.join(n), "x").unwrap();
        }
        assert_eq!(super::clean_stale_temp_files(&dir), 4);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [format!("other-{gone}.duckdb"), format!("rustydata-{me}.duckdb"), "rustydata-notes.txt".into()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
