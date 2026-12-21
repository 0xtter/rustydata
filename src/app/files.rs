//! Opening files through the loaders, and saving sheets.

use super::*;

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

impl<B: Backend> App<B> {
    pub(super) fn save(&mut self) -> Res<()> {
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
        let opts = if with_options { Some(self.ask("reader options (e.g. sample_size=-1, all_varchar=true): ", "")?) } else { None };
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
        let first = last.split_whitespace().next().unwrap_or("").to_lowercase();
        if !["select", "from", "with", "values", "table", "pivot", "unpivot", "summarize", "describe", "show"].contains(&first.as_str()) {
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
