//! Interval charts: the rows (or a column's sum, mean...) per interval of a date or number column,
//! one series per value of the split columns (the most frequent ones, the rest as "(other)").
//! Drawn as stacked bars, 100% bars or lines, with a cursor on one interval (←/→) whose values the
//! side panel lists (↑/↓ scrolls it when the series do not fit).

use super::*;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

/// Most intervals in a chart: a longer interval is asked for beyond.
const MAX: usize = 1000;
const OTHER: &str = "(other)";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Draw {
    Stacked,
    /// Each bar is 100%: the share of each series.
    Percent,
    Lines,
}

pub struct Intervals {
    title: String,
    /// What a value is: "rows", "sum amount".
    what: String,
    /// Count or sum: values add up, so totals and shares mean something.
    additive: bool,
    pub series: Vec<String>,
    /// Each interval's label (its start) and one value per series; NaN: no value (no row, with
    /// mean, min...).
    pub groups: Vec<(String, Vec<f64>)>,
    pub draw: Draw,
    /// The interval under the cursor, listed in the panel.
    pub cur: usize,
    /// The first series listed in the panel.
    pub scroll: usize,
}

/// Rounded steps for an axis from 0 to `hi`: (top, step), about 4 steps.
fn ticks(hi: f64) -> (f64, f64) {
    let raw = (hi / 4.0).max(f64::MIN_POSITIVE);
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(10.0 * mag);
    ((hi / step).ceil().max(1.0) * step, step)
}

fn fmt_val(v: f64) -> String {
    if v.is_nan() { "-".into() } else { fmt_num(v) }
}

impl<B: Backend> App<B> {
    /// The chart of `value` (None: the rows) per interval of `x`, one series per value of `split`.
    pub(super) fn intervals(&mut self, x: &Column, split: &[Column], value: Option<&Column>, t: &str) -> Res<Graph> {
        let o = self.graph_opts.clone();
        let agg = match (o.value.as_str(), value) {
            ("auto", Some(_)) => "sum",
            ("auto", None) => "count",
            (a, _) => a,
        };
        let y = match (agg, value) {
            ("count", _) => "count(*)".to_string(),
            (a, Some(_)) => agg_sql(a, "y").ok_or_else(|| format!("interval value: {a} is not an aggregator"))?,
            (a, None) => return Err(format!("interval value {a}: put the cursor on a numeric column")),
        };
        let what = match value {
            Some(v) if agg != "count" => format!("{agg} {}", v.name),
            _ => "rows".to_string(),
        };
        let additive = matches!(agg, "count" | "sum");
        let ye = value.map_or("NULL".to_string(), |v| format!("CAST({} AS DOUBLE)", v.expr()));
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
        let (d, b) = if is_date(x) {
            // "day" is "1 day"
            let iv = if interval.starts_with(|ch: char| ch.is_ascii_alphabetic()) { format!("1 {interval}") } else { interval.clone() };
            let iv = format!("CAST({} AS INTERVAL)", lit(&iv));
            (
                format!("d AS (SELECT time_bucket({iv}, CAST({e} AS TIMESTAMP)) AS k, {s} AS s, {ye} AS y FROM {t} WHERE {e} IS NOT NULL)"),
                format!("b AS (SELECT k, {} AS label FROM (SELECT unnest(range(lo, least(hi, lo + {MAX} * {iv}) + {iv}, {iv})) AS k FROM (SELECT min(k) AS lo, max(k) AS hi FROM d)))", day("k")),
            )
        } else {
            let w: f64 = interval.trim().parse().ok().filter(|w: &f64| *w > 0.0).ok_or_else(|| format!("interval: a number above 0 for {}, not {interval:?}", x.name))?;
            (
                format!("d AS (SELECT CAST(floor({v} / {w}) AS BIGINT) AS k, {s} AS s, {ye} AS y FROM {t} WHERE {e} IS NOT NULL)"),
                format!("b AS (SELECT k, {} AS label FROM (SELECT unnest(range(lo, least(hi, lo + {MAX}) + 1)) AS k FROM (SELECT min(k) AS lo, max(k) AS hi FROM d)))", num(&format!("k * {w}"))),
            )
        };
        let sql = format!(
            "WITH {d}, {b}, top AS (SELECT s FROM d GROUP BY s ORDER BY count(*) DESC, s LIMIT {series}), \
             n AS (SELECT k, CASE WHEN s IN (SELECT s FROM top) THEN s ELSE {other} END AS s, {y} AS n FROM d GROUP BY ALL) \
             SELECT label, n.s, CAST(n.n AS DOUBLE), (SELECT count(*) FROM b) > {MAX} FROM b LEFT JOIN n USING (k) ORDER BY b.k, n.s",
            series = o.series,
            other = lit(OTHER),
        );
        type Row = (String, Option<String>, Option<f64>, bool);
        let rows: Vec<Row> = self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())?;
        if rows.is_empty() {
            return Err(format!("{} has no values", x.name));
        }
        if rows[0].3 {
            return Err(format!("more than {MAX} intervals: set a longer interval (z.)"));
        }
        // series by total, the largest first, "(other)" last
        let mut series: Vec<(String, f64)> = vec![];
        for (_, s, n, _) in &rows {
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
        for (label, s, n, _) in rows {
            if groups.last().is_none_or(|g| g.0 != label) {
                groups.push((label, vec![none; series.len()]));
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
            "lines" => Draw::Lines,
            // a mean or a max does not stack
            _ if additive => Draw::Stacked,
            _ => Draw::Lines,
        };
        let by = if split.is_empty() { String::new() } else { format!(", by {}", split.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" ")) };
        let cumulative = if o.cumulative { "cumulative " } else { "" };
        let title = format!("{cumulative}{what} per {interval} of {}{by}", x.name);
        Ok(Graph::Intervals(Intervals { title, what, additive, series, groups, draw, cur: 0, scroll: 0 }))
    }

