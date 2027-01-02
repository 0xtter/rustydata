//! Loaders turn a path into SQL relations that DuckDB can read.
//!
//! A loader never parses data itself: it returns the SQL for a DuckDB reader
//! (`read_csv(...)`, `read_json(...)`, an attached database table, ...), and the
//! engine materializes it into a sheet. To add a format, implement [`Loader`]
//! and add it to [`registry`]. A loader for a format DuckDB cannot read can
//! create a table itself in `open` and return its name as the relation.

use crate::engine::{lit, q};
use duckdb::Connection;
use std::cell::Cell;

#[derive(Default, Clone, Debug)]
pub struct Options {
    /// Force a loader by name (`-f csv`), instead of guessing from the extension.
    pub filetype: Option<String>,
    pub delimiter: Option<String>,
    pub header: Option<bool>,
    /// Raw extra DuckDB reader arguments, e.g. `all_varchar=true, sample_size=-1`.
    pub reader_opts: Option<String>,
}

pub enum RelKind {
    /// Rows of data: opened as a regular sheet.
    Data,
    /// A list of tables (columns `database`, `schema`, `name`): Enter opens one.
    Catalog,
}

pub struct Relation {
    pub title: String,
    /// A SQL relation usable after FROM: a table function call, a table name or `(SELECT ...)`.
    pub sql: String,
    pub kind: RelKind,
    /// Statements to run before `sql` (e.g. ATTACH), kept for the SQL history.
    pub setup: Vec<String>,
    /// Open as a view instead of copying the data (the relation is already a table).
    pub lazy: bool,
}

pub trait Loader {
    /// Filetype name, used by `-f`.
    fn name(&self) -> &'static str;
    /// Lowercase extensions (without dot) this loader handles.
    fn extensions(&self) -> &'static [&'static str];
    /// URL schemes this loader handles (`postgres` for `postgres://...`), checked before extensions.
    fn schemes(&self) -> &'static [&'static str] {
        &[]
    }
    fn open(&self, conn: &Connection, path: &str, opts: &Options) -> Result<Vec<Relation>, String>;
}

/// A DuckDB table function reader such as `read_csv` or `read_parquet`.
struct Reader {
    name: &'static str,
    exts: &'static [&'static str],
    func: &'static str,
    /// Builds the extra named arguments from the options.
    args: fn(&Options) -> Vec<String>,
}

fn no_args(_: &Options) -> Vec<String> {
    vec![]
}

fn csv_args(o: &Options) -> Vec<String> {
    let mut a = vec![];
    if let Some(d) = &o.delimiter {
        a.push(format!("delim = {}", lit(&unescape(d))));
    }
    if let Some(h) = o.header {
        a.push(format!("header = {h}"));
    }
    a
}

fn tsv_args(o: &Options) -> Vec<String> {
    let mut a = csv_args(o);
    if o.delimiter.is_none() {
        a.push("delim = '\t'".into());
    }
    a
}

/// `\t` typed on a command line means a tab.
fn unescape(s: &str) -> String {
    s.replace("\\t", "\t")
}

impl Loader for Reader {
    fn name(&self) -> &'static str {
        self.name
    }
    fn extensions(&self) -> &'static [&'static str] {
        self.exts
    }
    fn open(&self, _: &Connection, path: &str, opts: &Options) -> Result<Vec<Relation>, String> {
        let mut args = vec![lit(path)];
        args.extend((self.args)(opts));
        if let Some(r) = &opts.reader_opts {
            args.push(r.clone());
        }
        Ok(vec![Relation { title: title_of(path), sql: format!("{}({})", self.func, args.join(", ")), kind: RelKind::Data, setup: vec![], lazy: false }])
    }
}

/// A database file attached read-only (DuckDB natively, SQLite through DuckDB's extension).
struct Attach {
    name: &'static str,
    exts: &'static [&'static str],
    schemes: &'static [&'static str],
    /// `TYPE` given to ATTACH, None for a DuckDB file.
    ty: Option<&'static str>,
}

thread_local! {
    static ATTACH_N: Cell<u32> = const { Cell::new(0) };
}

