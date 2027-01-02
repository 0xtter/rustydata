//! Interval charts: the rows (or a column's sum, mean...) per interval of a date or number column,
//! one series per value of the split columns (the most frequent ones, the rest as "(other)"),
//! drawn as stacked, 100% or overlaid bars, or lines (`Body::Columns`; the frame and panel: `view.rs`).

use super::*;
use ratatui::buffer::Buffer;
use super::view::{ticks, CURSOR, DIM};

/// The round date intervals, in seconds.
const UNITS: [(f64, &str); 15] = [
    (1.0, "1 second"),
    (60.0, "1 minute"),
    (300.0, "5 minutes"),
    (900.0, "15 minutes"),
    (1800.0, "30 minutes"),
    (3600.0, "1 hour"),
    (7200.0, "2 hours"),
    (21600.0, "6 hours"),
    (43200.0, "12 hours"),
    (86400.0, "1 day"),
    (604800.0, "7 days"),
    (1209600.0, "14 days"),
    (2629800.0, "1 month"),
    (7889400.0, "3 months"),
    (31557600.0, "1 year"),
];
const YEAR: f64 = 31557600.0;

/// Most intervals in a chart: a longer interval is asked for beyond.
const MAX: usize = 1000;

impl<B: Backend> App<B> {
    /// The chart of `value` (None: the rows) per interval of `x`, one series per value of `split`.
    pub(super) fn intervals(&mut self, x: &Column, split: &[Column], value: Option<&Column>, t: &str) -> Res<Graph> {
        let o = self.graph_opts.clone();
        let agg = match (o.value.as_str(), value) {
            // a number adds up; other values are counted once each
            ("auto", Some(v)) if v.kind().numeric() => "sum",
            ("auto", Some(_)) => "count distinct",
            ("auto", None) => "count",
            (a, _) => a,
        };
        let y = match (agg, value) {
            ("count", _) => "count(*)".to_string(),
            ("count distinct", Some(_)) => "count(DISTINCT y)".to_string(),
            (a, Some(_)) => agg_sql(a, "y").ok_or_else(|| format!("interval value: {a} is not an aggregator"))?,
            (a, None) => return Err(format!("interval value {a}: put the cursor on a column to count or add up")),
        };
        let what = match value {
            Some(v) if agg == "count distinct" => format!("distinct {}", v.name),
            Some(v) if agg != "count" => format!("{agg} {}", v.name),
            _ => "rows".to_string(),
        };
        let additive = matches!(agg, "count" | "sum");
        // distinct values of any type; the other aggregates on numbers
        let ye = match value {
            Some(v) if agg == "count distinct" => v.expr(),
            Some(v) => format!("CAST({} AS DOUBLE)", v.expr()),
            None => "NULL".to_string(),
        };
        // no split: one series, named after the value
        let s = if split.is_empty() { lit(&what) } else { cat_expr(split) };
        let interval = match o.interval.clone() {
            Some(iv) => iv,
            None => self.round_interval(x, t)?,
        };
        let (v, e) = (number(x), x.expr());
        let day = |ts: &str| format!("CASE WHEN bool_and({ts} = date_trunc('day', {ts})) OVER () THEN strftime({ts}, '%Y-%m-%d') ELSE strftime({ts}, '%Y-%m-%d %H:%M') END");
        let num = |a: &str| format!("CASE WHEN {a} = round({a}) THEN CAST(CAST({a} AS BIGINT) AS VARCHAR) ELSE CAST(round({a}, 2) AS VARCHAR) END");
        // d: each row's interval k, series s and value y; b: every interval k and its label
        // kx: the interval of a row, also the condition of an interval's rows (Enter)
        let (d, b, kx, kt) = if is_date(x) {
            // "day" is "1 day"
            let iv = if interval.starts_with(|ch: char| ch.is_ascii_alphabetic()) { format!("1 {interval}") } else { interval.clone() };
            let iv = format!("CAST({} AS INTERVAL)", lit(&iv));
            let kx = format!("time_bucket({iv}, CAST({e} AS TIMESTAMP))");
            (
                format!("d AS (SELECT {kx} AS k, {s} AS s, {ye} AS y FROM {t} WHERE {e} IS NOT NULL)"),
                format!("b AS (SELECT k, {} AS label FROM (SELECT unnest(range(lo, least(hi, lo + {MAX} * {iv}) + {iv}, {iv})) AS k FROM (SELECT min(k) AS lo, max(k) AS hi FROM d)))", day("k")),
                kx,
                "TIMESTAMP",
            )
        } else {
            let w: f64 = interval.trim().parse().ok().filter(|w: &f64| *w > 0.0).ok_or_else(|| format!("interval: a number above 0 for {}, not {interval:?}", x.name))?;
            let kx = format!("CAST(floor({v} / {w}) AS BIGINT)");
            (
                format!("d AS (SELECT {kx} AS k, {s} AS s, {ye} AS y FROM {t} WHERE {e} IS NOT NULL)"),
                format!("b AS (SELECT k, {} AS label FROM (SELECT unnest(range(lo, least(hi, lo + {MAX}) + 1)) AS k FROM (SELECT min(k) AS lo, max(k) AS hi FROM d)))", num(&format!("k * {w}"))),
                kx,
                "BIGINT",
            )
        };
        let sql = format!(
            "WITH {d}, {b}, top AS (SELECT s FROM d GROUP BY s ORDER BY count(*) DESC, s LIMIT {series}), \
             n AS (SELECT k, CASE WHEN s IN (SELECT s FROM top) THEN s ELSE {other} END AS s, {y} AS n FROM d GROUP BY ALL) \
             SELECT label, n.s, CAST(n.n AS DOUBLE), (SELECT count(*) FROM b) > {MAX}, CAST(b.k AS VARCHAR) FROM b LEFT JOIN n USING (k) ORDER BY b.k, n.s",
            series = o.series,
            other = lit(OTHER),
        );
        type Row = (String, Option<String>, Option<f64>, bool, String);
        let rows: Vec<Row> = self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect())?;
        if rows.is_empty() {
            return Err(format!("{} has no values", x.name));
        }
        if rows[0].3 {
            return Err(format!("more than {MAX} intervals: set a longer interval (z.)"));
        }
        // series by total, the largest first, "(other)" last
        let mut series: Vec<(String, f64)> = vec![];
        for (_, s, n, _, _) in &rows {
            if let Some(s) = s {
                let n = n.unwrap_or(0.0);
                match series.iter_mut().find(|e| &e.0 == s) {
                    Some(e) => e.1 += n,
                    None => series.push((s.clone(), n)),
                }
            }
        }
        series.sort_by(|a, b| (a.0 == OTHER).cmp(&(b.0 == OTHER)).then(b.1.total_cmp(&a.1)).then(a.0.cmp(&b.0)));
        let series: Vec<String> = series.into_iter().map(|e| e.0).collect();
        let none = if additive { 0.0 } else { f64::NAN };
        let mut groups: Vec<(String, Vec<f64>)> = vec![];
        let mut conds = vec![];
        for (label, s, n, _, k) in rows {
            if groups.last().is_none_or(|g| g.0 != label) {
                groups.push((label, vec![none; series.len()]));
                conds.push(format!("{kx} = CAST({} AS {kt})", lit(&k)));
            }
            if let Some(i) = s.and_then(|s| series.iter().position(|e| *e == s)) {
                groups.last_mut().unwrap().1[i] = n.unwrap_or(none);
            }
        }
        if o.cumulative {
            let mut acc = vec![0.0; series.len()];
            for g in &mut groups {
                for (a, v) in acc.iter_mut().zip(g.1.iter_mut()) {
                    if !v.is_nan() {
                        *a += *v;
                    }
                    *v = *a;
                }
            }
        }
        let draw = match o.draw.as_str() {
            "stacked bars" => Draw::Stacked,
            "100% bars" => Draw::Percent,
            "overlaid bars" => Draw::Overlaid,
            "lines" => Draw::Lines,
            // a mean or a max does not stack
            _ if additive => Draw::Stacked,
            _ => Draw::Lines,
        };
        let by = if split.is_empty() { String::new() } else { format!(", by {}", split.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" ")) };
        let cumulative = if o.cumulative { "cumulative " } else { "" };
        let title = format!("{cumulative}{what} per {interval} of {}{by}", x.name);
        let drill = Some((conds, (!split.is_empty()).then_some(s)));
        Ok(Graph { what, additive, ranges: true, interval: Some(interval), drill, ..Graph::new(title, series, groups, Body::Columns(draw)) })
    }

    /// `+` / `-` on an interval chart: the next shorter / longer round interval, drawn again with
    /// the cursor on the same date and the same series picked.
    pub(crate) fn zoom(&mut self, finer: bool) -> Res<()> {
        let Some(g) = &self.graph else { return Ok(()) };
        let Some(iv) = g.interval.clone() else { return Err("+ and - zoom interval charts".into()) };
        let (at, sel) = (g.groups[g.cur].0.clone(), g.sel.map(|s| g.series[s].clone()));
        let next = if let Ok(w) = iv.trim().parse::<f64>() {
            // 1, 2, 5 times a power of ten
            let nice = |k: i32| [1.0, 2.0, 5.0][k.rem_euclid(3) as usize] * 10f64.powi(k.div_euclid(3));
            let mut k = w.log10().floor() as i32 * 3;
            while nice(k + 1) <= w * 1.0001 {
                k += 1;
            }
            let v = if !finer { nice(k + 1) } else if nice(k) < w * 0.9999 { nice(k) } else { nice(k - 1) };
            ((v * 1e9).round() / 1e9).to_string()
        } else {
            let one = if iv.starts_with(|c: char| c.is_ascii_alphabetic()) { format!("1 {iv}") } else { iv.clone() };
            let sql = format!("SELECT CAST(epoch(CAST({} AS INTERVAL)) AS DOUBLE)", lit(&one));
            let secs: f64 = self.db.conn.query_row(&sql, [], |r| r.get(0)).map_err(err)?;
            // a month counts 30 days: some room in the comparisons
            let found = if finer { UNITS.iter().rev().find(|u| u.0 < secs * 0.95) } else { UNITS.iter().find(|u| u.0 > secs * 1.05) };
            match found {
                Some(u) => u.1.to_string(),
                None if finer => return Err(format!("{iv} is the shortest interval")),
                None => format!("{} years", ((secs / YEAR).round() * 2.0).max(2.0)),
            }
        };
        let old = self.graph_opts.interval.replace(next.clone());
        let r = self.plot(false);
        self.graph_opts.interval = old;
        r?;
        // the interval that holds the old one's start (dates with a time compare as such)
        let pos = |s: &str| if s.len() == 10 { format!("{s} 00:00") } else { s.to_string() };
        let before = |l: &str| match (l.parse::<f64>(), at.parse::<f64>()) {
            (Ok(a), Ok(b)) => a <= b,
            _ => pos(l) <= pos(&at),
        };
        if let Some(g) = &mut self.graph {
            g.cur = g.groups.iter().rposition(|x| before(&x.0)).unwrap_or(0);
            g.sel = sel.and_then(|s| g.series.iter().position(|x| *x == s));
        }
        self.msg(format!("interval: {next}"));
        Ok(())
    }

    /// The shortest round interval of `x` that gives at most as many bars as fit the width.
    fn round_interval(&mut self, x: &Column, t: &str) -> Res<String> {
        // the chart takes about three fifths of the width (the panel the rest), bars 3 columns apart
        let width = self.term.size().map_or(80, |s| s.width) as usize;
        let fit = ((width * 3 / 5).saturating_sub(6) / 3).clamp(5, 100) as f64;
        let v = number(x);
        let sql = format!("SELECT CAST(coalesce(max({v}) - min({v}), 0) AS DOUBLE) FROM {t}");
        let span: f64 = self.bg("plotting", move |c| c.query_row(&sql, [], |r| r.get(0)))?;
        let raw = span / fit;
        if is_date(x) && span == 0.0 {
            return Ok("1 day".into());
        }
        if is_date(x) {
            return Ok(match UNITS.iter().find(|u| u.0 >= raw) {
                Some(u) => u.1.to_string(),
                None => format!("{} years", (raw / YEAR).ceil()),
            });
        }
        let mag = 10f64.powf(raw.max(f64::MIN_POSITIVE).log10().floor());
        let nice = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|w| *w >= raw).unwrap_or(10.0 * mag);
        // whole numbers for an integer key
        Ok(if x.kind() == Kind::Int { nice.ceil().max(1.0) } else if span == 0.0 { 1.0 } else { nice }.to_string())
    }
}

