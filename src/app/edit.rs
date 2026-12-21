//! Editing cells, rows and columns, selections, paste, JSON and struct expansion.

use super::*;

/// JSON pointer to an object key ("~" and "/" escaped).
pub(super) fn json_pointer(key: &str) -> String {
    format!("/{}", key.replace('~', "~0").replace('/', "~1"))
}

/// SQL literal for a typed-in value of a column of type `ty`; empty means NULL except for text.
pub(super) fn value_sql(v: &str, ty: &str) -> String {
    if v.is_empty() && ty != "VARCHAR" {
        "NULL".into()
    } else {
        format!("CAST({} AS {ty})", lit(v))
    }
}

impl<B: Backend> App<B> {
    /// Adds a column computed by `e`, after the cursor column.
    pub(super) fn add_col_expr(&mut self, typed: String) -> Res<()> {
        let t = self.t();
        // Columns can be named as they are shown (renamed, typed or computed ones too).
        let e = resolve_names(&self.sh().cols, &typed);
        let ty: String = self
            .db
            .conn
            .query_row(&format!("SELECT column_type FROM (DESCRIBE SELECT ({e}) FROM {t})"), [], |r| r.get(0))
            .map_err(err)?;
        // A column has one value per row. An aggregate (one value for the whole table) cannot be
        // selected next to a plain column: DuckDB asks for a GROUP BY.
        let probe = format!("SELECT ({e}), {} FROM (SELECT * FROM {t} LIMIT 1)", q(SEL));
        if let Err(x) = self.db.conn.prepare(&probe) {
            let x = x.to_string();
            if x.contains("GROUP BY") {
                return Err("this expression gives one value for all the rows (an aggregate): use z+, or X for a query".into());
            }
            return Err(x);
        }
        // Several values per row (unnest...) changes the number of rows on a sample: more, or
        // fewer when some lists are empty.
        let sample = self.sh().nrows.min(200) as i64;
        if sample > 0 {
            let sql = format!("SELECT count(*) FROM (SELECT ({e}) FROM (SELECT * FROM {t} LIMIT {sample}))");
            let got: i64 = self.db.conn.query_row(&sql, [], |r| r.get(0)).map_err(err)?;
            if got != sample {
                return self.unnest_into_sheet(&typed, &e);
            }
        }
        let at = self.ci().map(|i| i + 1).unwrap_or(self.sh().cols.len());
        let mut name = typed.clone();
        while self.sh().cols.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
            name.push('_');
        }
        let col = Column { name, src: Src::Expr(e), ty, ..Column::base("", "") };
        self.change_cols(|s| {
            let at = at.max(s.cols.iter().filter(|c| c.key).count());
            s.cols.insert(at, col);
            s.cur_col = s.vis().iter().position(|&j| j == at).unwrap_or(s.cur_col);
        });
        Ok(())
    }

    /// An expression giving several rows per row (unnest of a list, regexp_extract_all...):
    /// a new sheet with one row per value, next to the row's other columns.
    fn unnest_into_sheet(&mut self, typed: &str, e: &str) -> Res<()> {
        let s = self.sh();
        let mut name = typed.to_string();
        while s.cols.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
            name.push('_');
        }
        // In scan order: unnest keeps the order of the rows and of each row's values.
        let select = format!("SELECT * REPLACE (false AS {}), ({e}) AS {} FROM {}", q(SEL), q(&name), s.table.q());
        let (sheet, cols, history) = (format!("{}_unnested", s.name), s.cols.clone(), s.history.clone());
        self.push_new("unnesting", sheet, select, SheetKind::Data { source: None }, &cols, history)?;
        self.msg("one row per value of the expression: opened as a new sheet");
        Ok(())
    }

    /// The cursor column and its table column, if it can be edited.
    pub(super) fn editable_col(&self) -> Res<(Column, String)> {
        let c = self.col()?;
        match &c.src {
            Src::Base(b) => {
                let b = b.clone();
                Ok((c, b))
            }
            Src::Expr(_) => Err("computed columns cannot be edited".into()),
        }
    }

    /// Stored value of column `base` on the cursor row.
    pub(super) fn base_value(&self, base: &str) -> Res<Option<String>> {
        let s = self.sh();
        if s.cur_row >= s.nrows {
            return Err("no row".into());
        }
        let sql = format!("SELECT CAST({} AS VARCHAR) FROM {}", q(base), s.table.row(s.cur_row));
        self.db.conn.query_row(&sql, [], |x| x.get(0)).map_err(err)
    }

    /// Displayed value of the cursor cell (works on views too).
    pub(super) fn cell_value(&self) -> Res<Option<String>> {
        let s = self.sh();
        let c = self.col()?;
        let rows = fetch(&self.db.conn, &s.table.name, s.table.view, &[&c], s.cur_row, s.cur_row + 1).map_err(err)?;
        rows.into_iter().next().map(|r| r.cells.into_iter().next().flatten()).ok_or_else(|| "no row".to_string())
    }

    /// Sets the cursor cell (None: NULL), undoable.
    pub(super) fn set_current_cell(&mut self, v: Option<String>) -> Res<()> {
        let (c, base) = self.editable_col()?;
        let old = self.base_value(&base)?;
        let r = self.sh().cur_row;
        self.set_cell(r, &base, &c.ty, v)?;
        self.push_undo(Undo::Cell { row: r, base, ty: c.ty, old });
        Ok(())
    }

    /// Sets the cursor column of every selected row (None: NULL).
    pub(super) fn set_selected_cells(&mut self, v: Option<String>) -> Res<()> {
        let (c, base) = self.editable_col()?;
        if self.sh().nsel == 0 {
            return Err("no rows selected".into());
        }
        let val = v.map(|v| value_sql(&v, &c.ty)).unwrap_or_else(|| "NULL".into());
        let sql = format!(
            "SELECT * REPLACE (CASE WHEN {s} THEN {val} ELSE {b} END AS {b}) FROM {} ORDER BY rowid",
            self.t(),
            s = q(SEL),
            b = q(&base)
        );
        self.replace_table("editing", sql)
    }

    /// Moves to the next (or previous) row matching `cond`, wrapping around.
    pub(super) fn find(&mut self, cond: String, fwd: bool) -> Res<()> {
        let (t, r) = (self.t(), self.sh().cur_row);
        let order = if fwd { format!("(rowid <= {r}), rowid") } else { format!("(rowid >= {r}), rowid DESC") };
        let sql = format!("SELECT rowid FROM {t} WHERE {cond} ORDER BY {order} LIMIT 1");
        match self.bg_rowid("searching", sql)? {
            Some(r) => {
                self.shm().cur_row = r;
                Ok(())
            }
            None => Err("no match".into()),
        }
    }

    pub(super) fn select(&mut self, value: &str, cond: &str) -> Res<()> {
        let before = self.sh().nsel;
        let stmt = format!("UPDATE {} SET {} = {value} WHERE {cond};", self.t(), q(SEL));
        self.bg_exec("selecting", stmt.clone())?;
        self.log(stmt);
        self.changed()?;
        let n = self.sh().nsel;
        let d = n as i64 - before as i64;
        let mut m = format!("{} {} rows, {n} selected", if d >= 0 { "selected" } else { "unselected" }, d.abs());
        if let Some((sheet, rows)) = self.select_bin_rows(cond)? {
            m.push_str(&format!(" ({rows} rows selected in {sheet})"));
        }
        self.msg(m);
        Ok(())
    }

    pub(super) fn set_cell(&mut self, row: u64, base: &str, ty: &str, v: Option<String>) -> Res<()> {
        let val = match v {
            Some(v) => value_sql(&v, ty),
            None => "NULL".into(),
        };
        let stmt = format!("UPDATE {} SET {} = {val} WHERE rowid = {row};", self.t(), q(base));
        self.db.conn.execute_batch(&stmt).map_err(err)?;
        self.log(stmt);
        self.changed()
    }

    pub(super) fn yank(&mut self, cond: &str) -> Res<u64> {
        let select = format!("{} WHERE {cond} ORDER BY rowid", copy_select(&self.sh().table.name));
        let (t, nt, stmt) = self.create("copying", select)?;
        let mut h = self.sh().history.clone();
        h.push(stmt);
        self.clip = Some((t, h));
        Ok(nt.nrows)
    }

    /// Inserts the rows of `rows` (ordered by `order`) after or before the cursor row.
    pub(super) fn paste(&mut self, rows: &str, order: &str, after: bool) -> Res<()> {
        let (t, r) = (self.t(), self.sh().cur_row);
        let empty = self.sh().nrows == 0;
        let (a, b) = if after && !empty { ("<=", ">") } else { ("<", ">=") };
        let sql = format!(
            "SELECT * EXCLUDE (__k1, __k2) FROM (\
               SELECT *, 0 AS __k1, rowid AS __k2 FROM {t} WHERE rowid {a} {r} \
               UNION ALL BY NAME SELECT *, 1 AS __k1, {order} AS __k2 FROM {rows} \
               UNION ALL BY NAME SELECT *, 2 AS __k1, rowid AS __k2 FROM {t} WHERE rowid {b} {r}) \
             ORDER BY __k1, __k2"
        );
        let n = self.sh().nrows;
        self.replace_table("pasting", sql)?;
        let added = self.sh().nrows - n;
        if after && !empty {
            self.shm().cur_row += 1;
        }
        self.msg(format!("added {added} rows"));
        Ok(())
    }

    pub(super) fn expand(&mut self) -> Res<()> {
        let (i, c) = (self.ci()?, self.col()?);
        let (e, t) = (c.expr(), self.t());
        let new: Vec<Column> = match c.kind() {
            Kind::Struct => {
                let sql = format!("SELECT column_name, column_type FROM (DESCRIBE SELECT unnest({e}) FROM {t})");
                let fields: Vec<(String, String)> = self.bg("expanding", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())?;
                fields
                    .into_iter()
                    .map(|(f, ty)| Column { name: format!("{}.{f}", c.name), src: Src::Expr(format!("struct_extract({e}, {})", lit(&f))), ty, ..Column::base("", "") })
                    .collect()
            }
            Kind::List => {
                const MAX: i64 = 100;
                let sql = format!("SELECT coalesce(max(len({e})), 0), (SELECT column_type FROM (DESCRIBE SELECT ({e})[1] FROM {t})) FROM {t}");
                let (n, ty): (i64, String) = self.bg("expanding", move |c| c.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?))))?;
                if n > MAX {
                    self.msg(format!("expanding the first {MAX} of {n} items"));
                }
                (1..=n.min(MAX)).map(|k| Column { name: format!("{}[{k}]", c.name), src: Src::Expr(format!("({e})[{k}]")), ty: ty.clone(), ..Column::base("", "") }).collect()
            }
            // JSON, or text holding JSON: one column per object key, else per array position.
            Kind::Json | Kind::Str => {
                const MAX: usize = 200;
                let j = if c.kind() == Kind::Json { e.clone() } else { format!("TRY_CAST({e} AS JSON)") };
                // keys in order of first appearance
                let sql = format!(
                    "SELECT ks[i + 1] AS k FROM (SELECT json_keys({j}) AS ks, row_number() OVER () AS rn FROM {t} \
                     WHERE json_type({j}) = 'OBJECT'), unnest(range(len(ks))) AS u(i) \
                     GROUP BY k ORDER BY min(rn * 1000000 + i) LIMIT {}",
                    MAX + 1
                );
                let mut keys: Vec<String> = self.bg("expanding", move |c| c.prepare(&sql)?.query_map([], |r| r.get(0))?.collect())?;
                if keys.len() > MAX {
                    keys.truncate(MAX);
                    self.msg(format!("expanding the first {MAX} keys"));
                }
                let json_col = |name: String, path: String| Column { name, src: Src::Expr(format!("json_extract({j}, {})", lit(&path))), ty: "JSON".into(), ..Column::base("", "") };
                if !keys.is_empty() {
                    keys.into_iter().map(|k| json_col(format!("{}.{k}", c.name), json_pointer(&k))).collect()
                } else {
                    let sql = format!("SELECT CAST(coalesce(max(json_array_length({j})), 0) AS BIGINT) FROM {t} WHERE json_type({j}) = 'ARRAY'");
                    let n: i64 = self.bg("expanding", move |c| c.query_row(&sql, [], |r| r.get(0)))?;
                    if n == 0 {
                        return Err("only struct, list and JSON columns can be expanded".into());
                    }
                    if n > MAX as i64 {
                        self.msg(format!("expanding the first {MAX} of {n} items"));
                    }
                    (1..=n.min(MAX as i64)).map(|k| json_col(format!("{}[{k}]", c.name), format!("/{}", k - 1))).collect()
                }
            }
            _ => return Err("only struct, list and JSON columns can be expanded".into()),
        };
        self.change_cols(|s| {
            s.cols[i].hidden = true;
            let key = s.cols[i].key;
            for (k, mut col) in new.into_iter().enumerate() {
                col.key = key;
                s.cols.insert(i + 1 + k, col);
            }
        });
        Ok(())
    }

    /// zEnter: the cursor cell (JSON object or array, struct, list) as a sheet.
    /// An object gives key/value rows, an array one row per element; values stay JSON.
    pub(super) fn open_cell(&mut self) -> Res<()> {
        let c = self.col()?;
        let e = c.expr();
        let json = match c.kind() {
            Kind::Struct | Kind::List => format!("to_json({e})"),
            Kind::Json => e,
            _ => format!("TRY_CAST({e} AS JSON)"),
        };
        let s = self.sh();
        let raw = Column { name: "v".into(), src: Src::Expr(format!("CAST({json} AS VARCHAR)")), ty: "VARCHAR".into(), ..Column::base("", "") };
        let rows = fetch(&self.db.conn, &s.table.name, s.table.view, &[&raw], s.cur_row, s.cur_row + 1).map_err(err)?;
        let text = rows.into_iter().next().and_then(|r| r.cells.into_iter().next().flatten());
        let not_nested = || "this cell is not a JSON object or array, a struct or a list".to_string();
        let text = text.ok_or_else(not_nested)?;
        let json_type = |j: &str| -> Res<Option<String>> { self.db.conn.query_row(&format!("SELECT json_type({j})"), [], |r| r.get(0)).map_err(|_| not_nested()) };
        let mut j = format!("{}::JSON", lit(&text));
        let mut ty = json_type(&j)?;
        if ty.as_deref() == Some("VARCHAR") {
            // A JSON string whose text is JSON itself (a text column holding JSON): unwrap it once.
            let inner: Option<String> = self.db.conn.query_row(&format!("SELECT json_extract_string({j}, '$')"), [], |r| r.get(0)).map_err(err)?;
            if let Some(inner) = inner {
                let ij = format!("TRY_CAST({} AS JSON)", lit(&inner));
                if let Ok(t @ Some(_)) = json_type(&ij) {
                    (j, ty) = (ij, t);
                }
            }
        }
        let select = match ty.as_deref() {
            Some("OBJECT") => format!(
                // unnest in the select list keeps the keys in document order
                "SELECT k AS key, json_extract(j, '/' || replace(replace(k, '~', '~0'), '/', '~1')) AS value, false AS {} \
                 FROM (SELECT j, unnest(json_keys(j)) AS k FROM (SELECT {j} AS j))",
                q(SEL)
            ),
            Some("ARRAY") => format!("SELECT unnest(json_extract({j}, '$[*]')) AS value, false AS {}", q(SEL)),
            _ => return Err(not_nested()),
        };
        let name = format!("{}[{}].{}", s.name, s.cur_row, c.name);
        let history = s.history.clone();
        self.push_new("opening", name, select, SheetKind::Data { source: None }, &[], history)
    }
}

