//! Opening files through the loaders, and saving sheets.

use super::*;
use super::options::{open_fields, reader_args, reader_fields, save_fields};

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
            let opts = copy_opts(&path).ok().flatten().map(|base| super::options::copy_opts_of(Some(base), &fields[1..]));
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
        // a local file by its full path: saved and backed up sessions replay from any folder
        let full;
        let path = match std::path::absolute(path) {
            Ok(p) if !path.contains("://") && path != "-" && p.is_file() => {
                full = p.to_string_lossy().into_owned();
                full.as_str()
            }
            _ => path,
        };
        // a plugin format: by -f, else by the file's name, else by its first lines
        if path != "-" && let Some((rel, format, plugin)) = self.plugin_format(path, self.opts.filetype.clone().as_deref())? {
            self.open_rel(loader::title_of(path), rel, RelKind::Data, vec![], false)?;
            self.msg(format!("read as {format} (plugin {plugin}; O opens it another way)"));
            return Ok(());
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

/// Sessions kept in the backup folder; older ones are deleted.
const SESSIONS_KEPT: usize = 30;

/// `secs` after 1970 as `YYYY-MM-DD_HH-MM-SS` (UTC): sessions sort by their names.
fn utc_stamp(secs: u64) -> String {
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    // days to a civil date (proleptic Gregorian)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}_{:02}-{:02}-{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// A session folder's time: 2027-01-02 10:20:30.
fn when(session: &str) -> String {
    format!("{} {}", &session[..10], session[11..19].replace('-', ":"))
}

impl<B: Backend> App<B> {
    /// The data sheets as `.sql` scripts, bottom of the stack first: (file name, script).
    fn session_scripts(&self) -> Vec<(String, String)> {
        self.sheets
            .iter()
            .filter(|s| matches!(s.kind, SheetKind::Data { .. } | SheetKind::Freq { .. }))
            .enumerate()
            .map(|(i, s)| {
                let name: String = s.name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
                let script = self.setup.iter().cloned().chain(s.sql_lines()).collect::<Vec<_>>().join("\n") + "\n";
                (format!("{:02}-{name}.sql", i + 1), script)
            })
            .collect()
    }

    /// After every command: the sheets of the session as scripts in its folder, when they changed,
    /// so that a quit by mistake or a crash loses nothing (zR, --restore).
    pub(super) fn backup(&mut self) {
        let Some(dir) = self.backup_dir.clone() else { return };
        let scripts = self.session_scripts();
        let all: String = scripts.iter().map(|s| format!("{}\n{}", s.0, s.1)).collect();
        if scripts.is_empty() || self.session.as_ref().is_some_and(|s| s.1 == all) {
            return;
        }
        let first = self.session.is_none();
        let name = match &self.session {
            Some((n, _)) => n.clone(),
            None => {
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let base = format!("{}_{}", utc_stamp(secs), std::process::id());
                // two sessions in one process and second (tests)
                let mut name = base.clone();
                for n in 2.. {
                    if !dir.join(&name).exists() {
                        break;
                    }
                    name = format!("{base}_{n}");
                }
                name
            }
        };
        let folder = dir.join(&name);
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&folder)?;
            for e in std::fs::read_dir(&folder)?.flatten() {
                if e.path().extension().is_some_and(|x| x == "sql") {
                    std::fs::remove_file(e.path())?;
                }
            }
            scripts.iter().try_for_each(|(f, s)| std::fs::write(folder.join(f), s))
        };
        // a backup that fails must not stop the work: it is tried again after the next command
        if write().is_ok() {
            self.session = Some((name, all));
        }
        if first {
            let mut old = self.sessions();
            for s in old.split_off(SESSIONS_KEPT.min(old.len())) {
                let _ = std::fs::remove_dir_all(dir.join(s));
            }
        }
    }

    /// The kept sessions, newest first (folders named by `backup`).
    fn sessions(&self) -> Vec<String> {
        let Some(dir) = &self.backup_dir else { return vec![] };
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            // ours only: 2027-01-02_10-20-30_1234
            .filter(|n| n.len() > 20 && n.as_bytes()[4] == b'-' && n.as_bytes()[10] == b'_' && n.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_'))
            .collect();
        names.sort_by(|a, b| b.cmp(a));
        names
    }

    /// zR: an earlier session (newest first) opened again, its sheets in their order. `latest`:
    /// the last one, without asking (--restore).
    pub fn restore_session(&mut self, latest: bool) -> Res<()> {
        let dir = self.backup_dir.clone().ok_or("no folder for sessions")?;
        let current = self.session.as_ref().map(|s| s.0.clone());
        let names: Vec<String> = self.sessions().into_iter().filter(|n| Some(n) != current.as_ref()).collect();
        let files = |n: &str| -> Vec<std::path::PathBuf> {
            let mut f: Vec<_> = std::fs::read_dir(dir.join(n)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "sql")).collect();
            f.sort();
            f
        };
        let sheet_name = |p: &std::path::Path| p.file_stem().map_or(String::new(), |s| s.to_string_lossy().split_once('-').map_or(s.to_string_lossy().to_string(), |x| x.1.to_string()));
        let pick = if latest {
            0
        } else {
            let items: Vec<String> = names
                .iter()
                .map(|n| {
                    let sheets: Vec<String> = files(n).iter().map(|p| sheet_name(p)).collect();
                    format!("{} UTC  {}", when(n), sheets.join(", "))
                })
                .collect();
            self.pick("reopen session: ", &items).ok_or(CANCELLED)?
        };
        let name = names.get(pick).ok_or("no earlier session kept")?;
        let mut opened = 0;
        let mut failed = vec![];
        for f in files(name) {
            match self.open_script(&f.to_string_lossy()) {
                Ok(()) => {
                    self.shm().name = sheet_name(&f);
                    opened += 1;
                }
                Err(e) => failed.push(format!("{}: {e}", sheet_name(&f))),
            }
        }
        if failed.is_empty() {
            self.msg(format!("reopened {opened} sheets of the session of {} UTC", when(name)));
            Ok(())
        } else {
            Err(format!("reopened {opened} sheets; {}", failed.join("; ")))
        }
    }
}

#[cfg(test)]
#[test]
fn utc_stamps() {
    assert_eq!(utc_stamp(0), "1970-01-01_00-00-00");
    assert_eq!(utc_stamp(1709287200), "2024-03-01_10-00-00");
    assert_eq!(utc_stamp(951782400 + 86399), "2000-02-29_23-59-59");
    assert_eq!(when("2027-01-02_10-20-30_99"), "2027-01-02 10:20:30");
}
