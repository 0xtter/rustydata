//! Opening files through the loaders, and saving sheets.

use super::*;

/// The statement saving `select` to `path`, by extension.
/// `opts`: COPY options to use instead of the ones the extension gives.
pub fn export_sql(path: &str, select: &str, table: &str, opts: Option<&str>) -> Res<String> {
    let Some(default) = copy_opts(path)? else {
        return Ok(format!(
            "ATTACH {} AS __rd_out; CREATE OR REPLACE TABLE __rd_out.{} AS {select}; DETACH __rd_out;",
            lit(path),
            q(table)
        ));
    };
    Ok(format!("COPY ({select}) TO {} ({})", lit(path), opts.unwrap_or(default)))
}

/// The COPY options for a file, by its extension; None for a DuckDB database (not a COPY).
fn copy_opts(path: &str) -> Res<Option<&'static str>> {
    Ok(Some(match loader::extension(path).as_str() {
        "csv" | "txt" => "FORMAT csv, HEADER true",
        "tsv" | "tab" => "FORMAT csv, HEADER true, DELIMITER '\t'",
        "json" => "FORMAT json, ARRAY true",
        "jsonl" | "ndjson" => "FORMAT json",
        "parquet" | "pq" => "FORMAT parquet",
        "xlsx" => "FORMAT xlsx, HEADER true",
        "duckdb" | "ddb" | "db" => return Ok(None),
        e => return Err(format!("cannot save .{e} files (csv tsv json jsonl parquet xlsx duckdb)")),
    }))
}

/// Settings of a text (CSV) output, as shown in the options list: (name, value).
pub(super) fn csv_fields(tab: bool) -> Vec<(String, String)> {
    let f = |n: &str, v: &str| (n.to_string(), v.to_string());
    vec![f("delimiter", if tab { "\\t" } else { "," }), f("header", "true"), f("quote", "\""), f("null as", ""), f("other COPY options", "")]
}

/// The save settings that fit the path (`fields[0]`): CSV ones for csv/tsv, other COPY options
/// for the other COPY formats, none for a database or a script. Values already set are kept.
fn save_fields(fields: &mut Vec<(String, String)>) {
    let ext = loader::extension(&fields[0].1);
    refit(&ext, fields);
}

/// The clipboard settings that fit the format (`fields[0]`: tsv, csv, json or md).
pub(super) fn clip_fields(fields: &mut Vec<(String, String)>) {
    let f = fields[0].1.clone();
    refit(&f, fields);
}

/// Values offered for a setting (picked in a list instead of typed); empty: typed.
pub(super) fn choices(name: &str) -> &'static [&'static str] {
    match name {
        "format" => &["tsv", "csv", "json", "md"],
        "header" | "all as text" => &["true", "false"],
        "header row" => &["auto", "true", "false"],
        "join type" => &["inner", "outer", "full", "append"],
        _ => &[],
    }
}

/// Reader settings for a file of extension `ext` (empty value: DuckDB detects it), keeping the
/// values set in `old`: (name shown, value).
pub(super) fn reader_fields(ext: &str, old: &[(String, String)]) -> Vec<(String, String)> {
    let f = |n: &str, v: &str| (n.to_string(), v.to_string());
    let mut want = match ext {
        "csv" | "tsv" | "tab" | "txt" => {
            vec![f("delimiter", ""), f("header row", "auto"), f("quote", ""), f("skip rows", ""), f("sample size", ""), f("all as text", "false"), f("other reader options", "")]
        }
        _ => vec![f("other reader options", "")],
    };
    for w in &mut want {
        if let Some(o) = old.iter().find(|o| o.0 == w.0) {
            w.1 = o.1.clone();
        }
    }
    want
}

/// The open settings that fit the path (`fields[0]`).
fn open_fields(fields: &mut Vec<(String, String)>) {
    let rest = reader_fields(&loader::extension(&fields[0].1), &fields[1..]);
    fields.truncate(1);
    fields.extend(rest);
}

/// DuckDB reader arguments (`delim = ';', header = true`) from the reader settings.
pub(super) fn reader_args(fields: &[(String, String)]) -> String {
    let mut args = vec![];
    for (n, v) in fields {
        let v = v.trim();
        let arg = match n.as_str() {
            "delimiter" if !v.is_empty() => format!("delim = {}", lit(&v.replace("\\t", "\t"))),
            "quote" if !v.is_empty() => format!("quote = {}", lit(v)),
            "header row" if v != "auto" => format!("header = {v}"),
            "skip rows" if !v.is_empty() => format!("skip = {v}"),
            "sample size" if !v.is_empty() => format!("sample_size = {v}"),
            "all as text" if v == "true" => "all_varchar = true".into(),
            "other reader options" if !v.is_empty() => v.to_string(),
            _ => continue,
        };
        args.push(arg);
    }
    args.join(", ")
}

