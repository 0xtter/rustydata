//! Plugins: YAML files that add DuckDB macros (functions and table functions), commands and file
//! formats, with no Rust code. rustydata stays a viewer; what a field needs (decoding, IOCs, log
//! parsers...) comes as plugins, loaded from config.yaml (`plugins:`) or from the UI (`zL`).
//!
//! ```yaml
//! name: decode
//! description: base64, hex and URL decoding
//! extensions: [netquack]       # DuckDB extensions it needs (core, else community): loaded first
//! macros:                       # CREATE OR REPLACE MACRO name(args) AS sql (or AS TABLE table)
//!   - name: b64_text
//!     args: [s]
//!     sql: try(decode(from_base64(s)))
//!     help: base64 to text
//!   - name: read_syslog
//!     args: [path]
//!     table: SELECT ... FROM read_csv(path, ...)
//! commands:                     # each with one action: column, select, open or run
//!   - name: decode-base64
//!     key: zB                   # optional
//!     help: add a column with this column decoded from base64
//!     column: b64_text({col})   # a new column from this expression
//!     title: "{colname}_decoded"
//!   - name: select-ip
//!     ask: ["IP: "]             # answers are {1}, {2}... as SQL strings
//!     select: "{col} = {1}"
//! formats:                      # file formats: a table macro called with the path
//!   - name: syslog
//!     macro: read_syslog
//!     files: ["syslog*", "auth.log*", "messages*"]   # file names it opens by itself
//!     detect: '^\w{3} +\d+ [\d:]{8} '  # or a regex most of its first lines match
//!     generic: true             # it opens many kinds of files: tried after the other formats
//! ```
//!
//! In commands: `{col}` is the cursor column's SQL expression, `{colname}` its name, `{table}` the
//! sheet's table, `{value}` the cursor cell as a SQL string, `{1}`... the answers.

use crate::engine::lit;
use yaml_rust2::{Yaml, YamlLoader};

/// Plugins compiled into rustydata (`bundled/`): general ones, loaded when asked for (or when a
/// file needs their format). Field-specific ones come from plugin repositories.
pub const BUNDLED: &[(&str, &str)] = &[("text", include_str!("../bundled/text.yaml"))];

#[derive(Debug, Default)]
pub struct Plugin {
    pub name: String,
    pub description: String,
    /// DuckDB extensions installed and loaded before the macros (core ones, else community).
    pub extensions: Vec<String>,
    /// Plugins loaded before this one (their macros are used here).
    pub requires: Vec<String>,
    pub macros: Vec<Macro>,
    pub commands: Vec<Cmd>,
    pub formats: Vec<Format>,
    /// Checks run by `rustydata --check-plugin`.
    pub tests: Vec<Test>,
}

/// A check of a plugin: `sql` (with `{file}`: a file holding `file`) must give the rows `expect`
/// (each a list of its values, as text; None: NULL); `format`: that file (named `file_name`) opens
/// with this format.
#[derive(Debug, Default)]
pub struct Test {
    pub name: String,
    pub file: Option<String>,
    pub file_name: Option<String>,
    pub sql: Option<String>,
    pub expect: Vec<Row>,
    pub format: Option<String>,
}

/// One plugin of a repository's `index.yaml`.
#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub description: String,
    /// Its path in the repository.
    pub file: String,
}

#[derive(Debug)]
pub struct Macro {
    pub name: String,
    pub args: Vec<String>,
    /// The expression, or the query of a table macro.
    pub body: String,
    pub table: bool,
    pub help: String,
}

#[derive(Debug)]
pub struct Cmd {
    pub name: String,
    pub key: Option<String>,
    pub help: String,
    pub ask: Vec<String>,
    pub action: Action,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    /// A new column from an expression, named `title`.
    Column { expr: String, title: Option<String> },
    /// Selects the rows where the condition holds.
    Select(String),
    /// Opens a query as a new sheet.
    Open(String),
    /// Runs statements.
    Run(String),
}

