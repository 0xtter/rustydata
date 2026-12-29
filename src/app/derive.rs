//! Sheets made from the current sheet: frequency, dives, pivot, melt, join, functions.

use super::*;

impl<B: Backend> App<B> {
    /// Sheet of DuckDB functions (of one extension, or all); Enter uses one on the sheet below.
    pub fn open_functions(&mut self, ext: Option<&str>) -> Res<()> {
        let parent = self.sheets.last().map(|s| s.id).unwrap_or(0);
        let filter = ext.map(|e| format!(" AND extension_name = {}", lit(e))).unwrap_or_default();
        let select = format!(
            "SELECT function_name AS function, coalesce(extension_name, '') AS extension, function_type AS type, \
               function_name || '(' || array_to_string(list_transform(range(coalesce(len(parameters), 0)), \
                 lambda i: coalesce(parameters[i + 1], '?') || coalesce(' ' || parameter_types[i + 1], '')), ', ') || ')' AS signature, \
               return_type AS returns, description, array_to_string(examples, '  ') AS examples, false AS {} \
             FROM duckdb_functions() \
             WHERE database_name = 'system' AND schema_name = 'main' \
               AND function_type IN ('scalar', 'aggregate', 'macro', 'table', 'table_macro') \
               AND NOT starts_with(function_name, '__'){filter} \
             ORDER BY function_name, signature",
            q(SEL)
        );
        let name = format!("{}_functions", ext.unwrap_or("all"));
        self.push_new("listing functions", name, select, SheetKind::Functions { parent }, &[], vec![])?;
        let s = self.shm();
        s.cols[0].key = true;
        if s.nrows == 0 {
            self.msg("no functions found");
        }
        Ok(())
    }

    pub(super) fn freq(&mut self, keys: bool) -> Res<()> {
        let s = self.sh();
        let kcols: Vec<Column> = if keys {
            s.vis().iter().filter(|&&i| s.cols[i].key).map(|&i| s.cols[i].clone()).collect()
        } else {
            vec![self.col()?]
        };
        if kcols.is_empty() {
            return Err("no key columns".into());
        }
        let aggs: Vec<(String, String)> = s
            .vis()
            .iter()
            .map(|&i| &s.cols[i])
            .filter(|c| !kcols.iter().any(|k| k.name == c.name))
            .flat_map(|c| c.aggs.iter().filter_map(move |a| agg_sql(a, &c.expr()).map(|e| (format!("{a}_{}", c.name), e))))
            .collect();
        let mut names: Vec<String> = kcols.iter().map(|c| c.name.clone()).chain(["count", "percent", "histogram"].map(String::from)).collect();
        names.extend(aggs.iter().map(|a| a.0.clone()));
        dedupe(&mut names);
        let k = kcols.len();
        let mut sel: Vec<String> = kcols.iter().zip(&names).map(|(c, n)| format!("{} AS {}", c.expr(), q(n))).collect();
        sel.push(format!("count(*) AS {}", q(&names[k])));
        sel.push(format!("CAST(round(100.0 * count(*) / sum(count(*)) OVER (), 2) AS DOUBLE) AS {}", q(&names[k + 1])));
        sel.push(format!("repeat({}, CAST(ceil(50.0 * count(*) / max(count(*)) OVER ()) AS INTEGER)) AS {}", lit(self.glyphs.hist), q(&names[k + 2])));
        sel.extend(aggs.iter().zip(&names[k + 3..]).map(|((_, e), n)| format!("{e} AS {}", q(n))));
        sel.push(format!("false AS {}", q(SEL)));
        let groups: Vec<String> = (1..=k).map(|i| i.to_string()).collect();
        let select = format!(
            "SELECT {} FROM {} GROUP BY {g} ORDER BY {} DESC, {g}",
            sel.join(", "),
            s.table.q(),
            q(&names[k]),
            g = groups.join(", ")
        );
        let label: Vec<&str> = kcols.iter().map(|c| c.name.as_str()).collect();
        let name = format!("{}_{}_freq", s.name, label.join("_"));
        let kind = SheetKind::Freq { src: s.table.clone(), src_cols: s.cols.clone(), keys: kcols.iter().map(|c| c.expr()).collect(), names: names[..k].to_vec(), parent: s.id };
        self.push_new("counting", name, select, kind, &[], self.sh().history.clone())
    }