impl Graph {
    fn values(&self, g: usize) -> Vec<f64> {
        let vals = &self.groups[g].1;
        if !matches!(self.body, Body::Columns(Draw::Percent)) {
            return vals.clone();
        }
        let total: f64 = vals.iter().filter(|v| !v.is_nan()).sum();
        vals.iter().map(|v| if total > 0.0 && !v.is_nan() { v / total * 100.0 } else { 0.0 }).collect()
    }

    /// Vertical bars, the series stacked, over a grid; a line and a highlighted label at the cursor.
    pub(super) fn columns(&self, draw: Draw, buf: &mut Buffer, area: Rect, ascii: bool) {
        let dim = DIM;
        let n = self.groups.len();
        // the highest bar: a total, or overlaid the largest value
        let height = |vs: Vec<f64>| if draw == Draw::Overlaid { vs.into_iter().filter(|v| !v.is_nan()).fold(0.0, f64::max) } else { vs.into_iter().filter(|v| !v.is_nan()).sum() };
        let top_total = (0..n).map(|g| height(self.values(g))).fold(0.0, f64::max);
        let (top, step) = if draw == Draw::Percent { (100.0, 25.0) } else { ticks(top_total) };
        let tick_labels: Vec<(f64, String)> = (0..=((top / step).round() as usize)).map(|i| (i as f64 * step, fmt_num(i as f64 * step))).collect();
        let yw = tick_labels.iter().map(|l| l.1.chars().count()).max().unwrap_or(1) as u16 + 1;
        // two rows under the bars: the axis (ticks) and the labels
        let (h, w) = (area.height.saturating_sub(2), area.width.saturating_sub(yw + 1));
        if h < 2 || w < 2 {
            return;
        }
        let (x0, axis) = (area.x + yw, area.y + h);
        let shown = n.min(w as usize);
        // the cursor in the middle when the bars do not all fit
        let off = self.cur.saturating_sub(shown / 2).min(n - shown);
        // the bars spread over the width, a whole number of columns apart (at most 12) so every gap
        // is the same, all as wide, with a gap from 3
        let sp = (w as usize / shown).clamp(1, 12) as u16;
        let left = |g: usize| x0 + (g - off) as u16 * sp;
        let width = if sp >= 3 { sp - 1 } else { sp };
        let bar = |_: usize| width;
        let row = |v: f64| ((v / top * h as f64).round() as u16).min(h);
        // the grid: a dotted line and a label at each step
        for (v, label) in &tick_labels {
            let y = axis - row(*v);
            if *v > 0.0 {
                for x in x0..x0 + w {
                    buf[(x, y)].set_symbol(if ascii { "." } else { "┈" }).set_style(dim);
                }
            }
            buf.set_stringn(area.x + yw - 1 - label.chars().count() as u16, y, label, yw as usize, Style::new());
        }
        for x in x0..x0 + w {
            buf[(x, axis)].set_symbol(if ascii { "-" } else { "─" });
        }
        let sym = if ascii { "#" } else { "█" };
        let half = |v: f64| ((v / top * h as f64 * 2.0).round() as usize).min(2 * h as usize);
        for g in off..off + shown {
            let (x, bar) = (left(g), bar(g));
            // a color per half line from the bottom, rounded on the running total so the
            // segments add up to the bar
            let (mut cum, mut fill, vals) = (0.0, vec![], self.values(g));
            let mut others: Vec<usize> = (0..vals.len()).filter(|&i| Some(i) != self.sel).collect();
            if draw == Draw::Overlaid {
                // each from 0: the smaller ones first, in front of the larger ones
                others.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
            }
            // the picked series at the bottom, so its heights read from 0
            for i in self.sel.into_iter().chain(others) {
                let v = vals[i];
                if !v.is_nan() {
                    cum = if draw == Draw::Overlaid { v } else { cum + v };
                    fill.resize(half(cum).max(fill.len()), self.color(i));
                }
            }
            // a line holds two halves: ▄ in the lower one's color over the upper one's
            for (y, pair) in fill.chunks(2).enumerate() {
                for dx in 0..bar {
                    let c = &mut buf[(x + dx, axis - 1 - y as u16)];
                    match pair {
                        [lo, hi] if lo == hi || ascii => c.set_symbol(sym).set_fg(*lo),
                        [lo, hi] => c.set_symbol("▄").set_fg(*lo).set_bg(*hi),
                        _ => c.set_symbol(if ascii { sym } else { "▄" }).set_fg(pair[0]),
                    };
                }
            }
            let prev = fill.len().div_ceil(2) as u16;
            if g == self.cur {
                // a line from the top of the bar to the top of the chart
                for y in prev..h {
                    buf[(x + bar / 2, axis - 1 - y)].set_symbol(if ascii { "|" } else { "│" }).set_style(Style::new().fg(Color::Gray));
                }
            }
        }
        // labels at regular bars, each with a tick, then the cursor's (highlighted), none overlapping
        let lw = self.groups.iter().map(|g| g.0.chars().count()).max().unwrap_or(1) as u16;
        let every = (lw + 2).div_ceil(sp).max(1) as usize;
        let at = |g: usize| left(g).min(area.right().saturating_sub(lw)).max(area.x);
        let cx = at(self.cur.clamp(off, off + shown - 1));
        let mut free = area.x;
        for g in (off..off + shown).filter(|g| g % every == 0) {
            let (x, len) = (at(g), self.groups[g].0.chars().count() as u16);
            buf[(left(g), axis)].set_symbol(if ascii { "+" } else { "┬" });
            let clear_of_cursor = x + len < cx || x > cx + lw;
            if x >= free && clear_of_cursor {
                buf.set_stringn(x, axis + 1, &self.groups[g].0, (area.right() - x) as usize, dim.fg(Color::Gray));
                free = x + len + 2;
            }
        }
        if (off..off + shown).contains(&self.cur) {
            let hl = CURSOR;
            buf[(left(self.cur) + bar(self.cur) / 2, axis)].set_symbol(if ascii { "^" } else { "▲" }).set_style(Style::new().fg(Color::Yellow));
            buf.set_stringn(cx, axis + 1, &self.groups[self.cur].0, (area.right() - cx) as usize, hl);
        }
    }