/// Rewrites SQL typed by the user so it can name columns as they are shown: the name of a
/// renamed, typed or computed column (quoted, or as a bare word that is not a function call or
/// a qualified name) becomes that column's expression. Strings are left alone; names of plain
/// table columns already work as they are.
pub fn resolve_names(cols: &[Column], sql: &str) -> String {
    let lookup = |name: &str| -> Option<String> {
        let c = cols.iter().find(|c| c.name.eq_ignore_ascii_case(name))?;
        let e = c.expr();
        (e != q(&c.name)).then(|| format!("({e})"))
    };
    let chars: Vec<char> = sql.chars().collect();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    // previous and next significant characters, to tell `f(`, `s.col` and `col.f` apart
    let prev_sig = |out: &str| out.trim_end().chars().last();
    let next_sig = |j: usize| chars[j..].iter().find(|c| !c.is_whitespace()).copied();
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // string literal, '' is an escaped quote
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i = (i + 1).min(chars.len());
            out.extend(&chars[start..i]);
        } else if c == '"' {
            let start = i;
            let mut name = String::new();
            i += 1;
            while i < chars.len() {
                if chars[i] == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        name.push('"');
                        i += 2;
                        continue;
                    }
                    break;
                }
                name.push(chars[i]);
                i += 1;
            }
            i = (i + 1).min(chars.len());
            let qualified = prev_sig(&out) == Some('.') || next_sig(i) == Some('.');
            match lookup(&name).filter(|_| !qualified) {
                Some(e) => out.push_str(&e),
                None => out.extend(&chars[start..i]),
            }
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let call_or_qualified = matches!(next_sig(i), Some('(') | Some('.')) || prev_sig(&out) == Some('.');
            match lookup(&word).filter(|_| !call_or_qualified) {
                Some(e) => out.push_str(&e),
                None => out.push_str(&word),
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

impl<B: Backend> App<B> {
    /// Freezes the cursor column: its values (as computed now: expression, type, ...) are stored
    /// in the table, so they are no longer computed on every screen and can be edited.
    /// `replace`: the column becomes its frozen values (z'); else a frozen copy is added after
    /// it (').
    pub(super) fn freeze_col(&mut self, replace: bool) -> Res<()> {
        let (i, c) = (self.ci()?, self.col()?);
        let s = self.sh();
        let (t, e, order) = (s.table.q(), c.expr(), s.table.order());
        // a name not used by a table column (and, for a copy, not shown by another column)
        let in_table = |n: &str| s.cols.iter().any(|x| matches!(&x.src, Src::Base(b) if b.eq_ignore_ascii_case(n)));
        let shown = |n: &str| s.cols.iter().any(|x| x.name.eq_ignore_ascii_case(n));
        // where the values go: a table column replaced in place, else a new table column
        let (store, in_place) = match (&c.src, replace) {
            (Src::Base(b), true) => (b.clone(), true),
            _ => {
                let mut n = if replace { c.name.clone() } else { format!("{}_frozen", c.name) };
                while in_table(&n) || (!replace && shown(&n)) {
                    n.push('_');
                }
                (n, false)
            }
        };
        let select = |v: &str| {
            if in_place {
                format!("SELECT * REPLACE ({v} AS {}) FROM {t}{order}", q(&store))
            } else {
                format!("SELECT *, {v} AS {} FROM {t}{order}", q(&store))
            }
        };
        // A value failing on some rows (decode...) leaves those cells empty rather than nothing frozen.
        let mut note = "";
        if let Err(first) = self.replace_table("freezing", select(&format!("({e})"))) {
            self.replace_table("freezing", select(&format!("TRY({e})"))).map_err(|_| first)?;
            note = " (cells whose value failed are empty)";
        }
        // place the frozen column, and keep how the column was shown
        let s = self.shm();
        let j = s.cols.iter().position(|x| x.src == Src::Base(store.clone())).ok_or("frozen column not found")?;
        let mut frozen = s.cols.remove(j);
        // its values are already converted: no type conversion on top
        frozen.cast = None;
        frozen.format = c.effective_format();
        frozen.width = c.width;
        frozen.key = c.key;
        frozen.name = if replace { c.name.clone() } else { store.clone() };
        // the column at `i` is still the original one (an in-place column was taken out above)
        if replace && !in_place {
            s.cols.remove(i);
        }
        let at = if replace { i } else { i + 1 };
        s.cols.insert(at.min(s.cols.len()), frozen);
        s.order_keys();
        let k = s.cols.iter().position(|x| x.src == Src::Base(store.clone())).unwrap_or(0);
        s.cur_col = s.vis().iter().position(|&x| x == k).unwrap_or(s.cur_col);
        s.clamp();
        self.msg(format!("{} frozen{note}", c.name));
        Ok(())
    }
}