#[derive(Debug)]
pub struct Format {
    pub name: String,
    pub macro_name: String,
    /// File name patterns (`*`, `?`) this format opens without being asked.
    pub files: Vec<String>,
    /// A regex most of a file's first lines match when it is in this format (any name).
    pub detect: Option<regex::Regex>,
    /// It opens many kinds of files (syslog, lines): tried after every other format.
    pub generic: bool,
}

impl Macro {
    pub fn sql(&self) -> String {
        format!("CREATE OR REPLACE MACRO {}({}) AS {}{}", self.name, self.args.join(", "), if self.table { "TABLE " } else { "" }, self.body.trim())
    }
}

impl Format {
    /// Whether at least half of these first lines of a file (and one) match `detect`.
    pub fn detects(&self, lines: &[String]) -> bool {
        let Some(re) = &self.detect else { return false };
        let n = lines.iter().filter(|l| re.is_match(l)).count();
        n > 0 && n * 2 >= lines.len()
    }

    /// Whether it opens this file by its name (the last part of the path). A file whose
    /// extension a built-in reader knows (`known`) only when the pattern names it (`*.evtx.json`).
    pub fn matches(&self, path: &str, known: impl Fn(&str) -> bool) -> bool {
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
        let ext = crate::loader::extension(&file);
        self.files.iter().map(|p| p.to_lowercase()).any(|p| glob(&p, &file) && (!known(&ext) || p.contains(&format!(".{ext}"))))
    }
}

/// The format that opens a file: by its name, else by its first lines (`lines`, read only then);
/// each time the specific formats first, in their order, then the generic ones.
pub fn choose<'a, T>(items: &'a [T], format: impl Fn(&T) -> &Format, path: &str, lines: impl FnOnce() -> Vec<String>) -> Option<&'a T> {
    let known = |e: &str| !e.is_empty() && crate::loader::registry().iter().any(|l| l.extensions().contains(&e));
    let ordered = || items.iter().filter(|i| !format(i).generic).chain(items.iter().filter(|i| format(i).generic));
    if let Some(i) = ordered().find(|i| format(i).matches(path, known)) {
        return Some(i);
    }
    let lines = lines();
    ordered().find(|i| format(i).detects(&lines))
}