    /// One line per series over the intervals, a vertical line at the cursor.
    pub(super) fn column_lines(&self, f: &mut ratatui::Frame, area: Rect, ascii: bool) {
        let n = self.groups.len();
        let pts: Vec<Vec<(f64, f64)>> = (0..self.series.len())
            .map(|i| (0..n).filter_map(|g| Some(self.values(g)[i]).filter(|v| !v.is_nan()).map(|v| (g as f64, v))).collect())
            .collect();
        let all = pts.iter().flatten().map(|p| p.1);
        let (lo, hi) = all.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        if lo > hi {
            return;
        }
        // from 0 for counts and sums, else around the values
        let (lo, hi, step) = if self.additive || lo >= 0.0 && lo < (hi - lo) {
            let (top, step) = ticks(hi);
            (0.0, top, step)
        } else if lo == hi {
            (lo - 1.0, hi + 1.0, 0.5)
        } else {
            (lo, hi, (hi - lo) / 4.0)
        };
        let cursor = [(self.cur as f64, lo), (self.cur as f64, hi)];
        let marker = if ascii { Marker::Dot } else { Marker::Braille };
        let mut sets: Vec<Dataset> = vec![Dataset::default().marker(marker).graph_type(GraphType::Line).style(Style::new().fg(Color::DarkGray)).data(&cursor)];
        for i in self.order() {
            sets.push(Dataset::default().marker(marker).graph_type(GraphType::Line).style(Style::new().fg(self.color(i))).data(&pts[i]));
        }
        // as many x labels as fit, evenly spread over the intervals
        let lw = self.groups.iter().map(|g| g.0.chars().count()).max().unwrap_or(1) as u16 + 2;
        let m = ((area.width / (lw + 3)) as usize).clamp(2, n.max(2));
        let xl: Vec<String> = (0..m).map(|j| self.groups[(j * (n - 1)).div_ceil((m - 1).max(1)).min(n - 1)].0.clone()).collect();
        let yl: Vec<String> = (0..=((hi - lo) / step).round() as usize).map(|j| fmt_num(lo + step * j as f64)).collect();
        let chart = Chart::new(sets)
            .x_axis(Axis::default().bounds([0.0, (n as f64 - 1.0).max(1.0)]).labels(xl))
            .y_axis(Axis::default().bounds([lo, hi]).labels(yl))
            .legend_position(None);
        f.render_widget(chart, area);
    }
}
