//! Plugins (`src/plugin.rs`): loading them (their macros created in the working database, so both
//! connections and saved `.sql` sessions have them), running their commands, opening files with
//! their formats. Also the categories of rows (`b`) and the time zone of the times shown (`zT`).

use super::*;
use crate::plugin::{self, Action};

/// The column that holds the categories of rows.
pub(crate) const CATEGORY: &str = "category";

/// Category colors, in the order categories are first seen.
const CATEGORY_COLORS: [Color; 10] = [
    Color::Red,
    Color::Green,
    Color::Yellow,
    Color::Blue,
    Color::Magenta,
    Color::Cyan,
    Color::Indexed(208),
    Color::Indexed(205),
    Color::Indexed(130),
    Color::Indexed(99),
];

/// The color of category `name` (categories: in the order first seen).
pub(super) fn category_color(categories: &[String], name: &str) -> Color {
    let i = categories.iter().position(|c| c == name).unwrap_or(categories.len());
    CATEGORY_COLORS[i % CATEGORY_COLORS.len()]
}

/// `~/x` as a path in the home folder.
fn home_path(p: &str) -> String {
    match (p.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => p.to_string(),
    }
}

impl<B: Backend> App<B> {
    /// Loads a plugin: a bundled one by name, a YAML file, or `NAME.yaml` in the plugins folder.
    /// Loaded again, it replaces its old version.
    pub fn load_plugin(&mut self, spec: &str) -> Res<()> {
        let spec = spec.trim();
        let text = match plugin::BUNDLED.iter().find(|b| b.0 == spec) {
            Some((_, text)) => text.to_string(),
            None => {
                let file = std::path::PathBuf::from(home_path(spec));
                let named = self.plugin_dir.as_ref().map(|d| d.join(format!("{spec}.yaml")));
                let path = [Some(file), named].into_iter().flatten().find(|p| p.is_file()).ok_or_else(|| {
                    let bundled: Vec<&str> = plugin::BUNDLED.iter().map(|b| b.0).collect();
                    format!("no plugin {spec}: give a file, or one of {}", bundled.join(", "))
                })?;
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?
            }
        };
        let p = plugin::parse(&text)?;
        for x in &p.extensions {
            self.load_ext(x, None).map_err(|e| format!("plugin {} needs the DuckDB extension {x}: {e}", p.name))?;
        }
        for m in &p.macros {
            self.run_statement(&m.sql()).map_err(|e| format!("plugin {}: {}: {e}", p.name, m.name))?;
            if !m.help.is_empty() {
                // shown in the function palette; not needed to replay a session
                let _ = self.db.conn.execute_batch(&format!("COMMENT ON MACRO {}{} IS {};", if m.table { "TABLE " } else { "" }, m.name, lit(&m.help)));
            }
        }
        let taken: Vec<&str> = p.commands.iter().filter_map(|c| c.key.as_deref()).filter(|k| command_for(k).is_some()).collect();
        let msg = format!(
            "plugin {}: {} functions, {} commands, {} formats (Ext > Plugins){}",
            p.name,
            p.macros.len(),
            p.commands.len(),
            p.formats.len(),
            if taken.is_empty() { String::new() } else { format!("; keys already used, left out: {}", taken.join(" ")) }
        );
        self.plugins.retain(|x| x.name != p.name);
        self.plugins.push(p);
        self.msg(msg);
        Ok(())
    }

