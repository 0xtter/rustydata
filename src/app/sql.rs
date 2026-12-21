//! The X command (any SQL), init.sql, and DuckDB extensions.

use super::*;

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

impl<B: Backend> App<B> {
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
            // Every sheet can be queried by its name, with its columns as shown (renamed, typed,
            // computed, hidden ones too): SELECT ... FROM people. Temporary views on the
            // connection the query runs on.
            let views: Vec<String> = self.sheets.iter().filter_map(sheet_view_sql).collect();
            let made = self.bg("preparing", move |c| Ok(views.into_iter().filter(|v| c.execute_batch(v).is_ok()).collect::<Vec<_>>()))?;
            history.extend(made);
            // A query over a sheet's table (SELECT * FROM t3...) already has the selection column:
            // reset it rather than add a second one.
            let has_sel = self
                .db
                .conn
                .prepare(&format!("SELECT column_name FROM (DESCRIBE {sql})"))
                .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>())
                .is_ok_and(|cols| cols.iter().any(|c| c == SEL));
            let select = if has_sel {
                format!("SELECT * REPLACE (false AS {s}) FROM ({sql})", s = q(SEL))
            } else {
                format!("SELECT *, false AS {} FROM ({sql})", q(SEL))
            };
            let res = self.push_new("querying", "query".into(), select, SheetKind::Data { source: None }, &[], history);
            // The views only serve this query: drop them so they never hide a table later.
            let drops: Vec<String> = self.sheets.iter().filter(|s| sheet_view_sql(s).is_some()).map(|s| format!("DROP VIEW IF EXISTS temp.{};", q(&s.name))).collect();
            let _ = self.bg("cleaning up", move |c| {
                drops.iter().for_each(|d| drop(c.execute_batch(d)));
                Ok(())
            });
            res
        } else {
            self.run_statement(&sql)?;
            self.msg("done");
            Ok(())
        }
    }

    /// Runs one non-query statement, kept for .sql scripts. Session settings (SET, RESET, USE)
    /// belong to a connection, so they go to both the screen and the worker connections;
    /// everything else (LOAD, ATTACH, CREATE...) runs once and applies to the whole database.
    pub(super) fn run_statement(&mut self, sql: &str) -> Res<()> {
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
    pub(super) fn load_ext(&mut self, name: &str, community: Option<bool>) -> Res<()> {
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
    pub(super) fn open_extensions(&mut self, cursor: Option<u64>) -> Res<()> {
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
}

/// `CREATE TEMP VIEW <sheet name>` showing the sheet's columns by their names, in its row
/// order. None when two columns have the same name, or the name is one of a working table.
fn sheet_view_sql(s: &Sheet) -> Option<String> {
    // never the name of a table of the working database (t1, v2...): the view would hide it
    let internal = s.name.len() > 1 && s.name.starts_with(['t', 'v']) && s.name[1..].bytes().all(|b| b.is_ascii_digit());
    if internal || s.name.starts_with("__") {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    if !s.cols.iter().all(|c| seen.insert(c.name.to_lowercase())) || s.cols.is_empty() {
        return None;
    }
    let cols: Vec<String> = s.cols.iter().map(|c| c.aliased()).collect();
    Some(format!("CREATE OR REPLACE TEMP VIEW {} AS SELECT {} FROM {}{};", q(&s.name), cols.join(", "), s.table.q(), s.table.order()))
}
