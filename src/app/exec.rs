//! The command dispatcher: one match arm per command of the table.

use super::*;

impl<B: Backend> App<B> {
    pub fn exec(&mut self, cmd: &str) -> Res<()> {
        if !(self.sh().table.view && !VIEW_OK.contains(&cmd)) {
            return self.exec_on(cmd);
        }
        // Selections, edits, sorts... need a real table: turn the view into one first.
        self.replace_table("materializing the view", format!("SELECT * FROM {}", self.t()))?;
        let (id, mark, table) = (self.sh().id, self.sh().undo.len(), self.sh().table.clone());
        let res = self.exec_on(cmd);
        // One undo step back to the view, not two (the command's own snapshot is of the copy).
        if let Some(s) = self.sheets.iter_mut().find(|s| s.id == id) {
            if matches!(s.undo.get(mark), Some(Undo::Snap { table: t, .. }) if Rc::ptr_eq(t, &table)) {
                s.undo.remove(mark);
            }
        }
        res
    }

    pub(super) fn exec_on(&mut self, cmd: &str) -> Res<()> {
        let body = self.body();
        match cmd {
            "go-down" => self.shm().cur_row += 1,
            "go-up" => self.shm().cur_row = self.sh().cur_row.saturating_sub(1),
            "go-left" => self.shm().cur_col = self.sh().cur_col.saturating_sub(1),
            "go-right" => self.shm().cur_col += 1,
            "page-down" => {
                let s = self.shm();
                s.cur_row += body;
                s.top += body;
                s.top = s.top.min(s.nrows.saturating_sub(body));
            }
            "page-up" => {
                let s = self.shm();
                s.cur_row = s.cur_row.saturating_sub(body);
                s.top = s.top.saturating_sub(body);
            }
            "go-top" => self.shm().cur_row = 0,
            "go-bottom" => self.shm().cur_row = u64::MAX,
            "go-leftmost" => self.shm().cur_col = 0,
            "go-rightmost" => self.shm().cur_col = usize::MAX,
            "go-row" => {
                let n = self.ask_num("go to row: ")?;
                self.shm().cur_row = n;
            }
            "go-col-number" => {
                let n = self.ask_num("go to column: ")?;
                self.shm().cur_col = n as usize;
            }
            "go-col-regex" => {
                let re = self.ask("column name regex: ", "")?;
                let re = regex::RegexBuilder::new(&re).case_insensitive(true).build().map_err(err)?;
                let s = self.sh();
                let vis = s.vis();
                let n = vis.len();
                let hit = (1..=n).map(|d| (s.cur_col + d) % n).find(|&j| re.is_match(&s.cols[vis[j]].name));
                match hit {
                    Some(j) => self.shm().cur_col = j,
                    None => return Err("no matching column".into()),
                }
            }
            "go-prev-value" | "go-next-value" => {
                let e = self.col()?.expr();
                let (t, r) = (self.t(), self.sh().cur_row);
                let (op, dir) = if cmd == "go-next-value" { (">", "") } else { ("<", "DESC") };
                let sql = format!(
                    "SELECT rowid FROM {t} WHERE rowid {op} {r} AND {e} IS DISTINCT FROM (SELECT {e} FROM {t} WHERE rowid = {r}) ORDER BY rowid {dir} LIMIT 1"
                );
                match self.bg_rowid("searching", sql)? {
                    Some(r) => self.shm().cur_row = r,
                    None => return Err("no different value".into()),
                }
            }
            "go-prev-selected" => self.find(q(SEL), false)?,
            "go-next-selected" => self.find(q(SEL), true)?,
            "search-col" | "search-col-back" | "search-all" | "search-all-back" => {
                let re = self.ask("search regex: ", "")?;
                let cols: Vec<Column> = if cmd.starts_with("search-all") {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let cond = cols.iter().map(|c| format!("regexp_matches(CAST({} AS VARCHAR), {}, 'i')", c.expr(), lit(&re))).collect::<Vec<_>>();
                if cond.is_empty() {
                    return Err("no visible column".into());
                }
                let cond = format!("({})", cond.join(" OR "));
                let fwd = !cmd.ends_with("back");
                self.search = Some((cond.clone(), fwd));
                self.find(cond, fwd)?;
            }
            "search-next" | "search-prev" => {
                let (cond, fwd) = self.search.clone().ok_or("no previous search")?;
                self.find(cond, fwd == (cmd == "search-next"))?;
            }
            "key-col" => {
                let i = self.ci()?;
                self.change_cols(|s| {
                    s.cols[i].key = !s.cols[i].key;
                    let name = s.cols[i].name.clone();
                    let key = s.cols[i].key;
                    // A new key goes after the existing ones, an old one first among the rest.
                    let c = s.cols.remove(i);
                    let at = s.cols.iter().filter(|c| c.key).count();
                    s.cols.insert(at, c);
                    s.cur_col = s.vis().iter().position(|&j| s.cols[j].name == name && s.cols[j].key == key).unwrap_or(0);
                });
            }
            "hide-col" => {
                let i = self.ci()?;
                self.change_cols(|s| s.cols[i].hidden = true);
            }
            "unhide-cols" => self.change_cols(|s| s.cols.iter_mut().for_each(|c| c.hidden = false)),
            "width-full" => {
                let (i, j) = (self.ci()?, self.sh().cur_col);
                let full = self.sh().full_width(j);
                let s = self.shm();
                s.cols[i].width = if s.cols[i].width == full { full.min(MAX_AUTO_WIDTH) } else { full };
            }
            "width-full-all" => {
                let s = self.shm();
                for (j, i) in s.vis().into_iter().enumerate() {
                    s.cols[i].width = s.full_width(j);
                }
            }
            "width-set" => {
                let i = self.ci()?;
                let w = self.ask_num("width: ")?;
                self.shm().cols[i].width = w.clamp(1, 1000) as u16;
            }
            "rename-col" => {
                let i = self.ci()?;
                let old = self.sh().cols[i].name.clone();
                let name = self.ask("rename column: ", &old)?;
                if name.is_empty() {
                    return Err("empty name".into());
                }
                if self.sh().cols.iter().enumerate().any(|(j, c)| j != i && c.name.eq_ignore_ascii_case(&name)) {
                    return Err(format!("a column is already named {name}"));
                }
                self.change_cols(|s| s.cols[i].name = name);
            }
            "add-col-expr" => {
                let e = self.ask("new column = (SQL expression) ", "")?;
                self.add_col_expr(e)?;
            }
            "move-col-left" | "move-col-right" => {
                let s = self.sh();
                let vis = s.vis();
                let j = s.cur_col;
                let k = if cmd == "move-col-left" { j.checked_sub(1) } else { Some(j + 1).filter(|&k| k < vis.len()) };
                let Some(k) = k else { return Ok(()) };
                let (a, b) = (vis[j], vis[k]);
                if s.cols[a].key != s.cols[b].key {
                    return Err("key columns stay before the others".into());
                }
                self.change_cols(|s| {
                    s.cols.swap(a, b);
                    s.cur_col = k;
                });
            }
            "type-int" | "type-float" | "type-currency" | "type-date" | "type-string" | "type-reset" => {
                let i = self.ci()?;
                let cast = match cmd {
                    "type-int" => Some(Cast::Int),
                    "type-float" => Some(Cast::Float),
                    "type-currency" => Some(Cast::Currency),
                    "type-date" => Some(Cast::Date),
                    "type-string" => Some(Cast::Str),
                    _ => None,
                };
                self.change_cols(|s| {
                    s.cols[i].cast = cast;
                    s.cols[i].width = 0;
                });
            }
            "expand-col" => self.expand()?,
            "freeze-col" => self.freeze_col(false)?,
            "freeze-col-replace" => self.freeze_col(true)?,
            "set-format" => {
                let (i, c) = (self.ci()?, self.col()?);
                if !matches!(c.kind(), Kind::Date | Kind::Int | Kind::Float | Kind::Currency) {
                    return Err("formats apply to dates and numbers: set a type first (@ # % $)".into());
                }
                let current = c.effective_format().unwrap_or_default();
                let f = self.ask("format (strftime for dates, printf for numbers; empty: default): ", &current)?;
                let mut new = c.clone();
                new.format = Some(f.clone()).filter(|f| !f.is_empty());
                // check it on the data before keeping it
                let sql = format!("SELECT {} FROM {} LIMIT 1", new.display(), self.t());
                self.db.conn.query_row(&sql, [], |r| r.get::<_, Option<String>>(0)).map_err(err)?;
                self.change_cols(|s| {
                    s.cols[i].format = new.format;
                    s.cols[i].width = 0;
                });
            }
            "add-aggregator" => {
                let i = self.ci()?;
                let a = self.ask(&format!("aggregator ({AGGREGATORS}): "), "")?;
                agg_sql(&a, "x").ok_or(format!("unknown aggregator {a}"))?;
                self.change_cols(|s| {
                    let aggs = &mut s.cols[i].aggs;
                    match aggs.iter().position(|x| *x == a) {
                        Some(p) => drop(aggs.remove(p)),
                        None => aggs.push(a),
                    }
                });
                let c = self.col()?;
                self.msg(format!("{} aggregators: {}", c.name, c.aggs.join(" ")));
            }
            "show-aggregate" => {
                let c = self.col()?;
                let a = self.ask(&format!("aggregate ({AGGREGATORS}): "), "")?;
                let e = agg_sql(&a, &c.expr()).ok_or(format!("unknown aggregator {a}"))?;
                let sql = format!("SELECT CAST({e} AS VARCHAR) FROM {}", self.t());
                let v: Option<String> = self.bg("aggregating", move |c| c.query_row(&sql, [], |r| r.get(0)))?;
                self.msg(format!("{a} of {} = {}", c.name, v.unwrap_or_else(|| "null".into())));
            }
            "sort-asc" | "sort-desc" | "sort-add-asc" | "sort-add-desc" | "sort-keys-asc" | "sort-keys-desc" => {
                let desc = cmd.ends_with("desc");
                let mut sort = if cmd.starts_with("sort-add") { self.sh().sort.clone() } else { vec![] };
                if cmd.starts_with("sort-keys") {
                    let s = self.sh();
                    sort.extend(s.vis().iter().filter(|&&i| s.cols[i].key).map(|&i| (s.cols[i].expr(), desc)));
                    if sort.is_empty() {
                        return Err("no key columns".into());
                    }
                } else {
                    sort.push((self.col()?.expr(), desc));
                }
                let order: Vec<String> = sort.iter().map(|(e, d)| format!("{e} {} NULLS LAST", if *d { "DESC" } else { "ASC" })).collect();
                self.replace_table("sorting", format!("SELECT * FROM {} ORDER BY {}, rowid", self.t(), order.join(", ")))?;
                let s = self.shm();
                // widen sorted columns that have an automatic width, for the arrow
                for c in s.cols.iter_mut().filter(|c| sort.iter().any(|(e, _)| *e == c.expr())) {
                    if c.width <= MAX_AUTO_WIDTH {
                        c.width = 0;
                    }
                }
                s.sort = sort;
            }
            "select-row" | "toggle-row" | "unselect-row" => {
                let v = match cmd {
                    "select-row" => "true".into(),
                    "unselect-row" => "false".into(),
                    _ => format!("NOT {}", q(SEL)),
                };
                let r = self.sh().cur_row;
                let stmt = format!("UPDATE {} SET {} = {v} WHERE rowid = {r};", self.t(), q(SEL));
                self.db.conn.execute_batch(&stmt).map_err(err)?;
                self.log(stmt);
                self.changed()?;
                if let Some((sheet, rows)) = self.select_bin_rows(&format!("rowid = {r}"))? {
                    self.msg(format!("{rows} rows selected in {sheet}"));
                }
                self.shm().cur_row += 1;
            }
            "select-all" => self.select("true", "true")?,
            "unselect-all" => self.select("false", "true")?,
            "toggle-all" => self.select(&format!("NOT {}", q(SEL)), "true")?,
            "select-regex" | "unselect-regex" | "select-regex-all" | "unselect-regex-all" => {
                let re = self.ask(if cmd.starts_with("un") { "unselect regex: " } else { "select regex: " }, "")?;
                let cols: Vec<Column> = if cmd.ends_with("all") {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let cond: Vec<String> = cols.iter().map(|c| format!("regexp_matches(CAST({} AS VARCHAR), {}, 'i')", c.expr(), lit(&re))).collect();
                if cond.is_empty() {
                    return Err("no visible column".into());
                }
                self.select(if cmd.starts_with("un") { "false" } else { "true" }, &cond.join(" OR "))?;
            }
            "select-equal" | "select-equal-row" => {
                let cols: Vec<Column> = if cmd == "select-equal-row" {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let (t, r) = (self.t(), self.sh().cur_row);
                let cond: Vec<String> =
                    cols.iter().map(|c| format!("{e} IS NOT DISTINCT FROM (SELECT {e} FROM {t} WHERE rowid = {r})", e = c.expr())).collect();
                if cond.is_empty() {
                    return Err("no visible column".into());
                }
                self.select("true", &cond.join(" AND "))?;
            }
            "select-expr" | "unselect-expr" => {
                let un = cmd.starts_with("un");
                let e = self.ask(if un { "unselect where (SQL): " } else { "select where (SQL): " }, "")?;
                let e = resolve_names(&self.sh().cols, &e);
                self.select(if un { "false" } else { "true" }, &format!("({e})"))?;
            }
            "open-selected" | "open-selected-view" | "open-copy" => {
                let all = cmd == "open-copy";
                if !all && self.sh().nsel == 0 {
                    return Err("no rows selected".into());
                }
                let s = self.sh();
                let w = if all { String::new() } else { format!(" WHERE {}", q(SEL)) };
                let name = format!("{}_{}", s.name, if all { "copy" } else { "selected" });
                let (cols, history, src) = (s.cols.clone(), s.history.clone(), s.table.clone());
                let kind = SheetKind::Data { source: None };
                if cmd == "open-selected-view" {
                    let select = format!("{}{w}", copy_select(&src.name));
                    self.push_view("opening", name, select, kind, &cols, history, vec![src])?;
                    self.msg("view of the selected rows: it follows their selection");
                } else {
                    let select = format!("{}{w}{}", copy_select(&src.name), src.order());
                    self.push_new("copying", name, select, kind, &cols, history)?;
                }
            }
            "edit-cell" if matches!(self.sh().kind, SheetKind::Columns { .. }) => self.edit_column_attr()?,
            "edit-cell" => {
                let (c, base) = self.editable_col()?;
                let old = self.base_value(&base)?;
                let v = self.ask(&format!("{}: ", c.name), old.as_deref().unwrap_or(""))?;
                self.set_current_cell(Some(v))?;
            }
            "edit-selected" => {
                let (c, _) = self.editable_col()?;
                if self.sh().nsel == 0 {
                    return Err("no rows selected".into());
                }
                let v = self.ask(&format!("set {} of selected rows to: ", c.name), "")?;
                self.set_selected_cells(Some(v))?;
            }
            "yank-cell" => {
                let v = self.cell_value()?;
                self.msg(format!("copied {}", v.as_deref().unwrap_or("null")));
                self.cell_clip = Some(v);
            }
            "paste-cell" | "paste-cell-selected" => {
                let v = self.cell_clip.clone().ok_or("no cell copied (zy copies one)")?;
                if cmd == "paste-cell" { self.set_current_cell(v)? } else { self.set_selected_cells(v)? }
            }
            "syspaste-cell" | "syspaste-selected" => {
                let text = self.sys_paste()?;
                let v = text.strip_suffix('\n').unwrap_or(&text).to_string();
                if cmd == "syspaste-cell" { self.set_current_cell(Some(v))? } else { self.set_selected_cells(Some(v))? }
            }
            "syscopy-cell" => {
                let v = self.cell_value()?.unwrap_or_default();
                self.sys_copy(&v)?;
                self.msg("copied the cell to the system clipboard");
            }
            "syscopy-row" | "syscopy-selected" | "syscopy-column" => {
                let s = self.sh();
                let cols: Vec<String> = if cmd == "syscopy-column" {
                    vec![self.col()?.aliased()]
                } else {
                    s.vis().iter().map(|&i| s.cols[i].aliased()).collect()
                };
                if cols.is_empty() {
                    return Err("no visible column".into());
                }
                let rows = if cmd == "syscopy-row" {
                    if s.table.view { format!(" LIMIT 1 OFFSET {}", s.cur_row) } else { format!(" WHERE rowid = {}", s.cur_row) }
                } else if s.nsel == 0 {
                    return Err("no rows selected".into());
                } else {
                    format!(" WHERE {}{}", q(SEL), s.table.order())
                };
                let select = format!("SELECT {} FROM {}{rows}", cols.join(", "), s.table.q());
                // Rows as tab-separated text with a header; a column: one value per line.
                let header = cmd != "syscopy-column";
                let tmp = std::env::temp_dir().join(format!("rustydata-clip-{}.tsv", std::process::id()));
                let sql = format!("COPY ({select}) TO {} (FORMAT csv, DELIMITER '\t', HEADER {header})", lit(&tmp.to_string_lossy()));
                self.bg_exec("copying", sql)?;
                let text = std::fs::read_to_string(&tmp).map_err(err);
                let _ = std::fs::remove_file(&tmp);
                let text = text?;
                let n = text.lines().count().saturating_sub(header as usize);
                self.sys_copy(&text)?;
                self.msg(format!("copied {n} {} to the system clipboard", if cmd == "syscopy-column" { "values" } else { "rows" }));
            }
            "delete-row" | "delete-selected" => {
                let w = if cmd == "delete-row" { format!("rowid = {}", self.sh().cur_row) } else { q(SEL) };
                if self.sh().nrows == 0 || (cmd == "delete-selected" && self.sh().nsel == 0) {
                    return Err("nothing to delete".into());
                }
                self.yank(&w)?;
                let n = self.sh().nrows;
                self.replace_table("deleting", format!("SELECT * FROM {} WHERE NOT ({w}) ORDER BY rowid", self.t()))?;
                let d = n - self.sh().nrows;
                self.msg(format!("deleted {d} rows"));
            }
            "yank-row" | "yank-selected" => {
                let w = if cmd == "yank-row" { format!("rowid = {}", self.sh().cur_row) } else { q(SEL) };
                let n = self.yank(&w)?;
                self.msg(format!("copied {n} rows"));
            }
            "paste-after" | "paste-before" => {
                let (clip, h) = self.clip.clone().ok_or("clipboard is empty")?;
                let s = self.shm();
                for stmt in h {
                    if !s.history.contains(&stmt) {
                        s.history.push(stmt);
                    }
                }
                self.paste(&clip.q(), "rowid", cmd == "paste-after")?;
            }
            "add-row" => self.paste(&format!("(SELECT false AS {})", q(SEL)), "0", true)?,
            "add-rows" => {
                let n = self.ask_num("add rows: ")?;
                self.paste(&format!("(SELECT false AS {} FROM range({n}))", q(SEL)), "0", true)?;
            }
            "dive" => self.dive(false, false)?,
            "dive-copy" => self.dive(false, true)?,
            "dive-selected" => self.dive(true, false)?,
            "freq-col" | "freq-keys" => self.freq(cmd == "freq-keys")?,
            "describe" => {
                let s = self.sh();
                let cols: Vec<String> = s.vis().iter().map(|&i| s.cols[i].aliased()).collect();
                if cols.is_empty() {
                    return Err("no visible column".into());
                }
                let select = format!("SELECT *, false AS {} FROM (SUMMARIZE (SELECT {} FROM {}))", q(SEL), cols.join(", "), s.table.q());
                let name = format!("{}_describe", s.name);
                self.push_new("describing", name, select, SheetKind::Meta, &[], self.sh().history.clone())?;
            }
            "columns-sheet" => {
                let s = self.sh();
                let rows: Vec<Vec<String>> = s
                    .cols
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let src = match &c.src {
                            Src::Base(b) => b.clone(),
                            Src::Expr(e) => e.clone(),
                        };
                        let ty = match c.cast {
                            Some(_) => format!("{:?}", c.kind()).to_lowercase(),
                            None => c.ty.clone(),
                        };
                        vec![i.to_string(), c.name.clone(), ty, c.width.to_string(), c.hidden.to_string(), c.key.to_string(), c.aggs.join(" "), src]
                    })
                    .collect();
                // hidden columns last
                let mut rows = rows;
                rows.sort_by_key(|r| r[4] == "true");
                let select = values_select(&["#", "name", "type", "width", "hidden", "key", "aggregators", "source"], &rows);
                let (name, id) = (format!("{}_columns", s.name), s.id);
                self.push_new("listing", name, select, SheetKind::Columns { parent: id }, &[], vec![])?;
                self.shm().cols[0].hidden = true;
            }
            "sheets-sheet" => {
                let rows: Vec<Vec<String>> =
                    self.sheets.iter().map(|s| vec![s.id.to_string(), s.name.clone(), s.nrows.to_string(), s.cols.len().to_string()]).collect();
                let select = values_select(&["id", "name", "rows", "columns"], &rows);
                self.push_new("listing", "sheets".into(), select, SheetKind::Sheets, &[], vec![])?;
                self.shm().cols[0].hidden = true;
            }
            "pivot" => self.pivot()?,
            "unfurl-col" => self.unfurl()?,
            "melt" => self.melt()?,
            "join" => self.join()?,
            "open-file" => {
                let p = self.ask("open: ", "")?;
                self.open(&p)?;
            }
            "open-file-opts" => {
                let p = self.ask("open: ", "")?;
                let o = self.ask("reader options (e.g. sample_size=-1, all_varchar=true): ", "")?;
                self.open_with(&p, Some(o))?;
            }
            "save" => self.save()?,
            "reload" => {
                let SheetKind::Data { source: Some(src) } = &self.sh().kind else { return Err("this sheet has no file to reload".into()) };
                let select = format!("SELECT *, false AS {} FROM {src}", q(SEL));
                self.replace_table("reloading", select)?;
                let cols = sync_cols(&[], &schema(&self.db.conn, &self.sh().table.name).map_err(err)?);
                let s = self.shm();
                s.sort.clear();
                s.cols = cols;
                self.msg("reloaded");
            }
            "undo" => {
                let u = self.shm().undo.pop().ok_or("nothing to undo")?;
                match u {
                    Undo::Snap { table, cols, nrows, sort, history } => {
                        let s = self.shm();
                        (s.table, s.cols, s.nrows, s.sort, s.history) = (table, cols, nrows, sort, history);
                        s.clamp();
                        self.changed()?;
                    }
                    Undo::Cell { row, base, ty, old } => self.set_cell(row, &base, &ty, old)?,
                }
                self.msg("undone");
            }
            "info" => {
                let s = self.sh();
                let msg = format!(
                    "{}: {} rows, {} columns ({} hidden), {} selected, table {}",
                    s.name,
                    s.nrows,
                    s.cols.len(),
                    s.cols.iter().filter(|c| c.hidden).count(),
                    s.nsel,
                    s.table.name
                );
                self.msg(msg);
            }
            "show-sql" => {
                let s = self.sh();
                let rows: Vec<Vec<String>> = self.setup.iter().cloned().chain(s.sql_lines()).enumerate().map(|(i, l)| vec![(i + 1).to_string(), l]).collect();
                let name = format!("{}_sql", s.name);
                self.push_new("listing", name, values_select(&["step", "sql"], &rows), SheetKind::Meta, &[], vec![])?;
                let w = self.term.size().map(|s| s.width).unwrap_or(80);
                self.shm().cols[1].width = w.saturating_sub(6).max(20);
            }
            "toggle-multiline" => {
                let s = self.shm();
                s.multiline = !s.multiline;
                let on = s.multiline;
                self.msg(if on { "multiline rows" } else { "one line per row" });
            }
            "sql" => {
                let sql = self.ask("SQL: ", "")?;
                self.run_sql(&sql)?;
            }
            "load-extension" => self.open_extensions(None)?,
            "help" => {
                let rows: Vec<Vec<String>> = COMMANDS.iter().map(|(k, c, h)| vec![k.to_string(), c.to_string(), h.to_string()]).collect();
                let select = values_select(&["keys", "command", "description"], &rows);
                self.push_new("listing", "help".into(), select, SheetKind::Meta, &[], vec![])?;
            }
            "quit-sheet" => drop(self.sheets.pop()),
            "quit-all" => self.quit = true,
            _ => return Err(format!("unknown command {cmd}")),
        }
        if let Some(s) = self.sheets.last_mut() {
            s.clamp();
        }
        Ok(())
    }
}