    /// `copy`: make a table instead of a view where the result would be a view.
    pub(super) fn dive(&mut self, selected: bool, copy: bool) -> Res<()> {
        let s = self.sh();
        let (t, r) = (s.table.q(), s.cur_row);
        if s.nrows == 0 {
            return Err("no rows".into());
        }
        match &s.kind {
            SheetKind::Directory { path } => {
                let path = path.clone();
                self.dive_dir(&path, selected, copy)
            }
            SheetKind::Freq { src, src_cols, keys, names, .. } => {
                let fsel: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("{} AS __f{i}", q(n))).collect();
                let cond: Vec<String> = keys.iter().enumerate().map(|(i, e)| format!("{e} IS NOT DISTINCT FROM f.__f{i}")).collect();
                let which = self.rows_cond(selected);
                let select = format!(
                    "{} WHERE EXISTS (SELECT 1 FROM (SELECT {} FROM {t} WHERE {which}) f WHERE {}){}",
                    copy_select(&src.name),
                    fsel.join(", "),
                    cond.join(" AND "),
                    if copy { src.order() } else { "" }
                );
                let name = format!("{}_{}", s.name, if selected { "selected".into() } else { r.to_string() });
                let (cols, history, src) = (src_cols.clone(), s.history.clone(), src.clone());
                let kind = SheetKind::Data { source: None };
                if copy {
                    self.push_new("filtering", name, select, kind, &cols, history)
                } else {
                    // the view reads this frequency table too (its bins, or its selection)
                    let freq = s.table.clone();
                    self.push_view("filtering", name, select, kind, &cols, history, vec![src, freq])
                }
            }
            SheetKind::Functions { parent } => {
                let get = |c: &str| self.cursor_value(c);
                let (f, ty, signature) = (get("function")?, get("type")?, get("signature")?);
                let parent = *parent;
                self.sheets.pop();
                let p = self.sheets.iter().position(|s| s.id == parent).ok_or("the sheet the functions were opened from is closed")?;
                let s = self.sheets.remove(p);
                self.sheets.push(s);
                self.use_function(&f, &ty, !signature.ends_with("()"))
            }
            SheetKind::Extensions => {
                let which = self.rows_cond(selected);
                let sql = format!("SELECT name, repository FROM {t} WHERE {which} ORDER BY rowid");
                let picked: Vec<(String, String)> = {
                    let mut st = self.db.conn.prepare(&sql).map_err(err)?;
                    st.query_map([], |x| Ok((x.get(0)?, x.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
                };
                if picked.is_empty() {
                    return Err("no extensions selected".into());
                }
                let mut loaded = vec![];
                let mut failed = None;
                for (name, repo) in &picked {
                    match self.load_ext(name, Some(repo == "community")) {
                        Ok(()) => loaded.push(name.clone()),
                        Err(e) => {
                            failed = Some(format!("{name}: {e}")); // the reason is often on the next lines
                            break;
                        }
                    }
                }
                // Rebuild the list so the installed/loaded columns are current.
                self.sheets.pop();
                self.open_extensions(Some(r))?;
                match failed {
                    Some(e) => Err(e),
                    None => {
                        self.msg(format!("loaded extension {}", loaded.join(", ")));
                        Ok(())
                    }
                }
            }
            SheetKind::Catalog => {
                let get = |c: &str| self.cursor_value(c);
                let (db, schema, name) = (get("database")?, get("schema")?, get("name")?);
                let rel = format!("{}.{}.{}", q(&db), q(&schema), q(&name));
                self.open_rel(name.clone(), rel, RelKind::Data, self.sh().history.clone(), !copy)
            }
            SheetKind::Columns { parent } => {
                let i: usize = self.cursor_value("#")?.parse().map_err(err)?;
                let parent = *parent;
                let p = self.sheets.iter().position(|s| s.id == parent).ok_or("its sheet is closed")?;
                self.sheets.pop();
                let s = self.sheets.remove(p);
                self.sheets.push(s);
                // a hidden column is shown again (undoable), with the cursor on it
                if self.sh().cols.get(i).is_some_and(|c| c.hidden) {
                    self.change_cols(|s| s.cols[i].hidden = false);
                }
                let s = self.shm();
                let pos = s.vis().iter().position(|&j| j == i).ok_or("that column is gone")?;
                s.cur_col = pos;
                Ok(())
            }
            SheetKind::Sheets => {
                let id: u64 = self.cursor_value("id")?.parse().map_err(err)?;
                self.sheets.pop();
                let p = self.sheets.iter().position(|s| s.id == id).ok_or("that sheet is closed")?;
                let s = self.sheets.remove(p);
                self.sheets.push(s);
                Ok(())
            }
            SheetKind::Data { .. } | SheetKind::Meta if copy => self.open_cell(),
            SheetKind::Data { .. } | SheetKind::Meta => {
                // Values as JSON, not text: nested ones (structs, lists, JSON) can then be opened
                // with zEnter or expanded with (, and plain ones still display as themselves.
                let cols: Vec<Column> = s.vis().iter().map(|&i| s.cols[i].clone()).collect();
                if cols.is_empty() {
                    return Err("no visible column".into());
                }
                let names: Vec<String> = cols.iter().map(|c| lit(&c.name)).collect();
                let values: Vec<String> = cols.iter().map(|c| format!("to_json({})", c.expr())).collect();
                let row = s.table.row(r);
                let select = format!(
                    "SELECT unnest([{}]) AS \"column\", unnest([{}]) AS value, false AS {} FROM {row}",
                    names.join(", "),
                    values.join(", "),
                    q(SEL)
                );
                let name = format!("{}[{r}]", s.name);
                let history = s.history.clone();
                self.push_new("opening", name, select, SheetKind::Meta, &[], history)
            }
        }
    }

    pub(super) fn pivot(&mut self) -> Res<()> {
        let s = self.sh();
        let vis = s.vis();
        let keys: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| c.key).collect();
        let p = self.col()?;
        if keys.is_empty() || p.key {
            return Err("pivot needs key columns and the cursor on a non-key column".into());
        }
        let vals: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| !c.key && !c.aggs.is_empty() && c.name != p.name).collect();
        let mut inner: Vec<String> = keys.iter().map(|c| c.aliased()).collect();
        inner.push(p.aliased());
        inner.extend(vals.iter().map(|c| c.aliased()));
        let using: Vec<String> = if vals.is_empty() {
            vec!["count(*)".into()]
        } else {
            vals.iter().flat_map(|c| c.aggs.iter().filter_map(move |a| agg_sql(a, &q(&c.name)).map(|e| format!("{e} AS {}", q(&format!("{a}_{}", c.name)))))).collect()
        };
        let knames: Vec<String> = keys.iter().map(|c| q(&c.name)).collect();
        let select = format!(
            "SELECT *, false AS {} FROM (PIVOT (SELECT {} FROM {}) ON {} USING {} GROUP BY {k}) ORDER BY {k}",
            q(SEL),
            inner.join(", "),
            s.table.q(),
            q(&p.name),
            using.join(", "),
            k = knames.join(", ")
        );
        let name = format!("{}_pivot_{}", s.name, p.name);
        let kcols: Vec<Column> = keys.iter().map(|c| Column { src: Src::Base(c.name.clone()), cast: None, width: 0, aggs: vec![], ..(*c).clone() }).collect();
        self.push_new("pivoting", name, select, SheetKind::Data { source: None }, &kcols, self.sh().history.clone())
    }