    /// The shortest round interval of `x` that gives at most as many bars as fit the width.
    fn round_interval(&mut self, x: &Column, t: &str) -> Res<String> {
        // the chart takes about three fifths of the width (the panel the rest), bars 2 columns
        let width = self.term.size().map_or(80, |s| s.width) as usize;
        let fit = ((width * 3 / 5).saturating_sub(6) / 2).clamp(5, 100) as f64;
        let v = number(x);
        let sql = format!("SELECT CAST(coalesce(max({v}) - min({v}), 0) AS DOUBLE) FROM {t}");
        let span: f64 = self.bg("plotting", move |c| c.query_row(&sql, [], |r| r.get(0)))?;
        let raw = span / fit;
        if is_date(x) && span == 0.0 {
            return Ok("1 day".into());
        }
        if is_date(x) {
            const UNITS: [(f64, &str); 14] = [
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
                (2629800.0, "1 month"),
                (7889400.0, "3 months"),
                (31557600.0, "1 year"),
            ];
            return Ok(match UNITS.iter().find(|u| u.0 >= raw) {
                Some(u) => u.1.to_string(),
                None => format!("{} years", (raw / 31557600.0).ceil()),
            });
        }
        let mag = 10f64.powf(raw.max(f64::MIN_POSITIVE).log10().floor());
        let nice = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|w| *w >= raw).unwrap_or(10.0 * mag);
        // whole numbers for an integer key
        Ok(if x.kind() == Kind::Int { nice.ceil().max(1.0) } else if span == 0.0 { 1.0 } else { nice }.to_string())
    }
}

impl Intervals {
    /// ←/→ (h/l, Home/End, PgUp/PgDn by 10) move the cursor, ↑/↓ (k/j) scroll the panel.
    pub fn key(&mut self, key: &str) {
        let last = self.groups.len().saturating_sub(1);
        match key {
            "Left" | "h" => self.cur = self.cur.saturating_sub(1),
            "Right" | "l" => self.cur = (self.cur + 1).min(last),
            "PgUp" => self.cur = self.cur.saturating_sub(10),
            "PgDn" => self.cur = (self.cur + 10).min(last),
            "Home" | "0" => self.cur = 0,
            "End" | "$" => self.cur = last,
            "Up" | "k" => self.scroll = self.scroll.saturating_sub(1),
            "Down" | "j" => self.scroll = (self.scroll + 1).min(self.series.len().saturating_sub(1)),
            _ => {}
        }
    }

    fn color(&self, i: usize) -> Color {
        if self.series[i] == OTHER { Color::DarkGray } else { COLORS[i % COLORS.len()] }
    }

    /// The values of interval `g` as drawn: shares in percent for 100% bars.
    fn values(&self, g: usize) -> Vec<f64> {
        let vals = &self.groups[g].1;
        if self.draw != Draw::Percent {
            return vals.clone();
        }
        let total: f64 = vals.iter().filter(|v| !v.is_nan()).sum();
        vals.iter().map(|v| if total > 0.0 && !v.is_nan() { v / total * 100.0 } else { 0.0 }).collect()
    }

