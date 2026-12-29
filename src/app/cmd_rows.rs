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
                let v = self.prompt_fields(&[("replace regex: ", ""), ("with (Tab): ", "")]).ok_or(CANCELLED)?;
                self.subst_regex(&v[0], &v[1], cmd == "subst-regex-all")?;
            }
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
                const FORMATS: [&str; 5] = [
                    "tsv     tab-separated, with header (spreadsheets)",
                    "csv     comma-separated, with header",
                    "json    array of objects",
                    "md      Markdown table",
                    "custom  delimiter, header, quote... in a list",
                ];
                let items: Vec<String> = FORMATS.iter().map(|f| f.to_string()).collect();
                let format = FORMATS[self.pick("copy as: ", &items).ok_or(CANCELLED)?].split(' ').next().unwrap_or("tsv");
                let opts = match format {
                    "tsv" => "FORMAT csv, DELIMITER '\t', HEADER true".to_string(),
                    "csv" => "FORMAT csv, HEADER true".into(),
                    "json" => "FORMAT json, ARRAY true".into(),
                    "md" => "md".into(),
                    _ => {
                        let mut fields = super::files::csv_fields(false);
                        self.options_form("copy options: ", "copy", &mut fields, |_| {})?;
                        super::files::opts_of(None, &fields)
                    }
                };
                let (text, n) = self.rows_text(select, &opts)?;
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
