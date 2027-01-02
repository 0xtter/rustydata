//! Commands opening, deriving, saving and closing sheets, and running SQL.

use super::*;

impl<B: Backend> App<B> {
    /// Runs `cmd` if it is one of the sheets, data, files and SQL commands; false when it is not.
    pub(super) fn exec_sheets(&mut self, cmd: &str) -> Res<bool> {
        match cmd {
            "dive" => self.dive(false, false)?,
            "dive-copy" => self.dive(false, true)?,
            "dive-selected" => self.dive(true, false)?,
            "freq-col" | "freq-keys" => self.freq(cmd == "freq-keys")?,
            "plot" | "plot-all" => self.plot(cmd == "plot-all")?,
            "plot-opts" => self.plot_form()?,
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
            "open-file-opts" => self.open_form()?,
            "save" | "save-opts" => self.save(cmd == "save-opts")?,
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
                // the working database on disk (all sheets, undo steps included)
                let size: String = self
                    .db
                    .conn
                    .query_row("SELECT database_size FROM pragma_database_size() WHERE database_name = current_database()", [], |r| r.get(0))
                    .unwrap_or_else(|_| "?".into());
                let s = self.sh();
                let msg = format!(
                    "{}: {} rows, {} columns ({} hidden), {} selected, table {}, {} undo steps; working database: {size}",
                    s.name,
                    s.nrows,
                    s.cols.len(),
                    s.cols.iter().filter(|c| c.hidden).count(),
                    s.nsel,
                    s.table.name,
                    s.undo.len()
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
            "sql" => {
                let sql = self.ask("SQL: ", "")?;
                self.run_sql(&sql)?;
            }
            "load-extension" => self.open_extensions(None)?,
            "command-palette" => {
                // the built-in commands, then those of the plugins
                let plugin_cmds: Vec<(usize, usize, String, String, String)> = self
                    .plugins
                    .iter()
                    .enumerate()
                    .flat_map(|(p, pl)| pl.commands.iter().enumerate().map(move |(c, cmd)| (p, c, cmd.name.clone(), format!("{} (plugin {})", cmd.help, pl.name), cmd.key.clone().unwrap_or_default())))
                    .collect();
                let width = COMMANDS.iter().map(|c| c.name.len()).chain(plugin_cmds.iter().map(|c| c.2.len())).max().unwrap_or(0);
                let items: Vec<String> = COMMANDS
                    .iter()
                    .map(|c| format!("{:<width$}  {}  [{}]", c.name, c.help, c.keys))
                    .chain(plugin_cmds.iter().map(|c| format!("{:<width$}  {}  [{}]", c.2, c.3, c.4)))
                    .collect();
                if let Some(i) = self.pick("command: ", &items) {
                    match COMMANDS.get(i) {
                        Some(c) if c.name != "command-palette" => self.exec(c.name)?,
                        Some(_) => {}
                        None => {
                            let (p, c) = (plugin_cmds[i - COMMANDS.len()].0, plugin_cmds[i - COMMANDS.len()].1);
                            self.run_plugin(p, c);
                        }
                    }
                }
            }
            "set-timezone" => self.set_timezone()?,
            "load-plugin" => self.load_plugin_form()?,
            "restore-session" => self.restore_session(false)?,
            "open-as" => self.open_as_form()?,
            "function-palette" => {
                let sql = "SELECT function_name, function_type, bool_or(coalesce(len(parameters), 0) > 0), \
                             coalesce(max(description), max(comment), ''), coalesce(max(extension_name), '') \
                           FROM duckdb_functions() \
                           WHERE database_name IN ('system', current_database()) AND schema_name = 'main' \
                             AND function_type IN ('scalar', 'aggregate', 'macro', 'table', 'table_macro') \
                             AND NOT starts_with(function_name, '__') \
                           GROUP BY 1, 2 ORDER BY 1, 2";
                let funcs: Vec<(String, String, bool, String, String)> = {
                    let mut st = self.db.conn.prepare(sql).map_err(err)?;
                    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
                };
                let width = funcs.iter().map(|f| f.0.chars().count()).max().unwrap_or(0).min(30);
                let items: Vec<String> = funcs
                    .iter()
                    .map(|(n, ty, _, d, ext)| {
                        let ext = if ext.is_empty() { String::new() } else { format!(" [{ext}]") };
                        format!("{n:<width$}  {ty:<9}  {}{ext}", d.replace('\n', " "))
                    })
                    .collect();
                if let Some(i) = self.pick("function: ", &items) {
                    let (n, ty, args, ..) = &funcs[i];
                    let (n, ty, args) = (n.clone(), ty.clone(), *args);
                    self.use_function(&n, &ty, args)?;
                }
            }
            "help" => {
                let rows: Vec<Vec<String>> = COMMANDS.iter().map(|c| vec![c.keys.into(), c.name.into(), c.help.into()]).collect();
                let select = values_select(&["keys", "command", "description"], &rows);
                self.push_new("listing", "help".into(), select, SheetKind::Meta, &[], vec![])?;
            }
            "quit-sheet" => {
                let id = self.sheets.pop().map(|s| s.id);
                // the rows of a graph's bar (Enter): back to the graph
                if self.graph_under.as_ref().is_some_and(|g| Some(g.0) == id) && !self.sheets.is_empty() {
                    self.graph = self.graph_under.take().map(|g| g.1);
                }
            }
            "quit-all" => self.quit = true,
            _ => return Ok(false),
        }
        Ok(true)
    }
}
