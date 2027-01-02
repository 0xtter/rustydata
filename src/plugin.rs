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
//! ```
//!
//! In commands: `{col}` is the cursor column's SQL expression, `{colname}` its name, `{table}` the
//! sheet's table, `{value}` the cursor cell as a SQL string, `{1}`... the answers.

use crate::engine::lit;
use yaml_rust2::{Yaml, YamlLoader};

/// Plugins that come with rustydata, loaded only when asked for (by name).
pub const BUNDLED: &[(&str, &str)] = &[
    ("decode", include_str!("../plugins/decode.yaml")),
    ("ioc", include_str!("../plugins/ioc.yaml")),
    ("logs", include_str!("../plugins/logs.yaml")),
];

#[derive(Debug, Default)]
pub struct Plugin {
    pub name: String,
    pub description: String,
    /// DuckDB extensions installed and loaded before the macros (core ones, else community).
    pub extensions: Vec<String>,
    pub macros: Vec<Macro>,
    pub commands: Vec<Cmd>,
    pub formats: Vec<Format>,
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
    let mut p = Plugin { name: name.clone(), description: s(&doc, "description"), extensions: list(&doc["extensions"]), ..Default::default() };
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
        p.formats.push(Format { name: fname, macro_name, files: list(&f["files"]), detect });
    }
    Ok(p)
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
        let logs = parse(BUNDLED[2].1).unwrap();
        let by = |f: &str| logs.formats.iter().find(|x| x.matches(f, |e| ["csv", "json"].contains(&e))).map(|x| x.name.as_str());
        assert_eq!((by("auth.log.2.gz"), by("messages.csv"), by("sec.evtx.json"), by("access.log")), (Some("authlog"), None, Some("evtx-json"), Some("access-log")));
        assert_eq!(fill("{col} = {1}", &vars("\"a\"", "a", "t", None, &["it's".into()])), "\"a\" = 'it''s'");
        assert!(parse("macros: []").is_err());
        assert!(parse("name: t\ncommands:\n  - name: c\n    select: x\n    open: y\n").unwrap_err().contains("one of"));
        assert!(parse("name: t\nmacros:\n  - name: bad-name\n    sql: 1\n").is_err());
        // the bundled ones parse
        for (n, src) in BUNDLED {
            assert_eq!(&parse(src).unwrap_or_else(|e| panic!("{n}: {e}")).name, n);
        }
    }
}
