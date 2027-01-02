//! Commands on rows and cells: selection, editing, deleting, copying and pasting (also with the system clipboard).

use super::*;

impl<B: Backend> App<B> {
    /// Runs `cmd` if it is one of the rows, cells and selection commands; false when it is not.
    pub(super) fn exec_rows(&mut self, cmd: &str) -> Res<bool> {
        match cmd {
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
                let what = if cmd.starts_with("un") { "unselect" } else { "select" };
                let re = self.ask(&format!("{what} regex{}: ", self.re_opts.tag()), "")?;
                let cols: Vec<Column> = if cmd.ends_with("all") {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let (p, o) = self.re_opts.sql(&re, true, "");
                let cond: Vec<String> = cols.iter().map(|c| format!("regexp_matches(CAST({} AS VARCHAR), {p}, {o})", c.expr())).collect();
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
                let e = resolve_names(&self.db.conn, &self.sh().cols, &e);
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
                let v = self.ask_value(&format!("{}: ", c.name), old.as_deref().unwrap_or(""))?;
                self.set_current_cell(Some(v))?;
            }
            "subst-regex" | "subst-regex-all" => {
                let label = format!("replace regex{}: ", self.re_opts.tag());
                let v = self.prompt_fields(&[(&label, ""), ("with (Tab): ", "")]).ok_or(CANCELLED)?;
                self.subst_regex(&v[0], &v[1], cmd == "subst-regex-all")?;
            }
            "set-category" | "set-category-selected" => self.categorize(cmd.ends_with("selected"))?,
            "edit-selected" => {
                let (c, _) = self.editable_col()?;
                if self.sh().nsel == 0 {
                    return Err("no rows selected".into());
                }
                let v = self.ask_value(&format!("set {} of selected rows to: ", c.name), "")?;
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
                let from = if cmd == "syscopy-row" {
                    s.table.row(s.cur_row)
                } else if s.nsel == 0 {
                    return Err("no rows selected".into());
                } else {
                    format!("{} WHERE {}{}", s.table.q(), q(SEL), s.table.order())
                };
                let select = format!("SELECT {} FROM {from}", cols.join(", "));
                // A column: the values as they are, one per line (pasted SQL must stay SQL, not CSV).
                if cmd == "syscopy-column" {
                    let values: Vec<String> = self.bg("copying", move |c| {
                        let mut st = c.prepare(&format!("SELECT CAST(c AS VARCHAR) FROM ({select}) AS s(c)"))?;
                        st.query_map([], |r| Ok(r.get::<_, Option<String>>(0)?.unwrap_or_default()))?.collect()
                    })?;
                    self.sys_copy(&(values.join("\n") + "\n"))?;
                    self.msg(format!("copied {} values to the system clipboard", values.len()));
                    return Ok(true);
                }
                // the settings in a list; Enter right away copies tab-separated with a header
                let mut fields = vec![("format".to_string(), "tsv".to_string())];
                super::options::clip_fields(&mut fields);
                self.options_form("copy options: ", "copy", &mut fields, super::options::clip_fields, "(none)")?;
                let format = fields[0].1.clone();
                let (text, n) = self.rows_text(select, super::options::clip_opts(&fields))?;
                self.sys_copy(&text)?;
                self.msg(format!("copied {n} rows to the system clipboard ({format})"));
            }
            "delete-row" | "delete-selected" => {
                let w = self.rows_cond(cmd == "delete-selected");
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
                let w = self.rows_cond(cmd == "yank-selected");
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
            "toggle-multiline" => {
                let s = self.shm();
                s.multiline = !s.multiline;
                let on = s.multiline;
                self.msg(if on { "multiline rows" } else { "one line per row" });
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
