//! Commands moving the cursor and searching.

use super::*;

impl<B: Backend> App<B> {
    /// Runs `cmd` if it is one of the moving and searching commands; false when it is not.
    pub(super) fn exec_move(&mut self, cmd: &str) -> Res<bool> {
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
            "regex-options" => self.regex_form()?,
            "go-col-regex" => {
                let re = self.ask(&format!("column name regex{}: ", self.re_opts.tag()), "")?;
                let re = self.re_opts.rust(&re, true)?;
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
                let re = self.ask(&format!("search regex{}: ", self.re_opts.tag()), "")?;
                let cols: Vec<Column> = if cmd.starts_with("search-all") {
                    self.sh().vis().iter().map(|&i| self.sh().cols[i].clone()).collect()
                } else {
                    vec![self.col()?]
                };
                let (p, o) = self.re_opts.sql(&re, true, "");
                let cond = cols.iter().map(|c| format!("regexp_matches(CAST({} AS VARCHAR), {p}, {o})", c.expr())).collect::<Vec<_>>();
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
            _ => return Ok(false),
        }
        Ok(true)
    }
}
