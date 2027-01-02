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

/// A plugin in the zL list: name, description, where it is, (repository, file) to download it from.
type Listed = (String, String, String, Option<(String, String)>);

/// `~/x` as a path in the home folder.
fn home_path(p: &str) -> String {
    match (p.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => p.to_string(),
    }
}

impl<B: Backend> App<B> {
    /// Loads a plugin, the first found: `NAME.yaml` in the plugins folder, a bundled one, a file or
    /// URL, one downloaded before (the cache), else the first repository listing it (downloaded
    /// and cached). Loaded again, it replaces its old version.
    pub fn load_plugin(&mut self, spec: &str) -> Res<()> {
        let text = self.plugin_text(spec.trim())?;
        self.load_plugin_text(&text)
    }

    fn plugin_text(&mut self, spec: &str) -> Res<String> {
        if let Some(p) = self.plugin_dir.as_ref().map(|d| d.join(format!("{spec}.yaml"))).filter(|p| p.is_file()) {
            return std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()));
        }
        if let Some((_, text)) = plugin::BUNDLED.iter().find(|b| b.0 == spec) {
            return Ok(text.to_string());
        }
        if spec.contains('/') || spec.ends_with(".yaml") {
            return self.fetch(spec);
        }
        if let Some(p) = self.cached(spec) {
            return std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()));
        }
        let mut errors = vec![];
        for repo in self.plugin_repos.clone() {
            match self.repo_index(&repo) {
                Ok(list) => {
                    if let Some(e) = list.into_iter().find(|e| e.name == spec) {
                        return self.download(&repo, &e.file);
                    }
                }
                Err(e) => errors.push(e),
            }
        }
        let bundled: Vec<&str> = plugin::BUNDLED.iter().map(|b| b.0).collect();
        Err(format!("no plugin {spec}: not bundled ({}), not in the repositories{}", bundled.join(", "), if errors.is_empty() { String::new() } else { format!(" ({})", errors.join("; ")) }))
    }

    fn load_plugin_text(&mut self, text: &str) -> Res<()> {
        let p = plugin::parse(text)?;
        for r in &p.requires {
            if !self.plugins.iter().any(|x| &x.name == r) {
                self.load_plugin(r).map_err(|e| format!("plugin {} requires {r}: {e}", p.name))?;
            }
        }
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

    /// A file's or a URL's text (DuckDB's read_text: https, s3... through httpfs).
    fn fetch(&mut self, at: &str) -> Res<String> {
        if !at.contains("://") {
            let p = home_path(at);
            return std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}"));
        }
        let sql = format!("SELECT content FROM read_text({})", lit(at));
        self.fetch_sql(at, sql)?.ok_or_else(|| format!("{at}: empty"))
    }

    /// One value of `sql`, which reads `at` over the network: a short timeout and no retry, so an
    /// unreachable network costs seconds, not minutes.
    fn fetch_sql(&mut self, at: &str, sql: String) -> Res<Option<String>> {
        if self.offline {
            return Err(format!("{at}: offline (config.yaml)"));
        }
        self.bg(&format!("downloading {at}"), move |c| {
            let _ = c.execute_batch("LOAD httpfs; SET http_timeout = 5; SET http_retries = 0;");
            let got = c.query_row(&sql, [], |r| r.get(0));
            let _ = c.execute_batch("RESET http_timeout; RESET http_retries;");
            got
        })
        .map_err(|e| format!("{at}: {e}"))
    }

    /// A repository's plugins, from its `index.yaml`.
    fn repo_index(&mut self, repo: &str) -> Res<Vec<plugin::Entry>> {
        let text = self.fetch(&format!("{}/index.yaml", repo.trim_end_matches('/')))?;
        plugin::parse_index(&text).map_err(|e| format!("{repo}: {e}"))
    }

    /// A plugin of a repository, downloaded and kept in the cache (to load it offline, and to
    /// know its formats when a file needs one).
    fn download(&mut self, repo: &str, file: &str) -> Res<String> {
        let text = self.fetch(&format!("{}/{file}", repo.trim_end_matches('/')))?;
        let p = plugin::parse(&text)?;
        if let Some(dir) = &self.plugin_cache {
            let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(dir.join(format!("{}.yaml", p.name)), &text));
        }
        Ok(text)
    }

    fn cached(&self, name: &str) -> Option<std::path::PathBuf> {
        self.plugin_cache.as_ref().map(|d| d.join(format!("{name}.yaml"))).filter(|p| p.is_file())
    }

    /// The plugins downloaded before (the cache).
    fn cached_plugins(&self) -> Vec<plugin::Plugin> {
        let Some(dir) = &self.plugin_cache else { return vec![] };
        let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "yaml")).collect();
        files.sort();
        files.iter().filter_map(|f| plugin::parse(&std::fs::read_to_string(f).ok()?).ok()).collect()
    }

    /// Plugins not loaded whose formats a file may need: the bundled ones and those downloaded.
    fn known_plugins(&self) -> Vec<plugin::Plugin> {
        let loaded = |n: &str| self.plugins.iter().any(|p| p.name == n);
        let mut found: Vec<plugin::Plugin> = plugin::BUNDLED.iter().filter_map(|b| plugin::parse(b.1).ok()).collect();
        found.extend(self.cached_plugins());
        found.retain(|p| !loaded(&p.name));
        found
    }

    /// zL: the plugins of the plugins folder, the bundled ones, those of the repositories (and the
    /// ones downloaded before, when a repository cannot be reached), or a file or URL.
    pub(super) fn load_plugin_form(&mut self) -> Res<()> {
        let mut found: Vec<Listed> = vec![];
        if let Some(dir) = self.plugin_dir.clone() {
            let mut files: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "yaml")).collect();
            files.sort();
            for f in files {
                let desc = std::fs::read_to_string(&f).ok().and_then(|t| plugin::parse(&t).ok()).map(|p| p.description).unwrap_or_default();
                let name = f.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned());
                found.push((name, desc, "your plugins folder".into(), None));
            }
        }
        for (n, text) in plugin::BUNDLED {
            found.push((n.to_string(), plugin::parse(text).map(|p| p.description).unwrap_or_default(), "bundled".into(), None));
        }
        let mut unreachable = vec![];
        for repo in self.plugin_repos.clone() {
            match self.repo_index(&repo) {
                Ok(list) => {
                    let short = repo.trim_start_matches("https://").trim_start_matches("raw.githubusercontent.com/").trim_end_matches('/').to_string();
                    found.extend(list.into_iter().map(|e| (e.name, e.description, short.clone(), Some((repo.clone(), e.file)))));
                }
                Err(e) => unreachable.push(e),
            }
        }
        // offline: the plugins downloaded before
        for p in self.cached_plugins() {
            if !found.iter().any(|f| f.0 == p.name) {
                found.push((p.name, p.description, "downloaded before".into(), None));
            }
        }
        let loaded = |n: &str| if self.plugins.iter().any(|p| p.name == n) { "  (loaded)" } else { "" };
        let width = found.iter().map(|s| s.0.len()).max().unwrap_or(0);
        let mut items: Vec<String> = found.iter().map(|(n, d, w, _)| format!("{n:<width$}  {d}  [{w}]{}", loaded(n))).collect();
        items.push("a plugin file or URL...".into());
        // in the list: the status line is under the prompt
        items.extend(unreachable.iter().map(|e| format!("(repository not reached: {e})")));
        let i = self.pick("load plugin (a repository's is downloaded again): ", &items).ok_or(CANCELLED)?;
        match found.get(i).cloned() {
            Some((_, _, _, Some((repo, file)))) => {
                let text = self.download(&repo, &file)?;
                self.load_plugin_text(&text)
            }
            Some((name, ..)) => self.load_plugin(&name),
            None if i == found.len() => {
                let at = self.ask("plugin file or URL: ", "")?;
                self.load_plugin(&at)
            }
            None => Err(format!("repository not reached: {}", unreachable[i - found.len() - 1])),
        }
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
    /// bundled and downloaded plugins count too: one that is not loaded yet is loaded for it. Some((SQL relation,
    /// format, plugin)).
    pub(super) fn plugin_format(&mut self, path: &str, filetype: Option<&str>) -> Res<Option<(String, String, String)>> {
        let Some((call, format, name)) = self.find_format(path, filetype) else { return Ok(None) };
        if !self.plugins.iter().any(|x| x.name == name) {
            self.load_plugin(&name)?;
        }
        Ok(Some((call, format, name)))
    }

    /// The first format (loaded, bundled or downloaded plugins) that opens this file: (SQL
    /// relation, format, plugin).
    fn find_format(&self, path: &str, filetype: Option<&str>) -> Option<(String, String, String)> {
        let others = self.known_plugins();
        let all: Vec<(&plugin::Plugin, &plugin::Format)> = self.plugins.iter().chain(&others).flat_map(|p| p.formats.iter().map(move |f| (p, f))).collect();
        let found = match filetype {
            Some(ft) => all.iter().find(|(_, f)| f.name == ft),
            None => plugin::choose(&all, |(_, f)| f, path, || self.first_lines(path)),
        };
        found.map(|(p, f)| (format!("{}({})", f.macro_name, lit(path)), f.name.clone(), p.name.clone()))
    }

    /// At start (`plugin_updates`: start, or daily): each repository's plugins downloaded into
    /// the cache, only when the repository changed since: a GitHub one by its last commit (then
    /// downloaded at that commit), another by its index.yaml, a folder every time (no network).
    /// What could not be reached.
    pub fn update_plugins(&mut self, daily: bool) -> Vec<String> {
        let Some(dir) = self.plugin_cache.clone() else { return vec![] };
        let state = dir.join("repos.txt");
        let age = std::fs::metadata(&state).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if daily && age.is_some_and(|a| a.as_secs() < 86400) {
            return vec![];
        }
        // one line per repository: revision, URL, the plugins it gave
        let old = std::fs::read_to_string(&state).unwrap_or_default();
        let mut known: Vec<(String, String, String)> = old
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(3, '\t').map(str::to_string);
                Some((f.next()?, f.next()?, f.next().unwrap_or_default()))
            })
            .collect();
        let mut failed = vec![];
        let mut got = std::collections::HashSet::new();
        for repo in self.plugin_repos.clone() {
            let (rev, base) = match self.repo_revision(&repo) {
                Ok(r) => r,
                Err(e) => {
                    failed.push(e);
                    continue;
                }
            };
            let cached = |names: &str| names.split(',').filter(|n| !n.is_empty()).all(|n| dir.join(format!("{n}.yaml")).is_file());
            if known.iter().any(|(r, u, names)| *u == repo && *r == rev && cached(names)) {
                got.extend(known.iter().filter(|k| k.1 == repo).flat_map(|k| k.2.split(',').map(str::to_string).collect::<Vec<_>>()));
                continue;
            }
            match self.repo_index(&base) {
                Err(e) => failed.push(e),
                Ok(list) => {
                    let mut names = vec![];
                    for e in list {
                        // a name in two repositories: the first one's
                        if got.insert(e.name.clone()) {
                            match self.download(&base, &e.file) {
                                Ok(_) => names.push(e.name),
                                Err(x) => failed.push(x),
                            }
                        }
                    }
                    // a plugin the repository no longer has: out of the cache too
                    for gone in known.iter().filter(|k| k.1 == repo).flat_map(|k| k.2.split(',')).filter(|n| !n.is_empty() && !got.contains(*n)) {
                        let _ = std::fs::remove_file(dir.join(format!("{gone}.yaml")));
                    }
                    known.retain(|k| k.1 != repo);
                    known.push((rev, repo.clone(), names.join(",")));
                }
            }
        }
        let text: String = known.iter().map(|(r, u, n)| format!("{r}\t{u}\t{n}\n")).collect();
        let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&state, text));
        failed
    }

    /// A repository's revision, and where to download its files from: a GitHub repository's last
    /// commit (its files at that commit), else a hash of its index.yaml; a folder: always new.
    fn repo_revision(&mut self, repo: &str) -> Res<(String, String)> {
        let base = repo.trim_end_matches('/').to_string();
        if !base.contains("://") {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            return Ok((format!("folder-{now}"), base));
        }
        if let Some(rest) = base.strip_prefix("https://raw.githubusercontent.com/") {
            let p: Vec<&str> = rest.splitn(4, '/').collect();
            if p.len() >= 3 {
                let api = format!("https://api.github.com/repos/{}/{}/commits/{}", p[0], p[1], p[2]);
                let sql = format!("SELECT json_extract_string(content, '$.sha') FROM read_text({})", lit(&api));
                // the API may refuse (rate limit): then as any other host
                if let Ok(Some(sha)) = self.fetch_sql(&api, sql) {
                    let sub = p.get(3).map_or(String::new(), |s| format!("/{s}"));
                    return Ok((sha.clone(), format!("https://raw.githubusercontent.com/{}/{}/{sha}{sub}", p[0], p[1])));
                }
            }
        }
        let index = self.fetch(&format!("{base}/index.yaml"))?;
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        index.hash(&mut h);
        Ok((format!("index-{:016x}", h.finish()), base))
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
        // (label, macro, plugin): loaded plugins first, then bundled and downloaded ones
        let others = self.known_plugins();
        let plugin: Vec<(String, String, String)> =
            self.plugins.iter().chain(&others).flat_map(|p| p.formats.iter().map(move |f| (format!("{}  (plugin {})", f.name, p.name), f.macro_name.clone(), p.name.clone()))).collect();
        let builtin: Vec<&str> = loader::registry().iter().map(|l| l.name()).collect();
        let mut items: Vec<String> = plugin.iter().map(|p| p.0.clone()).collect();
        items.extend(builtin.iter().map(|b| format!("{b}  (built in)")));
        if plugin.is_empty() {
            items.push("more formats: load a plugin (zL), e.g. logs".into());
        }
        let i = self.pick("open as: ", &items).ok_or(CANCELLED)?;
        if let Some((_, m, p)) = plugin.get(i).cloned() {
            if !self.plugins.iter().any(|x| x.name == p) {
                self.load_plugin(&p)?;
            }
            return self.open_as(&m);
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