impl Loader for Attach {
    fn name(&self) -> &'static str {
        self.name
    }
    fn extensions(&self) -> &'static [&'static str] {
        self.exts
    }
    fn schemes(&self) -> &'static [&'static str] {
        self.schemes
    }
    fn open(&self, conn: &Connection, path: &str, opts: &Options) -> Result<Vec<Relation>, String> {
        let n = ATTACH_N.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        let alias = format!("src{n}");
        let ty = self.ty.map(|t| format!(", TYPE {t}")).unwrap_or_default();
        // --reader-opts: more ATTACH options (TOKEN '...', DISABLE_SSL true for a quack server)
        let more = opts.reader_opts.as_deref().filter(|o| !o.trim().is_empty()).map(|o| format!(", {o}")).unwrap_or_default();
        // rustydata never writes to a source; quack refuses READ_ONLY (it is read-write only)
        let mode = if self.ty == Some("quack") { "" } else { "READ_ONLY" };
        let opts = [mode.to_string(), ty, more].concat();
        let attach = format!("ATTACH {} AS {} ({});", lit(path), q(&alias), opts.trim_start_matches(", "));
        conn.execute_batch(&attach).map_err(|e| {
            let e = e.to_string();
            // a server on another DuckDB version answers a bare HTTP 500
            if self.ty == Some("quack") && e.contains("HTTP 500") {
                let v: String = conn.query_row("SELECT version()", [], |r| r.get(0)).unwrap_or_default();
                format!("{e}\nthe quack server may run another DuckDB version: client and server need the same one (rustydata has DuckDB {v})")
            } else {
                e
            }
        })?;
        let list = format!(
            "(SELECT database_name AS database, schema_name AS schema, table_name AS name, 'table' AS type, \
               estimated_size AS rows, column_count AS columns FROM duckdb_tables() WHERE database_name = {a} \
             UNION ALL SELECT database_name, schema_name, view_name, 'view', NULL, NULL FROM duckdb_views() \
               WHERE database_name = {a} AND NOT internal ORDER BY 1, 2, 3)",
            a = lit(&alias)
        );
        let names: Vec<(String, String)> = conn
            .prepare(&format!("SELECT schema, name FROM {list}"))
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(|e| e.to_string())?;
        Ok(vec![if let [(schema, name)] = names.as_slice() {
            Relation { title: name.clone(), sql: format!("{}.{}.{}", q(&alias), q(schema), q(name)), kind: RelKind::Data, setup: vec![attach.clone()], lazy: true }
        } else {
            Relation { title: title_of(path), sql: list, kind: RelKind::Catalog, setup: vec![attach], lazy: false }
        }])
    }
}

pub fn registry() -> Vec<Box<dyn Loader>> {
    vec![
        Box::new(Reader { name: "csv", exts: &["csv", "txt"], func: "read_csv", args: csv_args }),
        Box::new(Reader { name: "tsv", exts: &["tsv", "tab"], func: "read_csv", args: tsv_args }),
        Box::new(Reader { name: "json", exts: &["json", "jsonl", "ndjson"], func: "read_json", args: no_args }),
        Box::new(Reader { name: "parquet", exts: &["parquet", "pq"], func: "read_parquet", args: no_args }),
        Box::new(Reader { name: "xlsx", exts: &["xlsx"], func: "read_xlsx", args: no_args }),
        Box::new(Attach { name: "duckdb", exts: &["duckdb", "ddb", "db"], schemes: &[], ty: None }),
        Box::new(Attach { name: "sqlite", exts: &["sqlite", "sqlite3"], schemes: &["sqlite"], ty: Some("sqlite") }),
        // databases on a server, through DuckDB's postgres, mysql and motherduck extensions
        Box::new(Attach { name: "postgres", exts: &[], schemes: &["postgres", "postgresql"], ty: Some("postgres") }),
        Box::new(Attach { name: "mysql", exts: &[], schemes: &["mysql"], ty: Some("mysql") }),
        Box::new(Attach { name: "motherduck", exts: &[], schemes: &["md", "motherduck"], ty: None }),
        // another DuckDB serving its database (quack_serve), through the quack extension
        Box::new(Attach { name: "quack", exts: &[], schemes: &["quack"], ty: Some("quack") }),
    ]
}