    pub(super) fn melt(&mut self) -> Res<()> {
        let s = self.sh();
        let vis = s.vis();
        let keys: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| c.key).collect();
        let vals: Vec<&Column> = vis.iter().map(|&i| &s.cols[i]).filter(|c| !c.key).collect();
        if vals.is_empty() {
            return Err("no non-key columns to melt".into());
        }
        let mut names: Vec<String> = keys.iter().map(|c| c.name.clone()).chain(["Variable".into(), "Value".into()]).collect();
        dedupe(&mut names);
        let k = keys.len();
        let kpart: Vec<String> = keys.iter().zip(&names).map(|(c, n)| format!("{} AS {}, ", c.expr(), q(n))).collect();
        let parts: Vec<String> = vals
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "SELECT {}{} AS {}, CAST({} AS VARCHAR) AS {}, rowid AS __r, {i} AS __c FROM {}",
                    kpart.concat(),
                    lit(&c.name),
                    q(&names[k]),
                    c.expr(),
                    q(&names[k + 1]),
                    s.table.q()
                )
            })
            .collect();
        let select = format!("SELECT * EXCLUDE (__r, __c), false AS {} FROM ({}) ORDER BY __r, __c", q(SEL), parts.join(" UNION ALL "));
        let name = format!("{}_melted", s.name);
        let kcols: Vec<Column> = names[..k].iter().zip(&keys).map(|(n, c)| Column { key: true, ..Column::base(n, &c.ty) }).collect();
        self.push_new("melting", name, select, SheetKind::Data { source: None }, &kcols, self.sh().history.clone())
    }

    pub(super) fn join(&mut self) -> Res<()> {
        let s = self.sh();
        if !matches!(s.kind, SheetKind::Sheets) {
            return Err("join works on the sheets sheet (S): select sheets, then &".into());
        }
        let ids: Vec<u64> = {
            let sql = format!("SELECT id FROM {} WHERE {} ORDER BY rowid", s.table.q(), q(SEL));
            let mut st = self.db.conn.prepare(&sql).map_err(err)?;
            let ids: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
            ids.iter().filter_map(|i| i.parse().ok()).collect()
        };
        let sheets: Vec<&Sheet> = ids.iter().filter_map(|id| self.sheets.iter().find(|s| s.id == *id)).collect();
        if sheets.len() < 2 {
            return Err("select at least two sheets".into());
        }
        if let Some(v) = sheets.iter().find(|s| s.table.view) {
            return Err(format!("{} is a view: open it and press g\" to make a table copy first", v.name));
        }
        let kinds: Vec<String> = super::files::choices("join type").iter().map(|k| k.to_string()).collect();
        let how = kinds[self.pick("join type: ", &kinds).ok_or(CANCELLED)?].clone();
        let sheets: Vec<&Sheet> = ids.iter().filter_map(|id| self.sheets.iter().find(|s| s.id == *id)).collect();
        let subs: Vec<String> = sheets
            .iter()
            .map(|s| {
                let cols: Vec<String> = s.vis().iter().map(|&i| s.cols[i].aliased()).collect();
                format!("(SELECT {}, rowid AS __r FROM {})", cols.join(", "), s.table.q())
            })
            .collect();
        let vis_cols = |s: &Sheet| -> Vec<Column> { s.vis().iter().map(|&i| s.cols[i].clone()).collect() };
        let name = sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("+");
        let select = if how == "append" {
            let parts: Vec<String> = subs.iter().enumerate().map(|(i, sub)| format!("SELECT *, {i} AS __i FROM {sub}")).collect();
            format!("SELECT * EXCLUDE (__i, __r), false AS {} FROM ({}) ORDER BY __i, __r", q(SEL), parts.join(" UNION ALL BY NAME "))
        } else {
            let jt = match how.as_str() {
                "inner" => "JOIN",
                "outer" => "LEFT JOIN",
                "full" => "FULL JOIN",
                _ => return Err(format!("unknown join type {how}")),
            };
            let keys: Vec<Vec<Column>> = sheets.iter().map(|s| vis_cols(s).into_iter().filter(|c| c.key).collect()).collect();
            let nk = keys[0].len();
            if nk == 0 || keys.iter().any(|k| k.len() != nk) {
                return Err("every sheet needs the same number of key columns".into());
            }
            let mut names: Vec<String> = keys[0].iter().map(|c| c.name.clone()).collect();
            let mut sel: Vec<String> = (0..nk)
                .map(|j| {
                    let all: Vec<String> = (0..sheets.len()).map(|i| format!("s{i}.{}", q(&keys[i][j].name))).collect();
                    if how == "full" { format!("COALESCE({})", all.join(", ")) } else { all[0].clone() }
                })
                .collect();
            for (i, s) in sheets.iter().enumerate() {
                for c in vis_cols(s).into_iter().filter(|c| !c.key) {
                    sel.push(format!("s{i}.{}", q(&c.name)));
                    names.push(c.name);
                }
            }
            dedupe(&mut names);
            let sel: Vec<String> = sel.iter().zip(&names).map(|(e, n)| format!("{e} AS {}", q(n))).collect();
            let mut from = format!("{} s0", subs[0]);
            for (i, sub) in subs.iter().enumerate().skip(1) {
                let on: Vec<String> = (0..nk).map(|j| format!("s0.{} = s{i}.{}", q(&keys[0][j].name), q(&keys[i][j].name))).collect();
                from.push_str(&format!(" {jt} {sub} s{i} ON {}", on.join(" AND ")));
            }
            let order: Vec<String> = (0..sheets.len()).map(|i| format!("s{i}.__r NULLS LAST")).collect();
            format!("SELECT {}, false AS {} FROM {from} ORDER BY {}", sel.join(", "), q(SEL), order.join(", "))
        };
        let kcols: Vec<Column> = if how == "append" {
            vec![]
        } else {
            vis_cols(sheets[0]).into_iter().filter(|c| c.key).map(|c| Column { key: true, ..Column::base(&c.name, &c.ty) }).collect()
        };
        let mut history: Vec<String> = vec![];
        for stmt in sheets.iter().flat_map(|s| s.history.iter()) {
            if !history.contains(stmt) {
                history.push(stmt.clone());
            }
        }
        self.push_new("joining", name, select, SheetKind::Data { source: None }, &kcols, history)
    }
}