    /// zL: a bundled plugin, one of the plugins folder, or a file.
    pub(super) fn load_plugin_form(&mut self) -> Res<()> {
        let mut specs: Vec<(String, String)> = plugin::BUNDLED
            .iter()
            .map(|(n, text)| (n.to_string(), plugin::parse(text).map(|p| p.description).unwrap_or_default()))
            .collect();
        if let Some(dir) = &self.plugin_dir {
            let mut files: Vec<String> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().to_str()?.strip_suffix(".yaml").map(str::to_string))
                .collect();
            files.sort();
            specs.extend(files.into_iter().map(|f| (f, format!("{}", dir.display()))));
        }
        let loaded = |n: &str| if self.plugins.iter().any(|p| p.name == n) { " (loaded)" } else { "" };
        let width = specs.iter().map(|s| s.0.len()).max().unwrap_or(0);
        let mut items: Vec<String> = specs.iter().map(|(n, d)| format!("{n:<width$}  {d}{}", loaded(n))).collect();
        items.push("a plugin file...".into());
        let i = self.pick("load plugin: ", &items).ok_or(CANCELLED)?;
        let spec = match specs.get(i) {
            Some(s) => s.0.clone(),
            None => self.ask("plugin file: ", "")?,
        };
        self.load_plugin(&spec)
    }

    /// The plugin command on these keys (built-in keys come first).
    pub(super) fn plugin_key(&self, keys: &str) -> Option<(usize, usize)> {
        self.plugins.iter().enumerate().find_map(|(p, pl)| pl.commands.iter().position(|c| c.key.as_deref() == Some(keys)).map(|c| (p, c)))
    }

    /// Runs plugin command `c` of plugin `p`, its outcome on the status line.
    pub(crate) fn run_plugin(&mut self, p: usize, c: usize) {
        self.status.clear();
        self.status_err = false;
        let r = self.plugin_cmd(p, c);
        self.report(r);
    }

    fn plugin_cmd(&mut self, p: usize, c: usize) -> Res<()> {
        if self.sheets.is_empty() {
            return Err("no sheet open".into());
        }
        let cmd = &self.plugins[p].commands[c];
        let (name, ask, action) = (cmd.name.clone(), cmd.ask.clone(), match &cmd.action {
            Action::Column { expr, title } => Action::Column { expr: expr.clone(), title: title.clone() },
            Action::Select(s) => Action::Select(s.clone()),
            Action::Open(s) => Action::Open(s.clone()),
            Action::Run(s) => Action::Run(s.clone()),
        });
        // a selection is a column of a table: a view becomes one (before {table} is named)
        if matches!(action, Action::Select(_)) && self.sh().table.view {
            self.replace_table("materializing the view", format!("SELECT * FROM {}", self.t()))?;
        }
        let mut answers = vec![];
        for label in &ask {
            answers.push(self.ask(label, "")?);
        }
        let col = self.col()?;
        let s = self.sh();
        let sql = format!("SELECT CAST({} AS VARCHAR) FROM {}", col.expr(), s.table.row(s.cur_row));
        let value: Option<String> = self.db.conn.query_row(&sql, [], |r| r.get(0)).ok().flatten();
        let vars = plugin::vars(&col.expr(), &col.name, &self.t(), value.as_deref(), &answers);
        let fill = |t: &str| plugin::fill(t, &vars);
        match action {
            Action::Column { expr, title } => {
                let title = fill(title.as_deref().unwrap_or(&format!("{{colname}}_{name}")));
                self.add_col_named(fill(&expr), Some(title))
            }
            Action::Select(cond) => {
                let cond = fill(&cond);
                let before = self.sh().nsel;
                self.select("true", &cond)?;
                self.msg(format!("{name}: {} rows selected", self.sh().nsel - before));
                Ok(())
            }
            Action::Open(q) | Action::Run(q) => self.run_sql(&fill(&q)),
        }
    }

    /// The plugin format a file opens with: the one named `filetype` (-f); else the first whose
    /// file names match; else the first that `detect`s most of its first lines. The formats of the
    /// bundled plugins count too: one that is not loaded yet is loaded for it. Some((SQL relation,
    /// format, plugin)).
    pub(super) fn plugin_format(&mut self, path: &str, filetype: Option<&str>) -> Res<Option<(String, String, String)>> {
        let bundled: Vec<plugin::Plugin> = plugin::BUNDLED.iter().filter(|b| !self.plugins.iter().any(|p| p.name == b.0)).filter_map(|b| plugin::parse(b.1).ok()).collect();
        let all: Vec<(&plugin::Plugin, &plugin::Format)> = self.plugins.iter().chain(&bundled).flat_map(|p| p.formats.iter().map(move |f| (p, f))).collect();
        let known = |e: &str| !e.is_empty() && loader::registry().iter().any(|l| l.extensions().contains(&e));
        let found = match filetype {
            Some(ft) => all.iter().find(|(_, f)| f.name == ft),
            None => all.iter().find(|(_, f)| f.matches(path, known)).or_else(|| {
                let lines = self.first_lines(path);
                all.iter().find(|(_, f)| f.detects(&lines))
            }),
        };
        let Some((p, f)) = found else { return Ok(None) };
        let (call, format, name) = (format!("{}({})", f.macro_name, lit(path)), f.name.clone(), p.name.clone());
        if !self.plugins.iter().any(|x| x.name == name) {
            self.load_plugin(&name)?;
        }
        Ok(Some((call, format, name)))
    }

    /// The first non-empty lines of a local text file (also .gz), to recognize its format; none
    /// for remote and binary files.
    fn first_lines(&self, path: &str) -> Vec<String> {
        let ext = loader::extension(path);
        if path.contains("://") || ["parquet", "xlsx", "xls", "duckdb", "ddb", "db", "sqlite", "sqlite3", "sql"].contains(&ext.as_str()) {
            return vec![];
        }
        let sql = format!(
            "SELECT line FROM read_csv({}, columns = {{'line': 'VARCHAR'}}, header = false, delim = chr(0), quote = '', escape = '', auto_detect = false, strict_mode = false) WHERE trim(line) <> '' LIMIT 20",
            lit(path)
        );
        self.db.conn.prepare(&sql).and_then(|mut st| st.query_map([], |r| r.get(0))?.collect()).unwrap_or_default()
    }

    /// The files to open: on a directory sheet the selected ones, else the one under the cursor.
    fn dir_files(&self) -> Vec<String> {
        let s = self.sh();
        let SheetKind::Directory { path } = &s.kind else { return vec![] };
        let which = self.rows_cond(s.nsel > 0);
        let sql = format!("SELECT name FROM {} WHERE {which} ORDER BY rowid", s.table.q());
        let names: Vec<String> = self.db.conn.prepare(&sql).and_then(|mut st| st.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        names.into_iter().filter(|n| !n.ends_with('/')).map(|n| path.join(n).to_string_lossy().into_owned()).collect()
    }

    /// The files a format opens: those of the directory sheet, else a path asked for.
    fn files_to_open(&mut self, how: &str) -> Res<Vec<String>> {
        let files = self.dir_files();
        if !files.is_empty() {
            return Ok(files);
        }
        Ok(vec![home_path(self.ask(&format!("open with {how}: "), "")?.trim())])
    }

    /// Ext > Plugins > open as: files read by a plugin's table macro.
    pub(super) fn open_as(&mut self, macro_name: &str) -> Res<()> {
        for path in self.files_to_open(macro_name)? {
            self.open_rel(loader::title_of(&path), format!("{macro_name}({})", lit(&path)), RelKind::Data, vec![], false)?;
        }
        Ok(())
    }

    /// O: the file under the cursor of a directory sheet (or the selected ones, or a path) opened
    /// with a format picked from the built-in readers and the plugins' formats.
    pub(super) fn open_as_form(&mut self) -> Res<()> {
        let plugin: Vec<(String, String)> = self.plugins.iter().flat_map(|p| p.formats.iter().map(move |f| (format!("{}  (plugin {})", f.name, p.name), f.macro_name.clone()))).collect();
        let builtin: Vec<&str> = loader::registry().iter().map(|l| l.name()).collect();
        let mut items: Vec<String> = plugin.iter().map(|p| p.0.clone()).collect();
        items.extend(builtin.iter().map(|b| format!("{b}  (built in)")));
        if plugin.is_empty() {
            items.push("more formats: load a plugin (zL), e.g. logs".into());
        }
        let i = self.pick("open as: ", &items).ok_or(CANCELLED)?;
        if let Some((_, m)) = plugin.get(i) {
            return self.open_as(&m.clone());
        }
        let Some(name) = builtin.get(i - plugin.len()).map(|b| b.to_string()) else { return self.load_plugin_form() };
        let files = self.files_to_open(&name)?;
        let old = self.opts.filetype.replace(name);
        let r = files.iter().try_for_each(|f| self.open(f));
        self.opts.filetype = old;
        r
    }

    /// b, gb: puts the cursor row (or the selected rows) in a category, picked or typed (a new
    /// one); "(none)" takes them out. The categories are a `category` column of the table.
    pub(super) fn categorize(&mut self, selected: bool) -> Res<()> {
        if selected && self.sh().nsel == 0 {
            return Err("no rows selected".into());
        }
        let t = self.t();
        let has = self.sh().cols.iter().any(|c| c.name == CATEGORY && matches!(c.src, Src::Base(_)));
        if has {
            let sql = format!("SELECT DISTINCT CAST({} AS VARCHAR) FROM {t} WHERE {} IS NOT NULL ORDER BY 1", q(CATEGORY), q(CATEGORY));
            let mut st = self.db.conn.prepare(&sql).map_err(err)?;
            let found: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
            self.see_categories(found);
        }
        let mut items = self.categories.clone();
        items.push("(none)".into());
        let label = if selected { "category of the selected rows (or type a new one): " } else { "category of this row (or type a new one): " };
        let picked = self.pick_or_type(label, &items).ok_or(CANCELLED)?;
        let v = if picked == "(none)" { "NULL".to_string() } else { lit(picked.trim()) };
        if picked.trim().is_empty() {
            return Err("no category given".into());
        }
        let cond = self.rows_cond(selected);
        let c = q(CATEGORY);
        let select = if has {
            format!("SELECT * REPLACE (CASE WHEN {cond} THEN {v} ELSE {c} END AS {c}) FROM {t} ORDER BY rowid")
        } else {
            format!("SELECT *, CASE WHEN {cond} THEN CAST({v} AS VARCHAR) END AS {c} FROM {t} ORDER BY rowid")
        };
        self.replace_table("categorizing", select)?;
        if !has {
            // next to the key columns, where it is seen
            let s = self.shm();
            if let Some(i) = s.cols.iter().position(|c| c.name == CATEGORY) {
                let col = s.cols.remove(i);
                let at = s.cols.iter().filter(|c| c.key).count();
                s.cols.insert(at, col);
            }
        }
        if picked != "(none)" {
            self.see_categories(vec![picked.trim().to_string()]);
        }
        let n = if selected { self.sh().nsel } else { 1 };
        self.msg(if picked == "(none)" { format!("{n} rows out of their category") } else { format!("{n} rows in {}", picked.trim()) });
        Ok(())
    }

    /// Categories not seen before get the next colors.
    pub(super) fn see_categories(&mut self, names: Vec<String>) {
        for n in names {
            if !self.categories.contains(&n) {
                self.categories.push(n);
            }
        }
    }

    /// zT: the time zone times with a zone are shown in (DuckDB's icu extension, loaded here).
    pub(super) fn set_timezone(&mut self) -> Res<()> {
        self.ensure_icu()?;
        let zones: Vec<String> = {
            let mut st = self.db.conn.prepare("SELECT name FROM pg_timezone_names() ORDER BY name").map_err(err)?;
            st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
        };
        let now: String = self.db.conn.query_row("SELECT current_setting('TimeZone')", [], |r| r.get(0)).map_err(err)?;
        let i = self.pick(&format!("time zone (now {now}): "), &zones).ok_or(CANCELLED)?;
        self.use_timezone(&zones[i])
    }

    /// Sets the time zone on both connections and draws the times again.
    pub fn use_timezone(&mut self, zone: &str) -> Res<()> {
        self.ensure_icu()?;
        self.run_statement(&format!("SET TimeZone = {}", lit(zone)))?;
        for s in &mut self.sheets {
            s.cache = None;
        }
        self.msg(format!("times with a zone are shown in {zone} (z@ gives a column UTC times)"));
        Ok(())
    }

    /// Time zones need DuckDB's icu extension (installed once, then loaded).
    pub(super) fn ensure_icu(&mut self) -> Res<()> {
        let loaded: bool = self.db.conn.query_row("SELECT coalesce(bool_or(loaded), false) FROM duckdb_extensions() WHERE extension_name = 'icu'", [], |r| r.get(0)).unwrap_or(false);
        if loaded {
            return Ok(());
        }
        self.load_ext("icu", Some(false)).map_err(|e| format!("time zones need DuckDB's icu extension: {e}"))?;
        // the worker loaded it; this connection too
        self.db.conn.execute_batch("LOAD icu;").map_err(err)
    }

}