/// Keeps `fields[0]` and puts after it the settings of format `ext`.
fn refit(ext: &str, fields: &mut Vec<(String, String)>) {
    let tab = matches!(ext, "tsv" | "tab");
    let mut want: Vec<(String, String)> = match ext {
        "csv" | "txt" | "tsv" | "tab" => csv_fields(tab),
        "duckdb" | "ddb" | "db" | "sql" | "md" => vec![],
        _ => vec![("other COPY options".into(), String::new())],
    };
    for w in &mut want {
        if let Some(old) = fields.iter().find(|f| f.0 == w.0) {
            // the default delimiter follows the extension (.csv ↔ .tsv)
            if !(w.0 == "delimiter" && (old.1 == "," || old.1 == "\\t")) {
                w.1 = old.1.clone();
            }
        }
    }
    fields.truncate(1);
    fields.extend(want);
}

/// COPY options from the options list: the CSV settings when there are, then the other options.
pub(super) fn opts_of(base: Option<&str>, fields: &[(String, String)]) -> String {
    let get = |n: &str| fields.iter().find(|f| f.0 == n).map(|f| f.1.as_str());
    let mut o: Vec<String> = match get("delimiter") {
        Some(d) => vec![
            "FORMAT csv".into(),
            format!("DELIMITER {}", lit(&d.replace("\\t", "\t"))),
            format!("HEADER {}", get("header").unwrap_or("true")),
            format!("QUOTE {}", lit(get("quote").unwrap_or("\""))),
            format!("NULLSTR {}", lit(get("null as").unwrap_or(""))),
        ],
        None => base.into_iter().map(String::from).collect(),
    };
    o.extend(get("other COPY options").map(str::trim).filter(|x| !x.is_empty()).map(String::from));
    o.join(", ")
}