impl<B: Backend> App<B> {
    /// Uses function `f` on the current sheet, prefilling a prompt with it applied to the cursor
    /// column: a new column for a scalar function, a query for an aggregate or a table function.
    /// `args`: the function takes parameters.
    pub fn use_function(&mut self, f: &str, ty: &str, args: bool) -> Res<()> {
        let arg = if args { self.col().map(|c| c.expr()).unwrap_or_default() } else { String::new() };
        let t = self.t();
        match ty {
            "scalar" | "macro" => {
                let e = self.ask("new column = (SQL expression) ", &format!("{f}({arg})"))?;
                self.add_col_expr(e)
            }
            "aggregate" => {
                let sql = self.ask("SQL: ", &format!("SELECT {f}({arg}) FROM {t}"))?;
                self.run_sql(&sql)
            }
            // A table function returns rows. Given a column, it runs once per row of the sheet
            // (a lateral join): the sheet's columns, then the function's.
            _ if !arg.is_empty() => {
                // in the sheet's row order (a view has no rowid, and keeps its scan order)
                let order = if self.sh().table.view { "" } else { " ORDER BY s.rowid" };
                let sql = self.ask("SQL: ", &format!("SELECT * FROM {t} AS s, {f}({arg}){order}"))?;
                self.run_sql(&sql)
            }
            _ => {
                let sql = self.ask("SQL: ", &format!("FROM {f}()"))?;
                self.run_sql(&sql)
            }
        }
    }
}

