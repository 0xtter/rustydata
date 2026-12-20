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
        let rels = loader::open(&self.db.conn, path, &self.opts)?;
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