impl<B: Backend> App<B> {
    /// `with_opts`: the settings (path, delimiter, header...) in a list to change before saving.
    pub(super) fn save(&mut self, with_opts: bool) -> Res<()> {
        let s = self.sh();
        let default = format!("{}.csv", s.name);
        let cols: Vec<String> = s.vis().iter().map(|&i| s.cols[i].aliased()).collect();
        if cols.is_empty() {
            return Err("no visible column".into());
        }
        let select = format!("SELECT {} FROM {}{}", cols.join(", "), s.table.q(), s.table.order());
        let tname = s.name.clone();
        let script = self.setup.iter().cloned().chain(s.sql_lines()).collect::<Vec<_>>().join("\n") + "\n";
        let (path, opts) = if with_opts {
            let mut fields = vec![("path".to_string(), default)];
            save_fields(&mut fields);
            self.options_form("save options: ", "save", &mut fields, save_fields, "(none)")?;
            let path = fields[0].1.clone();
            let opts = copy_opts(&path).ok().flatten().map(|base| opts_of(Some(base), &fields[1..]));
            (path, opts)
        } else {
            (self.ask("save to: ", &default)?, None)
        };
        let sql = if loader::extension(&path) == "sql" { None } else { Some(export_sql(&path, &select, &tname, opts.as_deref())?) };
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

    /// zo: the path and the reader settings (delimiter, header...) in a list, then opens.
    pub(super) fn open_form(&mut self) -> Res<()> {
        let mut fields = vec![("path".to_string(), String::new())];
        open_fields(&mut fields);
        self.options_form("open options: ", "open", &mut fields, open_fields, "(auto)")?;
        if fields[0].1.trim().is_empty() {
            return Err("no path given".into());
        }
        self.open_with(&fields[0].1, Some(reader_args(&fields[1..])))
    }

    pub fn open(&mut self, path: &str) -> Res<()> {
        self.open_with(path, None)
    }

    /// Opens a file (or a directory, as a list of its files). `reader_opts`: extra DuckDB reader
    /// arguments for this file only, after the --reader-opts ones (e.g. `sample_size=-1`).
    pub fn open_with(&mut self, path: &str, reader_opts: Option<String>) -> Res<()> {
        if path != "-" && std::path::Path::new(path).is_dir() {
            return self.open_dir(path);
        }
        if loader::extension(path) == "sql" {
            return self.open_script(path);
        }
        let mut opts = self.opts.clone();
        if let Some(o) = reader_opts.map(|o| o.trim().to_string()).filter(|o| !o.is_empty()) {
            opts.reader_opts = Some(match &opts.reader_opts {
                Some(global) => format!("{global}, {o}"),
                None => o,
            });
        }
        let rels = loader::open(&self.db.conn, path, &opts)?;
        for r in rels {
            self.open_rel(r.title, r.sql, r.kind, r.setup.clone(), r.lazy)?;
        }
        Ok(())
    }

    /// `lazy`: a view over the relation instead of a copy (for tables of attached databases).
    pub(super) fn open_rel(&mut self, title: String, sql: String, kind: RelKind, setup: Vec<String>, lazy: bool) -> Res<()> {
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
}

impl<B: Backend> App<B> {
    /// A directory as a sheet: `..`, then folders, then files, with
    /// their size and modification time (UTC). Enter opens the entry under the cursor.
    pub fn open_dir(&mut self, path: &str) -> Res<()> {
        let dir = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
        let mut entries: Vec<(String, &str, Option<u64>, Option<i64>)> = std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .map(|e| {
                let md = e.metadata().ok();
                let is_dir = e.path().is_dir();
                let micros = md
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_micros() as i64);
                let name = e.file_name().to_string_lossy().into_owned();
                if is_dir {
                    (format!("{name}/"), "dir", None, micros)
                } else {
                    (name, "file", md.map(|m| m.len()), micros)
                }
            })
            .collect();
        entries.sort_by_key(|e| (e.1 != "dir", e.0.to_lowercase()));
        if dir.parent().is_some() {
            entries.insert(0, ("../".into(), "dir", None, None));
        }
        let sel = q(SEL);
        let select = if entries.is_empty() {
            format!("SELECT NULL::VARCHAR AS name, NULL::VARCHAR AS type, NULL::BIGINT AS size, NULL::TIMESTAMP AS modified, false AS {sel} WHERE false")
        } else {
            let rows: Vec<String> = entries
                .iter()
                .map(|(n, t, size, m)| {
                    let size = size.map_or("NULL".into(), |s| s.to_string());
                    let m = m.map_or("NULL".into(), |m| format!("make_timestamp({m})"));
                    format!("({}, {}, CAST({size} AS BIGINT), CAST({m} AS TIMESTAMP))", lit(n), lit(t))
                })
                .collect();
            format!("SELECT *, false AS {sel} FROM (VALUES {}) v(name, type, size, modified)", rows.join(", "))
        };
        let name = dir.display().to_string();
        self.push_new("listing", name, select, SheetKind::Directory { path: dir }, &[], vec![])?;
        let s = self.shm();
        s.cols[0].key = true;
        Ok(())
    }

    /// Enter on a directory sheet: a folder opens as another directory sheet, a file with its
    /// loader. `with_options` asks for extra reader options first (zEnter).
    pub(super) fn dive_dir(&mut self, dir: &std::path::Path, selected: bool, with_options: bool) -> Res<()> {
        let s = self.sh();
        let which = self.rows_cond(selected);
        let sql = format!("SELECT name FROM {} WHERE {which} ORDER BY rowid", s.table.q());
        let names: Vec<String> = {
            let mut st = self.db.conn.prepare(&sql).map_err(err)?;
            st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
        };
        if names.is_empty() {
            return Err("no entry selected".into());
        }
        // the settings of the first file (several files of one kind: the same settings)
        let opts = if with_options {
            let mut fields = reader_fields(&loader::extension(&names[0]), &[]);
            self.options_form("reader options: ", "open", &mut fields, |_| {}, "(auto)")?;
            Some(reader_args(&fields))
        } else {
            None
        };
        for n in names {
            let target = if n == "../" { dir.parent().unwrap_or(dir).to_path_buf() } else { dir.join(n.trim_end_matches('/')) };
            self.open_with(&target.to_string_lossy(), opts.clone())?;
        }
        Ok(())
    }
}

impl<B: Backend> App<B> {
    /// A `.sql` script, as ^S saves a sheet (or any script ending with a query): its statements
    /// run in a scratch in-memory database, so its table names cannot meet the session's, and the
    /// result of the last one (the sheet as it was shown) opens as a sheet.
    pub fn open_script(&mut self, path: &str) -> Res<()> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let mut stmts = split_sql(&text);
        let last = stmts.pop().ok_or("the script is empty")?;
        if !is_query(&last) {
            return Err("the script must end with a query: its result opens as a sheet".into());
        }
        let home: String = self.db.conn.query_row("SELECT current_database()", [], |r| r.get(0)).map_err(err)?;
        // a table name the script does not use, so that the sheet's SQL history replays
        let mut name = self.db.fresh_name();
        while text.contains(&q(&name)) {
            name = self.db.fresh_name();
        }
        let scratch = format!("__rd_script_{name}");
        let create = format!("CREATE TABLE {}.main.{} AS SELECT *, false AS {} FROM ({last})", q(&home), q(&name), q(SEL));
        let (n, statements) = (name.clone(), stmts.clone());
        let nt = self.bg("running the script", move |c| {
            c.execute_batch(&format!("ATTACH ':memory:' AS {s}; USE {s};", s = q(&scratch)))?;
            let run = statements.iter().try_for_each(|s| c.execute_batch(s)).and_then(|()| c.execute_batch(&create));
            // back to the working database whatever happened, the scratch one goes away
            c.execute_batch(&format!("USE {}; DETACH {};", q(&home), q(&scratch)))?;
            run?;
            let schema = schema(c, &n)?;
            let nrows = c.query_row(&format!("SELECT count(*) FROM {}", q(&n)), [], |r| r.get::<_, i64>(0))? as u64;
            Ok(NewTable { schema, nrows })
        })?;
        let title = std::path::Path::new(path).file_stem().map_or("script".into(), |s| s.to_string_lossy().into_owned());
        // the history replays the script, then makes this sheet's table of its result
        let history: Vec<String> = stmts.iter().map(|s| format!("{s};")).collect();
        let made_by = create_sql(&name, &format!("SELECT *, false AS {} FROM ({last})", q(SEL)));
        let made = (self.db.adopt(name), nt, made_by);
        self.push_made(made, title, SheetKind::Data { source: None }, &[], history)
    }
}