impl<B: Backend> App<B> {
    /// `e` on the columns sheet: name, width, hidden and key are set on the sheet's column.
    pub(super) fn edit_column_attr(&mut self) -> Res<()> {
        let SheetKind::Columns { parent } = self.sh().kind else { return Err("not a columns sheet".into()) };
        let (_, field) = self.editable_col()?;
        if !["name", "width", "hidden", "key"].contains(&field.as_str()) {
            return Err(format!("{field} can't be changed here: edit name, width, hidden or key"));
        }
        let idx: usize = self.base_value("#")?.unwrap_or_default().parse().map_err(err)?;
        let old = self.base_value(&field)?.unwrap_or_default();
        let v = self.ask_value(&format!("{field}: "), &old)?.trim().to_string();
        let p = self.sheets.iter().position(|s| s.id == parent).ok_or("its sheet is closed")?;
        let flag = |v: &str| match v.to_lowercase().as_str() {
            "true" | "1" | "yes" | "y" => Ok(true),
            "false" | "0" | "no" | "n" => Ok(false),
            _ => Err(format!("{field} is true or false, not {v}")),
        };
        let s = &self.sheets[p];
        let c = s.cols.get(idx).ok_or("that column is gone")?;
        let mut new = c.clone();
        match field.as_str() {
            "name" if v.is_empty() => return Err("empty name".into()),
            "name" if s.cols.iter().enumerate().any(|(j, o)| j != idx && o.name.eq_ignore_ascii_case(&v)) => {
                return Err(format!("a column is already named {v}"));
            }
            "name" => new.name = v.clone(),
            "width" => new.width = v.parse::<u16>().map_err(|_| format!("not a width: {v}"))?.clamp(1, 1000),
            "hidden" => new.hidden = flag(&v)?,
            _ => new.key = flag(&v)?,
        }
        let shown = match field.as_str() {
            "name" => new.name.clone(),
            "width" => new.width.to_string(),
            "hidden" => new.hidden.to_string(),
            _ => new.key.to_string(),
        };
        // undoable on the sheet itself
        let s = &mut self.sheets[p];
        s.undo.push(Undo::Snap { table: s.table.clone(), cols: s.cols.clone(), nrows: s.nrows, sort: s.sort.clone(), history: s.history.clone() });
        if s.undo.len() > UNDO_LIMIT {
            s.undo.remove(0);
        }
        s.cols[idx] = new;
        s.order_keys();
        s.clamp();
        if field != "key" {
            // the columns sheet shows the new value
            return self.set_current_cell(Some(shown));
        }
        // Keys move to the front, so the column numbers of this list changed: rebuild it.
        let row = self.sh().cur_row;
        self.sheets.pop();
        let p = self.sheets.iter().position(|s| s.id == parent).ok_or("its sheet is closed")?;
        let s = self.sheets.remove(p);
        self.sheets.push(s);
        self.exec_on("columns-sheet")?;
        self.shm().cur_row = row;
        Ok(())
    }
}

