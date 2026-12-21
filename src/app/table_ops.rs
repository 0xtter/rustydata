//! Background queries, creating tables and views for sheets, undo snapshots.

use super::*;

impl<B: Backend> App<B> {
    /// Runs `f` on a worker connection while the screen shows progress; ^C interrupts it.
    pub(super) fn bg<T: Send + 'static>(&mut self, what: &str, f: impl FnOnce(&Connection) -> duckdb::Result<T> + Send + 'static) -> Res<T> {
        // One long-lived worker connection, so session settings (SET ...) made on it stay.
        let c = match self.worker.take() {
            Some(c) => c,
            None => {
                let c = self.db.conn.try_clone().map_err(err)?;
                c.set_query_progress_tracking(true).map_err(err)?;
                c
            }
        };
        let int = c.interrupt_handle();
        let prog = c.progress_handle();
        let job = std::thread::spawn(move || {
            let r = f(&c);
            (c, r)
        });
        let start = Instant::now();
        let mut cancelled = false;
        while !job.is_finished() {
            if start.elapsed() > Duration::from_millis(200) {
                let p = prog.query_progress();
                let pct = p.percentage().filter(|_| p.is_available()).map(|p| format!(" {p:.0}%")).unwrap_or_default();
                let what = if cancelled { "cancelling" } else { what };
                self.busy = Some(format!("{what}…{pct}  (^C to cancel)"));
                self.draw();
            }
            match (self.events)(Duration::from_millis(100)) {
                Ev::Event(Event::Key(k)) if keyname(&k).as_deref() == Some("^C") => {
                    int.interrupt();
                    cancelled = true;
                }
                Ev::End => std::thread::sleep(Duration::from_millis(2)),
                Ev::Event(e) => self.pending.push_back(e),
                Ev::Timeout => {}
            }
        }
        self.busy = None;
        match job.join() {
            Ok((c, r)) => {
                self.worker = Some(c);
                r.map_err(|e| if cancelled { "cancelled".into() } else { e.to_string() })
            }
            Err(_) => Err("worker panicked".into()),
        }
    }

    pub(super) fn bg_exec(&mut self, what: &str, sql: String) -> Res<()> {
        self.bg(what, move |c| c.execute_batch(&sql))
    }

    pub(super) fn bg_rowid(&mut self, what: &str, sql: String) -> Res<Option<u64>> {
        self.bg(what, move |c| {
            let mut s = c.prepare(&sql)?;
            let mut r = s.query([])?;
            Ok(match r.next()? {
                Some(row) => Some(row.get::<_, i64>(0)? as u64),
                None => None,
            })
        })
    }

    /// Also returns the statement, for the sheet's SQL history.
    pub(super) fn create(&mut self, what: &str, select: String) -> Res<(Rc<Table>, NewTable, String)> {
        let name = self.db.fresh_name();
        let (n, stmt) = (name.clone(), create_sql(&name, &select));
        let nt = self.bg(what, move |c| create_table(c, &n, &select))?;
        Ok((self.db.adopt(name), nt, stmt))
    }

    /// Records a statement that changed the current sheet.
    pub(super) fn log(&mut self, stmt: String) {
        self.shm().history.push(stmt);
    }

    /// Like `create`, for a view reading the `deps` tables.
    pub(super) fn create_view(&mut self, what: &str, select: String, deps: Vec<Rc<Table>>) -> Res<(Rc<Table>, NewTable, String)> {
        let name = self.db.fresh_name().replacen('t', "v", 1);
        let (n, stmt) = (name.clone(), view_sql(&name, &select));
        let nt = self.bg(what, move |c| crate::engine::create_view(c, &n, &select))?;
        Ok((self.db.adopt_view(name, deps), nt, stmt))
    }

    /// Creates a table and pushes it as a new sheet. `like` gives column settings to keep.
    pub(super) fn push_new(&mut self, what: &str, name: String, select: String, kind: SheetKind, like: &[Column], history: Vec<String>) -> Res<()> {
        let made = self.create(what, select)?;
        self.push_made(made, name, kind, like, history)
    }

    /// Pushes a new sheet that is a view of `select` (no copy of the data).
    pub(super) fn push_view(&mut self, what: &str, name: String, select: String, kind: SheetKind, like: &[Column], history: Vec<String>, deps: Vec<Rc<Table>>) -> Res<()> {
        let made = self.create_view(what, select, deps)?;
        self.push_made(made, name, kind, like, history)
    }

    pub(super) fn push_made(&mut self, made: (Rc<Table>, NewTable, String), name: String, kind: SheetKind, like: &[Column], mut history: Vec<String>) -> Res<()> {
        let (table, nt, stmt) = made;
        history.push(stmt);
        self.next_id += 1;
        let mut cols = sync_cols(like, &nt.schema);
        if let SheetKind::Freq { keys, .. } = &kind {
            cols.iter_mut().take(keys.len()).for_each(|c| c.key = true);
        }
        let nsel = count_sel(&self.db.conn, &table.name).map_err(err)?;
        self.sheets.push(Sheet {
            id: self.next_id,
            name,
            table,
            cols,
            nrows: nt.nrows,
            nsel,
            kind,
            cur_row: 0,
            cur_col: 0,
            top: 0,
            left: 0,
            sort: vec![],
            undo: vec![],
            history,
            multiline: false,
            seen_gen: self.data_gen,
            cache: None,
        });
        Ok(())
    }

    pub(super) fn snap(&self) -> Undo {
        let s = self.sh();
        Undo::Snap { table: s.table.clone(), cols: s.cols.clone(), nrows: s.nrows, sort: s.sort.clone(), history: s.history.clone() }
    }

    pub(super) fn push_undo(&mut self, u: Undo) {
        let s = self.shm();
        s.undo.push(u);
        if s.undo.len() > UNDO_LIMIT {
            s.undo.remove(0);
        }
        trim_undo(s);
    }

    /// Saves an undo step, then applies a change to the columns.
    pub(super) fn change_cols(&mut self, f: impl FnOnce(&mut Sheet)) {
        let u = self.snap();
        self.push_undo(u);
        let s = self.shm();
        f(s);
        s.order_keys();
        s.clamp();
    }

    /// Replaces the sheet's table with `select` over it (rows in the new display order).
    pub(super) fn replace_table(&mut self, what: &str, select: String) -> Res<()> {
        let (table, nt, stmt) = self.create(what, select)?;
        let u = self.snap();
        self.push_undo(u);
        self.log(stmt);
        let nsel = count_sel(&self.db.conn, &table.name).map_err(err)?;
        self.data_gen += 1;
        let s = self.shm();
        s.cols = sync_cols(&s.cols, &nt.schema);
        s.table = table;
        trim_undo(s);
        s.nrows = nt.nrows;
        s.nsel = nsel;
        s.cache = None;
        s.clamp();
        Ok(())
    }

    /// After an UPDATE of the current table.
    pub(super) fn changed(&mut self) -> Res<()> {
        self.data_gen += 1;
        let n = count_sel(&self.db.conn, &self.sh().table.name).map_err(err)?;
        let s = self.shm();
        s.nsel = n;
        s.cache = None;
        Ok(())
    }
}

/// Old tables kept for undo take disk space: past a total size the oldest steps go (always
/// keeping the last one). Run once the sheet is on its new table.
fn trim_undo(s: &mut Sheet) {
    while s.undo.len() > 1 && kept_rows(&s.undo, &s.table) > UNDO_ROWS {
        s.undo.remove(0);
    }
}

/// Rows of the tables undo steps keep besides the sheet's own one (each table counted once).
fn kept_rows(undo: &[Undo], current: &Rc<Table>) -> u64 {
    let mut seen: Vec<&Rc<Table>> = vec![];
    let mut rows = 0;
    for u in undo {
        if let Undo::Snap { table, nrows, .. } = u {
            if !Rc::ptr_eq(table, current) && !seen.iter().any(|t| Rc::ptr_eq(t, table)) {
                seen.push(table);
                rows += nrows;
            }
        }
    }
    rows
}
