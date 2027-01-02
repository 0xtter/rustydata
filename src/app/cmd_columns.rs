//! Commands on columns: keys, visibility, widths, names, types and formats, expressions, freezing, sorting.

use super::*;

impl<B: Backend> App<B> {
    /// Runs `cmd` if it is one of the columns and sorting commands; false when it is not.
    pub(super) fn exec_columns(&mut self, cmd: &str) -> Res<bool> {
        match cmd {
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
            "extract-regex" | "capture-regex" => {
                let re = self.ask(&format!("extract regex{}: ", self.re_opts.tag()), "")?;
                self.extract_regex(&re, cmd == "capture-regex")?;
            }
            "split-regex" => {
                let re = self.ask(&format!("split regex{}: ", self.re_opts.tag()), "")?;
                self.split_regex(&re)?;
            }
            "move-col-left" | "move-col-right" => {
                let s = self.sh();
                let vis = s.vis();
                let j = s.cur_col;
                let k = if cmd == "move-col-left" { j.checked_sub(1) } else { Some(j + 1).filter(|&k| k < vis.len()) };
                let Some(k) = k else { return Ok(true) };
                let (a, b) = (vis[j], vis[k]);
                if s.cols[a].key != s.cols[b].key {
                    return Err("key columns stay before the others".into());
                }
                self.change_cols(|s| {
                    s.cols.swap(a, b);
                    s.cur_col = k;
                });
            }
            "type-date-utc" => {
                let i = self.ci()?;
                self.change_cols(|s| {
                    s.cols[i].cast = Some(Cast::DateUtc);
                    s.cols[i].width = 0;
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
            "collapse-col" => self.collapse()?,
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
                let set = self.col()?.aggs;
                let a = self.pick_aggregator("aggregator (+ adds, again removes): ", &set)?;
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
                let a = self.pick_aggregator("aggregate: ", &[])?;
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
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl<B: Backend> App<B> {
    /// Picks an aggregator in a list; those in `set` are checked.
    fn pick_aggregator(&mut self, label: &str, set: &[String]) -> Res<String> {
        let width = AGGREGATORS.iter().map(|a| a.0.len()).max().unwrap_or(0);
        let items: Vec<String> = AGGREGATORS
            .iter()
            .map(|(n, d)| format!("{} {n:<width$}  {d}", if set.iter().any(|s| s == n) { "[x]" } else { "[ ]" }))
            .collect();
        let i = self.pick(label, &items).ok_or(CANCELLED)?;
        Ok(AGGREGATORS[i].0.to_string())
    }
}