impl<B: Backend> App<B> {
    /// Unfurl (zM): a new sheet with one row per item of the cursor column, the other
    /// columns repeated. A list or JSON array gives `<col>_item`; a JSON object or a struct gives
    /// `<col>_key` and `<col>_value`. Rows whose value is empty or not nested are left out.
    pub(super) fn unfurl(&mut self) -> Res<()> {
        let c = self.col()?;
        let s = self.sh();
        let (t, e) = (s.table.q(), c.expr());
        let name = format!("{}_{}_unfurled", s.name, c.name);
        let (mut cols, history) = (s.cols.clone(), s.history.clone());
        let item = format!("{}_item", c.name);
        let (key, value) = (format!("{}_key", c.name), format!("{}_value", c.name));
        let json = match c.kind() {
            Kind::List => None,
            Kind::Struct => Some(format!("to_json({e})")),
            Kind::Json => Some(e.clone()),
            _ => Some(format!("TRY_CAST({e} AS JSON)")),
        };
        let sel = q(SEL);
        let select = match &json {
            None => format!("SELECT * REPLACE (false AS {sel}), unnest({e}) AS {} FROM {t}", q(&item)),
            Some(j) => {
                // objects or arrays? (as found in the data; objects win when both are there)
                let sql = format!("SELECT bool_or(json_type({j}) = 'OBJECT'), bool_or(json_type({j}) = 'ARRAY') FROM {t}");
                let (objects, arrays): (Option<bool>, Option<bool>) = self.bg("checking", move |c| c.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?))))?;
                if objects == Some(true) {
                    // keys in document order: unnest in the select list keeps it
                    format!(
                        "SELECT * EXCLUDE (__j) REPLACE (false AS {sel}), json_extract(__j, '/' || replace(replace({k}, '~', '~0'), '/', '~1')) AS {v} \
                         FROM (SELECT *, {j} AS __j, unnest(json_keys({j})) AS {k} FROM {t} WHERE json_type({j}) = 'OBJECT')",
                        k = q(&key),
                        v = q(&value)
                    )
                } else if arrays == Some(true) {
                    format!("SELECT * REPLACE (false AS {sel}), unnest(json_extract({j}, '$[*]')) AS {} FROM {t} WHERE json_type({j}) = 'ARRAY'", q(&item))
                } else {
                    return Err("nothing to unfurl: this column holds no list, JSON array or object, or struct".into());
                }
            }
        };
        // the unfurled column itself is hidden; its items come right after it
        let at = cols.iter().position(|x| x.name == c.name).map_or(cols.len(), |i| i + 1);
        cols.iter_mut().filter(|x| x.name == c.name).for_each(|x| x.hidden = true);
        let mut new = vec![];
        for n in [&item, &key, &value] {
            new.push(Column::base(n, ""));
        }
        cols.splice(at..at, new);
        self.push_new("unfurling", name, select, SheetKind::Data { source: None }, &cols, history)
    }
}