/// Extension used to pick a loader: lowercase, compression suffix removed.
/// Schemes of remote files that DuckDB reads itself (httpfs, azure; installed on first use): the
/// file's extension still picks the reader.
const REMOTE: &[&str] = &["s3", "s3a", "s3n", "gs", "gcs", "r2", "http", "https", "hf", "az", "azure", "abfss"];

/// The URL scheme of a path, lowercase: `s3` for `s3://bucket/x`, `md` for `md:db`.
pub fn scheme(path: &str) -> Option<String> {
    let (s, rest) = path.split_once(':')?;
    // more than one letter: not a Windows drive (C:\...)
    let named = s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '+');
    (named && (rest.starts_with("//") || s.eq_ignore_ascii_case("md"))).then(|| s.to_lowercase())
}

pub fn is_remote(path: &str) -> bool {
    scheme(path).is_some_and(|s| REMOTE.contains(&s.as_str()))
}

/// A path without its URL query or fragment (`?versionId=...`).
fn strip_query(path: &str) -> &str {
    if is_remote(path) { path.split(['?', '#']).next().unwrap_or(path) } else { path }
}

/// S3 and Azure credentials from their usual chain (environment variables, ~/.aws with
/// AWS_PROFILE, az login...), set up once per session. None when there is nothing to set up or it
/// fails: the read then goes without credentials (public data), and an access error shows if any.
fn credentials(conn: &Connection, scheme: &str) -> Option<String> {
    let (ty, name) = match scheme {
        "s3" | "s3a" | "s3n" => ("s3", "__rd_s3"),
        "az" | "azure" | "abfss" => ("azure", "__rd_azure"),
        _ => return None,
    };
    let have: i64 = conn.query_row(&format!("SELECT count(*) FROM duckdb_secrets() WHERE type = {}", lit(ty)), [], |r| r.get(0)).unwrap_or(0);
    if have > 0 {
        return None;
    }
    let profile = match std::env::var("AWS_PROFILE") {
        Ok(p) if ty == "s3" && !p.is_empty() => format!(", PROFILE {}", lit(&p)),
        _ => String::new(),
    };
    let stmt = format!("CREATE SECRET IF NOT EXISTS {name} (TYPE {ty}, PROVIDER credential_chain{profile});");
    conn.execute_batch(&stmt).ok().map(|()| stmt)
}

pub fn extension(path: &str) -> String {
    let path = strip_query(path);
    let file = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let file = ["gz", "zst"].iter().fold(file, |f, c| f.strip_suffix(&format!(".{c}")).map(str::to_string).unwrap_or(f));
    file.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default()
}

pub fn open(conn: &Connection, path: &str, opts: &Options) -> Result<Vec<Relation>, String> {
    let from_stdin = path == "-";
    let stdin_copy;
    let path = if path == "-" {
        stdin_copy = stdin_to_file()?;
        stdin_copy.as_str()
    } else {
        path
    };
    let loaders = registry();
    let loader = match &opts.filetype {
        Some(ft) => loaders.iter().find(|l| l.name() == ft).ok_or_else(|| {
            let names: Vec<_> = loaders.iter().map(|l| l.name()).collect();
            format!("unknown filetype {ft} (known: {})", names.join(", "))
        })?,
        None => {
            // a URL scheme first (postgres://...), else the extension (also of a remote file)
            let by_scheme = scheme(path).and_then(|s| loaders.iter().find(|l| l.schemes().contains(&s.as_str())));
            let ext = extension(path);
            // Unknown extensions go to the CSV reader, whose sniffer also handles plain text.
            by_scheme.or_else(|| loaders.iter().find(|l| l.extensions().contains(&ext.as_str()))).unwrap_or(&loaders[0])
        }
    };
    let mut rels = loader.open(conn, path, opts)?;
    if from_stdin {
        rels.iter_mut().for_each(|r| r.title = "stdin".into());
    }
    if is_remote(path) {
        let setup = scheme(path).and_then(|s| credentials(conn, &s));
        for r in &mut rels {
            r.setup.extend(setup.clone());
            // Remote Parquet: a view, DuckDB fetches only the parts it reads. A remote CSV or
            // JSON is copied: a view would download it again on every scroll.
            r.lazy = loader.name() == "parquet";
        }
    }
    Ok(rels)
}