    pub fn render(&self, f: &mut ratatui::Frame, area: Rect, ascii: bool) {
        let keys = if ascii { " <-/-> interval  up/down legend  q close " } else { " ←/→ interval  ↑/↓ legend  q close " };
        let block = ratatui::widgets::Block::bordered().title(format!(" {} ", self.title)).title_bottom(keys);
        let inner = block.inner(area);
        f.render_widget(block, area);
        if inner.width < 10 || inner.height < 4 || self.groups.is_empty() {
            return;
        }
        // the panel on the right when there is room: the cursor's interval, one line per series
        let names = self.series.iter().map(|s| s.chars().count()).max().unwrap_or(4) as u16;
        let pw = if inner.width >= 50 { (names + 16).clamp(22, inner.width * 2 / 5) } else { 0 };
        let chart = Rect { width: inner.width - pw, ..inner };
        match self.draw {
            Draw::Lines => self.lines(f, chart, ascii),
            _ => self.bars(f.buffer_mut(), chart, ascii),
        }
        if pw > 0 {
            self.panel(f.buffer_mut(), Rect { x: chart.right(), width: pw, ..inner }, ascii);
        }
    }

    fn bars(&self, buf: &mut Buffer, area: Rect, ascii: bool) {
        let dim = Style::new().fg(Color::DarkGray);
        let n = self.groups.len();
        let top_total = (0..n).map(|g| self.values(g).iter().filter(|v| !v.is_nan()).sum::<f64>()).fold(0.0, f64::max);
        let (top, step) = if self.draw == Draw::Percent { (100.0, 25.0) } else { ticks(top_total) };
        let tick_labels: Vec<(f64, String)> = (0..=((top / step).round() as usize)).map(|i| (i as f64 * step, fmt_num(i as f64 * step))).collect();
        let yw = tick_labels.iter().map(|l| l.1.chars().count()).max().unwrap_or(1) as u16 + 1;
        // two rows under the bars: the axis (ticks) and the labels
        let (h, w) = (area.height.saturating_sub(2), area.width.saturating_sub(yw + 1));
        if h < 2 || w < 2 {
            return;
        }
        let (x0, axis) = (area.x + yw, area.y + h);
        let step_x = (w as usize / n).clamp(1, 12) as u16;
        // a gap between bars when they are wide enough
        let bar = if step_x >= 3 { step_x - 1 } else { step_x };
        let shown = n.min((w / step_x) as usize);
        // the cursor in the middle when the bars do not all fit
        let off = self.cur.saturating_sub(shown / 2).min(n - shown);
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
        for g in off..off + shown {
            let x = x0 + (g - off) as u16 * step_x;
            let (mut cum, mut prev) = (0.0, 0u16);
            for (i, v) in self.values(g).iter().enumerate() {
                if v.is_nan() {
                    continue;
                }
                cum += v;
                // rounded on the running total, so the segments add up to the bar
                let r = row(cum);
                for y in prev..r {
                    for dx in 0..bar {
                        buf[(x + dx, axis - 1 - y)].set_symbol(sym).set_fg(self.color(i));
                    }
                }
                prev = prev.max(r);
            }
            if g == self.cur {
                // a line from the top of the bar to the top of the chart
                for y in prev..h {
                    buf[(x + bar / 2, axis - 1 - y)].set_symbol(if ascii { "|" } else { "│" }).set_style(Style::new().fg(Color::Gray));
                }
            }
        }
        // labels at regular bars, each with a tick, then the cursor's (highlighted), none overlapping
        let lw = self.groups.iter().map(|g| g.0.chars().count()).max().unwrap_or(1) as u16;
        let every = (lw + 2).div_ceil(step_x) as usize;
        let at = |g: usize| (x0 + (g - off) as u16 * step_x).min(area.right().saturating_sub(lw)).max(area.x);
        let cx = at(self.cur.clamp(off, off + shown - 1));
        let mut free = area.x;
        for g in (off..off + shown).filter(|g| g % every == 0) {
            let (x, len) = (at(g), self.groups[g].0.chars().count() as u16);
            buf[(x0 + (g - off) as u16 * step_x, axis)].set_symbol(if ascii { "+" } else { "┬" });
            let clear_of_cursor = x + len < cx || x > cx + lw;
            if x >= free && clear_of_cursor {
                buf.set_stringn(x, axis + 1, &self.groups[g].0, (area.right() - x) as usize, dim.fg(Color::Gray));
                free = x + len + 2;
            }
        }
        if (off..off + shown).contains(&self.cur) {
            let hl = Style::new().fg(Color::Black).bg(Color::Yellow);
            buf[(x0 + (self.cur - off) as u16 * step_x + bar / 2, axis)].set_symbol(if ascii { "^" } else { "▲" }).set_style(Style::new().fg(Color::Yellow));
            buf.set_stringn(cx, axis + 1, &self.groups[self.cur].0, (area.right() - cx) as usize, hl);
        }
    }