/// `*` any text, `?` one character.
pub fn glob(pat: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (pat.chars().collect(), s.chars().collect());
    // the last `*` seen and where the text was then: on a mismatch, it takes one more character
    let (mut i, mut j, mut star, mut at) = (0, 0, None, 0);
    while j < s.len() {
        if i < p.len() && (p[i] == '?' || p[i] == s[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            (star, at) = (Some(i), j);
            i += 1;
        } else if let Some(st) = star {
            at += 1;
            (i, j) = (st + 1, at);
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

/// `{name}` in `template` replaced by its value, for each (name, value).
pub fn fill(template: &str, vars: &[(String, String)]) -> String {
    vars.iter().fold(template.to_string(), |t, (k, v)| t.replace(&format!("{{{k}}}"), v))
}

/// The variables of a command: cursor column, table, cell, answers (as SQL strings).
pub fn vars(col: &str, colname: &str, table: &str, value: Option<&str>, answers: &[String]) -> Vec<(String, String)> {
    let mut v = vec![
        ("col".to_string(), col.to_string()),
        ("colname".into(), colname.to_string()),
        ("table".into(), table.to_string()),
        ("value".into(), value.map_or("NULL".into(), lit)),
    ];
    v.extend(answers.iter().enumerate().map(|(i, a)| ((i + 1).to_string(), lit(a))));
    v
}

fn text(v: &Yaml) -> Option<String> {
    match v {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn list(v: &Yaml) -> Vec<String> {
    match v {
        Yaml::Array(a) => a.iter().filter_map(text).collect(),
        Yaml::Null | Yaml::BadValue => vec![],
        x => text(x).into_iter().collect(),
    }
}

/// An SQL identifier rustydata can write as it is.
fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

pub fn parse(src: &str) -> Result<Plugin, String> {
    let docs = YamlLoader::load_from_str(src).map_err(|e| e.to_string())?;
    let doc = docs.into_iter().next().ok_or("empty plugin")?;
    let get = |y: &Yaml, k: &str| y[k].clone();
    let s = |y: &Yaml, k: &str| text(&y[k]).unwrap_or_default();
    let name = s(&doc, "name");
    if name.is_empty() {
        return Err("a plugin needs a name".into());
    }
    let mut p = Plugin { name: name.clone(), description: s(&doc, "description"), extensions: list(&doc["extensions"]), requires: list(&doc["requires"]), ..Default::default() };
    if let Some(e) = p.extensions.iter().find(|e| !ident(e)) {
        return Err(format!("{name}: extension name {e:?}: letters, digits and _ only"));
    }
    let items = |k: &str| match get(&doc, k) {
        Yaml::Array(a) => Ok(a),
        Yaml::BadValue | Yaml::Null => Ok(vec![]),
        _ => Err(format!("{name}: {k} must be a list")),
    };
    for m in items("macros")? {
        let mname = s(&m, "name");
        if !ident(&mname) {
            return Err(format!("{name}: macro name {mname:?}: letters, digits and _ only"));
        }
        let (body, table) = match (text(&m["sql"]), text(&m["table"])) {
            (Some(b), None) => (b, false),
            (None, Some(b)) => (b, true),
            _ => return Err(format!("{name}: macro {mname}: give sql (an expression) or table (a query)")),
        };
        p.macros.push(Macro { name: mname, args: list(&m["args"]), body, table, help: s(&m, "help") });
    }
    for c in items("commands")? {
        let cname = s(&c, "name");
        if cname.is_empty() {
            return Err(format!("{name}: a command needs a name"));
        }
        let mut actions = vec![];
        if let Some(e) = text(&c["column"]) {
            actions.push(Action::Column { expr: e, title: text(&c["title"]) });
        }
        if let Some(e) = text(&c["select"]) {
            actions.push(Action::Select(e));
        }
        if let Some(e) = text(&c["open"]) {
            actions.push(Action::Open(e));
        }
        if let Some(e) = text(&c["run"]) {
            actions.push(Action::Run(e));
        }
        if actions.len() != 1 {
            return Err(format!("{name}: command {cname}: give one of column, select, open, run"));
        }
        let key = text(&c["key"]).filter(|k| !k.is_empty());
        p.commands.push(Cmd { name: cname, key, help: s(&c, "help"), ask: list(&c["ask"]), action: actions.remove(0) });
    }
    for f in items("formats")? {
        let (fname, macro_name) = (s(&f, "name"), s(&f, "macro"));
        if fname.is_empty() || !ident(&macro_name) {
            return Err(format!("{name}: a format needs a name and a macro"));
        }
        let detect = text(&f["detect"]).map(|r| regex::Regex::new(&r)).transpose().map_err(|e| format!("{name}: format {fname}: detect: {e}"))?;
        p.formats.push(Format { name: fname, macro_name, files: list(&f["files"]), detect, generic: f["generic"].as_bool().unwrap_or(false) });
    }
    for t in items("tests")? {
        let test = Test { name: s(&t, "name"), file: text(&t["file"]), file_name: text(&t["file_name"]), sql: text(&t["sql"]), expect: expected(&t["expect"]), format: text(&t["format"]) };
        if test.sql.is_none() && test.format.is_none() {
            return Err(format!("{name}: test {:?}: give sql (and expect) or format", test.name));
        }
        p.tests.push(test);
    }
    Ok(p)
}

/// A repository's `index.yaml`: `plugins:`, each with a name, a file and a description.
pub fn parse_index(src: &str) -> Result<Vec<Entry>, String> {
    let docs = YamlLoader::load_from_str(src).map_err(|e| format!("index.yaml: {e}"))?;
    let doc = docs.into_iter().next().ok_or("index.yaml is empty")?;
    let Yaml::Array(items) = &doc["plugins"] else { return Err("index.yaml: a list `plugins:` is expected".into()) };
    items
        .iter()
        .map(|e| {
            let (name, file) = (text(&e["name"]).unwrap_or_default(), text(&e["file"]).unwrap_or_default());
            if name.is_empty() || file.is_empty() {
                return Err(format!("index.yaml: {e:?}: each plugin needs a name and a file"));
            }
            Ok(Entry { name, file, description: text(&e["description"]).unwrap_or_default() })
        })
        .collect()
}

/// A row of a test: its values as text, None for NULL.
pub type Row = Vec<Option<String>>;

/// `expect:` of a test: each row a list of values (null: NULL), or a value alone (one column).
fn expected(v: &Yaml) -> Vec<Row> {
    let cell = |x: &Yaml| if matches!(x, Yaml::Null) { None } else { text(x) };
    match v {
        Yaml::Array(rows) => rows.iter().map(|r| if let Yaml::Array(vals) = r { vals.iter().map(cell).collect() } else { vec![cell(r)] }).collect(),
        _ => vec![],
    }
}

/// Rows as YAML flow lists, the way tests write them.
fn show(rows: &[Row]) -> String {
    let val = |v: &Option<String>| match v {
        None => "null".to_string(),
        Some(s) if s.is_empty() || s.contains([',', '[', ']', '{', '}', '#', '"', '\'', ':', '|']) || s.trim() != s || s == "null" => format!("{s:?}"),
        Some(s) => s.clone(),
    };
    let rows: Vec<String> = rows.iter().map(|r| format!("[{}]", r.iter().map(val).collect::<Vec<_>>().join(", "))).collect();
    format!("[{}]", rows.join(", "))
}

/// The values of each row of `sql`, as text.
fn rows(conn: &duckdb::Connection, sql: &str) -> Result<Vec<Row>, String> {
    let q = format!("SELECT COLUMNS(*)::VARCHAR FROM ({sql})");
    let mut st = conn.prepare(&q).map_err(|e| e.to_string())?;
    let n = st.column_count();
    let rows = st.query_map([], |r| (0..n).map(|i| r.get::<_, Option<String>>(i)).collect::<Result<Row, _>>());
    rows.map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// Creates a plugin's extensions and macros on `conn`, those of the plugins it requires first
/// (found by `find`).
pub fn install(conn: &duckdb::Connection, p: &Plugin, find: &dyn Fn(&str) -> Option<Plugin>) -> Result<(), String> {
    for r in &p.requires {
        let dep = find(r).ok_or_else(|| format!("{}: requires {r}, not found", p.name))?;
        install(conn, &dep, find)?;
    }
    for x in &p.extensions {
        conn.execute_batch(&format!("INSTALL {x}; LOAD {x};"))
            .or_else(|_| conn.execute_batch(&format!("INSTALL {x} FROM community; LOAD {x};")))
            .map_err(|e| format!("{}: extension {x}: {e}", p.name))?;
    }
    for m in &p.macros {
        conn.execute_batch(&m.sql()).map_err(|e| format!("{}: macro {}: {e}", p.name, m.name))?;
    }
    Ok(())
}

/// Runs a plugin's tests (`rustydata --check-plugin`): the number run, or what failed. Test files
/// are written in `dir`.
pub fn check(p: &Plugin, dir: &std::path::Path, find: &dyn Fn(&str) -> Option<Plugin>) -> Result<usize, Vec<String>> {
    let conn = duckdb::Connection::open_in_memory().map_err(|e| vec![e.to_string()])?;
    install(&conn, p, find).map_err(|e| vec![e])?;
    let mut failed = vec![];
    for (i, t) in p.tests.iter().enumerate() {
        let what = if t.name.is_empty() { format!("{} test {}", p.name, i + 1) } else { format!("{}: {}", p.name, t.name) };
        let path = dir.join(t.file_name.clone().unwrap_or_else(|| format!("{}-{}.txt", p.name, i + 1)));
        if let Err(e) = std::fs::write(&path, t.file.as_deref().unwrap_or("")) {
            failed.push(format!("{what}: {e}"));
            continue;
        }
        let path_s = path.to_string_lossy().into_owned();
        if let Some(want) = &t.format {
            // the rules of opening a file: its name, else its first lines
            let lines: Vec<String> = t.file.as_deref().unwrap_or("").lines().filter(|l| !l.trim().is_empty()).take(20).map(str::to_string).collect();
            let got = choose(&p.formats, |f| f, &path_s, || lines).map(|f| f.name.as_str());
            // `none`: no format of this plugin takes it
            if got != Some(want.as_str()).filter(|w| *w != "none") {
                failed.push(format!("{what}: opens as {}, not {want}", got.unwrap_or("none")));
            }
        }
        if let Some(sql) = &t.sql {
            match rows(&conn, &sql.replace("{file}", &lit(&path_s))) {
                Ok(got) if got == t.expect => {}
                Ok(got) => failed.push(format!("{what}:\n  expected {}\n  got      {}", show(&t.expect), show(&got))),
                Err(e) => failed.push(format!("{what}: {e}")),
            }
        }
    }
    if failed.is_empty() { Ok(p.tests.len()) } else { Err(failed) }
}

/// The official plugin repository, searched when config.yaml gives no `plugin_repos`.
pub const DEFAULT_REPO: &str = "https://raw.githubusercontent.com/0xtter/rustydata_plugins/main";

/// `rustydata --check-plugin PATH...`: each plugin file, or each plugin of a repository folder
/// (its index.yaml), parsed and its tests run; a plugin they require is found among them or the
/// bundled ones. Prints what failed; false if anything did.
pub fn check_paths(paths: &[String]) -> bool {
    let mut files: Vec<std::path::PathBuf> = vec![];
    let mut ok = true;
    for p in paths {
        let path = std::path::Path::new(p);
        if !path.is_dir() {
            files.push(path.to_path_buf());
            continue;
        }
        match std::fs::read_to_string(path.join("index.yaml")).map_err(|e| format!("{p}/index.yaml: {e}")).and_then(|t| parse_index(&t)) {
            Ok(index) => {
                for e in index {
                    // the index says what the file holds
                    match std::fs::read_to_string(path.join(&e.file)).map_err(|x| x.to_string()).and_then(|t| parse(&t)) {
                        Ok(pl) if pl.name != e.name => {
                            println!("FAIL {}: index.yaml names it {}, the file {}", e.file, e.name, pl.name);
                            ok = false;
                        }
                        Ok(_) => files.push(path.join(&e.file)),
                        Err(x) => {
                            println!("FAIL {}: {x}", e.file);
                            ok = false;
                        }
                    }
                }
            }
            Err(e) => {
                println!("FAIL {e}");
                ok = false;
            }
        }
    }
    let plugins: Vec<(String, Result<Plugin, String>)> = files.iter().map(|f| (f.display().to_string(), std::fs::read_to_string(f).map_err(|e| e.to_string()).and_then(|t| parse(&t)))).collect();
    let find = |n: &str| -> Option<Plugin> {
        let here = plugins.iter().find(|(_, p)| p.as_ref().is_ok_and(|p| p.name == n)).map(|(f, _)| f.clone());
        let text = match here {
            Some(f) => std::fs::read_to_string(f).ok()?,
            None => BUNDLED.iter().find(|b| b.0 == n)?.1.to_string(),
        };
        parse(&text).ok()
    };
    let dir = std::env::temp_dir().join(format!("rustydata-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    for (f, p) in &plugins {
        match p {
            Err(e) => {
                println!("FAIL {f}: {e}");
                ok = false;
            }
            Ok(p) => match check(p, &dir, &find) {
                Ok(n) => println!("ok   {} ({f}): {n} tests", p.name),
                Err(failed) => {
                    ok = false;
                    for x in failed {
                        println!("FAIL {x}");
                    }
                }
            },
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("auth.log*", "auth.log.1") && glob("*.evtx.json", "security.evtx.json") && glob("?yslog", "syslog"));
        assert!(!glob("syslog*", "mysyslog") && !glob("*.csv", "a.csv.gz") && glob("*", ""));
    }

    #[test]
    fn parses_plugins_and_reports_mistakes() {
        let p = parse("name: t\nmacros:\n  - name: twice\n    args: [x]\n    sql: x * 2\ncommands:\n  - name: dbl\n    key: zD\n    column: twice({col})\n    title: \"{colname}_x2\"\nformats:\n  - name: f\n    macro: twice\n    files: [\"*.f\"]\n").unwrap();
        assert_eq!(p.macros[0].sql(), "CREATE OR REPLACE MACRO twice(x) AS x * 2");
        assert_eq!(p.commands[0].action, Action::Column { expr: "twice({col})".into(), title: Some("{colname}_x2".into()) });
        assert!(p.formats[0].matches("/tmp/A.F", |_| false));
        let logs = parse("name: l\nformats:\n  - name: auth\n    macro: m\n    files: [\"auth.log*\"]\n  - name: ev\n    macro: m\n    files: [\"*.evtx.json*\", \"messages.*\"]\n").unwrap();
        let by = |f: &str| logs.formats.iter().find(|x| x.matches(f, |e| ["csv", "json"].contains(&e))).map(|x| x.name.as_str());
        assert_eq!((by("auth.log.2.gz"), by("messages.csv"), by("sec.evtx.json"), by("messages.1")), (Some("auth"), None, Some("ev"), Some("ev")));
        assert_eq!(fill("{col} = {1}", &vars("\"a\"", "a", "t", None, &["it's".into()])), "\"a\" = 'it''s'");
        assert!(parse("macros: []").is_err());
        assert!(parse("name: t\ncommands:\n  - name: c\n    select: x\n    open: y\n").unwrap_err().contains("one of"));
        assert!(parse("name: t\nmacros:\n  - name: bad-name\n    sql: 1\n").is_err());
        // the bundled ones parse and pass their tests
        let dir = std::env::temp_dir().join(format!("rustydata-bundled-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, src) in BUNDLED {
            let p = parse(src).unwrap_or_else(|e| panic!("{n}: {e}"));
            assert_eq!(&p.name, n);
            assert!(check(&p, &dir, &|_| None).is_ok_and(|k| k > 0), "{:?}", check(&p, &dir, &|_| None));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tests_and_index() {
        let p = parse("name: t\nrequires: [base]\nformats:\n  - name: f\n    macro: twice\n    detect: '^x='\ntests:\n  - name: ok\n    sql: SELECT twice(2), NULL\n    expect: [[4, null]]\n  - name: wrong\n    sql: SELECT twice(1)\n    expect: [\"3\"]\n  - name: detected\n    file: \"x=1\\nx=2\\n\"\n    format: f\n").unwrap();
        let base = |n: &str| (n == "base").then(|| parse("name: base\nmacros:\n  - name: twice\n    args: [v]\n    sql: v * 2\n").unwrap());
        let dir = std::env::temp_dir().join(format!("rustydata-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let failed = check(&p, &dir, &base).unwrap_err();
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(failed[0].starts_with("t: wrong") && failed[0].contains("[[2]]"), "{failed:?}");
        assert!(check(&p, &dir, &|_| None).unwrap_err()[0].contains("requires base"));
        let _ = std::fs::remove_dir_all(&dir);
        // a generic format (listed first) comes after the specific ones, for names and contents
        let g = parse("name: g\nformats:\n  - name: syslog\n    macro: m\n    generic: true\n    files: [\"*.log\"]\n    detect: '^\\w'\n  - name: ufw\n    macro: m\n    files: [\"ufw.log\"]\n    detect: 'SRC='\n").unwrap();
        let pick = |path: &str, l: &str| choose(&g.formats, |f| f, path, || vec![l.to_string()]).map(|f| f.name.clone());
        assert_eq!((pick("ufw.log", ""), pick("a.log", ""), pick("x.out", "k SRC=1"), pick("x.out", "k")), (Some("ufw".into()), Some("syslog".into()), Some("ufw".into()), Some("syslog".into())));
        let idx = parse_index("plugins:\n  - name: logs\n    file: plugins/logs.yaml\n    description: log parsers\n").unwrap();
        assert_eq!((idx[0].name.as_str(), idx[0].file.as_str()), ("logs", "plugins/logs.yaml"));
        assert!(parse_index("plugins: x").is_err() && parse_index("plugins:\n  - name: a\n").is_err());
    }
}