pub fn title_of(path: &str) -> String {
    let path = strip_query(path);
    let file = path.rsplit('/').next().unwrap_or(path);
    file.split('.').next().filter(|s| !s.is_empty()).unwrap_or(file).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_schemes() {
        assert_eq!(scheme("s3://bucket/logs/a.parquet").as_deref(), Some("s3"));
        assert_eq!(scheme("HTTPS://x.org/a.csv").as_deref(), Some("https"));
        assert_eq!(scheme("md:my_db").as_deref(), Some("md"));
        assert_eq!(scheme("C:\\data\\a.csv"), None);
        assert_eq!(scheme("data/a:b.csv"), None);
        assert!(is_remote("gs://b/x.csv") && !is_remote("postgres://h/db") && !is_remote("a.csv"));
        assert_eq!(extension("s3://b/x.parquet?versionId=3"), "parquet");
        assert_eq!(title_of("https://x.org/sales.csv.gz?t=1"), "sales");
        let pg = registry().into_iter().find(|l| l.schemes().contains(&"postgresql")).map(|l| l.name());
        assert_eq!(pg, Some("postgres"));
    }

    #[test]
    fn sniff_piped_data() {
        assert_eq!(sniff(b"  {\"a\": 1}\n"), "json");
        assert_eq!(sniff(b"[1, 2]"), "json");
        assert_eq!(sniff(b"\xEF\xBB\xBF{}"), "json");
        assert_eq!(sniff(b"PAR1...."), "parquet");
        assert_eq!(sniff(b"a,b\n1,2\n"), "csv");
        assert_eq!(sniff(b""), "csv");
    }

    #[test]
    fn extension_strips_compression() {
        assert_eq!(extension("a/b/Data.CSV.gz"), "csv");
        assert_eq!(extension("x.jsonl"), "jsonl");
        assert_eq!(extension("noext"), "");
        assert_eq!(title_of("/tmp/sales.2024.csv"), "sales");
    }

    #[test]
    fn csv_options_become_reader_args() {
        let c = Connection::open_in_memory().unwrap();
        let o = Options { delimiter: Some("\\t".into()), header: Some(false), reader_opts: Some("all_varchar=true".into()), ..Default::default() };
        let r = open(&c, "it's.csv", &o).unwrap();
        assert_eq!(r[0].sql, "read_csv('it''s.csv', delim = '\t', header = false, all_varchar=true)");
        let r = open(&c, "x.tsv", &Options::default()).unwrap();
        assert_eq!(r[0].sql, "read_csv('x.tsv', delim = '\t')");
        assert!(open(&c, "x", &Options { filetype: Some("nope".into()), ..Default::default() }).is_err());
    }
}

/// Piped input, saved to a temporary file so it can be sniffed and read like a file (and
/// reloaded). Its extension comes from its content: `{` or `[` is JSON, `PAR1` Parquet, else CSV.
/// Deleted when rustydata exits (the name holds the process id).
fn stdin_to_file() -> Result<String, String> {
    use std::io::Read;
    let mut data = vec![];
    std::io::stdin().read_to_end(&mut data).map_err(|e| format!("stdin: {e}"))?;
    let ext = sniff(&data);
    let path = std::env::temp_dir().join(format!("rustydata-{}-stdin.{ext}", std::process::id()));
    std::fs::write(&path, &data).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_string_lossy().into_owned())
}

/// File extension matching the start of some data.
pub fn sniff(data: &[u8]) -> &'static str {
    if data.starts_with(b"PAR1") {
        return "parquet";
    }
    let text = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data); // UTF-8 byte order mark
    match text.iter().find(|b| !b.is_ascii_whitespace()) {
        Some(b'{') | Some(b'[') => "json",
        _ => "csv",
    }
}