impl<B: Backend> App<B> {
    /// On a frequency sheet, the bins matching `cond` (just selected or unselected) pass their
    /// selection on to the rows they count in the sheet they come from: selecting a bin selects
    /// its rows, unselecting it unselects them, rows of other bins keep their selection. Returns
    /// that sheet's name and selected count, None when this is not a frequency sheet.
    pub(super) fn select_bin_rows(&mut self, cond: &str) -> Res<Option<(String, u64)>> {
        let SheetKind::Freq { parent, keys, names, .. } = &self.sh().kind else { return Ok(None) };
        let (parent, keys, names) = (*parent, keys.clone(), names.clone());
        let Some(p) = self.sheets.iter().position(|s| s.id == parent) else { return Ok(None) };
        if self.sheets[p].table.view {
            return Err("the bins are selected, not their rows: the counted sheet is a view (g\" there makes a copy)".into());
        }
        let (freq, src, sel) = (self.t(), self.sheets[p].table.q(), q(SEL));
        let fcols: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("{} AS __f{i}", q(n))).collect();
        // the keys are expressions over the counted sheet's columns: unqualified, they name its table
        let on: Vec<String> = keys.iter().enumerate().map(|(i, e)| format!("{e} IS NOT DISTINCT FROM f.__f{i}")).collect();
        let stmt = format!(
            "UPDATE {src} SET {sel} = f.__s FROM (SELECT {}, {sel} AS __s FROM {freq} WHERE {cond}) f WHERE {} AND {sel} IS DISTINCT FROM f.__s;",
            fcols.join(", "),
            on.join(" AND ")
        );
        // The history gets the bins as values: the frequency table is not in that sheet's script.
        let types: Vec<String> = names.iter().map(|n| self.sh().cols.iter().find(|c| &c.name == n).map_or("VARCHAR".into(), |c| c.ty.clone())).collect();
        let row = names.iter().map(|n| format!("CAST({} AS VARCHAR)", q(n))).collect::<Vec<_>>().join(", ");
        let bins: Vec<String> = {
            let mut st = self.db.conn.prepare(&format!("SELECT {row}, {sel} FROM {freq} WHERE {cond}")).map_err(err)?;
            let mut rows = st.query([]).map_err(err)?;
            let mut out = vec![];
            while let Some(r) = rows.next().map_err(err)? {
                let mut v: Vec<String> = (0..names.len())
                    .map(|i| r.get::<_, Option<String>>(i).map(|x| x.map_or("NULL".into(), |x| format!("CAST({} AS {})", lit(&x), types[i]))))
                    .collect::<Result<_, _>>()
                    .map_err(err)?;
                v.push(r.get::<_, bool>(names.len()).map_err(err)?.to_string());
                out.push(format!("({})", v.join(", ")));
            }
            out
        };
        let fnames: Vec<String> = (0..names.len()).map(|i| format!("__f{i}")).collect();
        let logged = format!(
            "UPDATE {src} SET {sel} = f.__s FROM (VALUES {}) f({}, __s) WHERE {} AND {sel} IS DISTINCT FROM f.__s;",
            bins.join(", "),
            fnames.join(", "),
            on.join(" AND ")
        );
        self.bg_exec("selecting rows", stmt)?;
        self.data_gen += 1;
        let n = count_sel(&self.db.conn, &self.sheets[p].table.name).map_err(err)?;
        let s = &mut self.sheets[p];
        if !bins.is_empty() {
            s.history.push(logged);
        }
        s.nsel = n;
        s.cache = None;
        Ok(Some((s.name.clone(), n)))
    }
}