    fn lines(&self, f: &mut ratatui::Frame, area: Rect, ascii: bool) {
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
        let (lo, hi, step) = match self.draw {
            Draw::Percent => (0.0, 100.0, 25.0),
            _ if self.additive || lo >= 0.0 && lo < (hi - lo) => {
                let (top, step) = ticks(hi);
                (0.0, top, step)
            }
            _ if lo == hi => (lo - 1.0, hi + 1.0, 0.5),
            _ => (lo, hi, (hi - lo) / 4.0),
        };
        let cursor = [(self.cur as f64, lo), (self.cur as f64, hi)];
        let marker = if ascii { Marker::Dot } else { Marker::Braille };
        let mut sets: Vec<Dataset> = vec![Dataset::default().marker(marker).graph_type(GraphType::Line).style(Style::new().fg(Color::DarkGray)).data(&cursor)];
        for (i, p) in pts.iter().enumerate() {
            sets.push(Dataset::default().marker(marker).graph_type(GraphType::Line).style(Style::new().fg(self.color(i))).data(p));
        }
        // as many x labels as fit, evenly spread over the intervals
        let lw = self.groups.iter().map(|g| g.0.chars().count()).max().unwrap_or(1) as u16 + 2;
        let m = ((area.width / lw) as usize).clamp(2, n.max(2));
        let xl: Vec<String> = (0..m).map(|j| self.groups[(j * (n - 1)).div_ceil((m - 1).max(1)).min(n - 1)].0.clone()).collect();
        let yl: Vec<String> = (0..=((hi - lo) / step).round() as usize).map(|j| fmt_num(lo + step * j as f64)).collect();
        let chart = Chart::new(sets)
            .x_axis(Axis::default().bounds([0.0, (n as f64 - 1.0).max(1.0)]).labels(xl))
            .y_axis(Axis::default().bounds([lo, hi]).labels(yl))
            .legend_position(None);
        f.render_widget(chart, area);
    }

    /// The cursor's interval: its start, the total, then each series' value (and share).
    fn panel(&self, buf: &mut Buffer, area: Rect, ascii: bool) {
        for y in area.y..area.bottom() {
            buf[(area.x, y)].set_symbol(if ascii { "|" } else { "│" }).set_fg(Color::DarkGray);
        }
        let (x, w) = (area.x + 2, area.width.saturating_sub(3) as usize);
        let vals = &self.groups[self.cur].1;
        let total: f64 = vals.iter().filter(|v| !v.is_nan()).sum();
        let bold = Style::new().add_modifier(Modifier::BOLD);
        buf.set_stringn(x, area.y, &self.groups[self.cur].0, w, bold.fg(Color::Yellow));
        let dim = Style::new().fg(Color::DarkGray);
        if let Some(next) = self.groups.get(self.cur + 1) {
            buf.set_stringn(x, area.y + 1, format!("until {}", next.0), w, dim);
        }
        buf.set_stringn(x, area.y + 2, format!("interval {} of {}", self.cur + 1, self.groups.len()), w, dim);
        let head = if self.additive { format!("{}: {}", self.what, fmt_num(total)) } else { self.what.clone() };
        buf.set_stringn(x, area.y + 3, head, w, bold);
        let first = area.y + 5;
        let rows = area.bottom().saturating_sub(first) as usize;
        if rows == 0 {
            return;
        }
        let scroll = self.scroll.min(self.series.len().saturating_sub(rows));
        if scroll > 0 {
            buf.set_stringn(x, first - 1, format!("{} {scroll} more", if ascii { "^" } else { "↑" }), w, Style::new().fg(Color::DarkGray));
        }
        let more = self.series.len().saturating_sub(scroll + rows);
        // the last row says how many are below
        let fit = if more > 0 { rows - 1 } else { rows };
        let nums: Vec<String> = vals
            .iter()
            .map(|&v| {
                let share = if self.additive && total > 0.0 && !v.is_nan() { format!(" {:>3.0}%", v / total * 100.0) } else { String::new() };
                format!("{}{share}", fmt_val(v))
            })
            .collect();
        // the numbers get their width, the names the rest
        let vw = nums.iter().map(|n| n.chars().count()).max().unwrap_or(1).min(w / 2);
        for (r, i) in (scroll..self.series.len()).take(fit).enumerate() {
            let y = first + r as u16;
            let v = vals[i];
            buf.set_stringn(x, y, if ascii { "#" } else { "■" }, 1, Style::new().fg(self.color(i)));
            let name_w = w.saturating_sub(vw + 3);
            buf.set_stringn(x + 2, y, &self.series[i], name_w, if v == 0.0 || v.is_nan() { Style::new().fg(Color::DarkGray) } else { Style::new() });
            let nx = x + w as u16 - nums[i].chars().count().min(vw) as u16;
            buf.set_stringn(nx, y, &nums[i], vw, Style::new());
        }
        if more > 0 {
            let more = self.series.len() - scroll - fit;
            buf.set_stringn(x, first + fit as u16, format!("{} {more} more", if ascii { "v" } else { "↓" }), w, Style::new().fg(Color::DarkGray));
        }
    }
}
