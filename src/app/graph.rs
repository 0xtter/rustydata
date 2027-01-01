//! Graphs (`.` and `g.`): the cursor column, or every numeric column, against the key columns.
//! No key: the column's distribution. A number or date key: points, one series per value of the
//! other keys. Only other keys: bars of each column's aggregator per value. The data is fetched
//! once, by DuckDB (bins, groups, a sample of the points), then drawn with ratatui's widgets.
//! A text column against a number or date key: stacked bars, one color per value, per interval.
//! `z.` changes the settings (chart type, bins, bars, series, points, lines, interval) for the session.

use super::*;
use ratatui::layout::Direction;
use ratatui::symbols::Marker;
use ratatui::text::Line;
use ratatui::widgets::{Axis, Bar, BarChart, BarGroup, Chart, Dataset, GraphType, LegendPosition};

/// Most bins of a distribution when they fit the height (`auto`).
const BINS: usize = 20;
const COLORS: [Color; 8] = [Color::Cyan, Color::Yellow, Color::Magenta, Color::Green, Color::Red, Color::Blue, Color::LightCyan, Color::LightYellow];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ChartKind {
    /// Chosen from the key columns (see the module doc).
    Auto,
    Distribution,
    /// Bars by the value of every key column, numbers and dates too.
    Bars,
    Points,
    /// Vertical bars over the key (in intervals), stacked by the values of the cursor column.
    Stacked,
}

/// The graph settings (`z.`), used by `.` and `g.` for the rest of the session.
#[derive(Clone, PartialEq, Debug)]
pub struct GraphOpts {
    pub chart: ChartKind,
    /// Bins of a numeric distribution; None: as many as fit the height (at most `BINS`).
    pub bins: Option<usize>,
    /// Bars (or values of a text distribution) shown, the largest first.
    pub bars: usize,
    /// Bars in the order of their labels instead of their values.
    pub by_label: bool,
    /// Series of points (values of the other keys) shown, the most frequent first.
    pub series: usize,
    /// Points drawn per series of a column (a sample beyond).
    pub points: usize,
    /// Points joined by lines (in x order) instead of dots.
    pub lines: bool,
    /// Width of a stacked bar: a DuckDB interval (`1 hour`, `day`) for a date key, a number
    /// otherwise; None: as many bars as fit the width.
    pub interval: Option<String>,
}

impl Default for GraphOpts {
    fn default() -> Self {
        GraphOpts { chart: ChartKind::Auto, bins: None, bars: 30, by_label: false, series: 8, points: 4000, lines: false, interval: None }
    }
}

impl GraphOpts {
    pub(super) fn fields(&self) -> options::Fields {
        let chart = match self.chart {
            ChartKind::Auto => "auto",
            ChartKind::Distribution => "distribution",
            ChartKind::Bars => "bars",
            ChartKind::Points => "points",
            ChartKind::Stacked => "stacked",
        };
        let f = |n: &str, v: String| (n.to_string(), v);
        vec![
            f("chart", chart.into()),
            f("bins", self.bins.map_or("auto".into(), |b| b.to_string())),
            f("bars shown", self.bars.to_string()),
            f("bars sorted by", if self.by_label { "label" } else { "value" }.into()),
            f("series shown", self.series.to_string()),
            f("points per series", self.points.to_string()),
            f("points drawn as", if self.lines { "lines" } else { "dots" }.into()),
            f("stacked interval", self.interval.clone().unwrap_or("auto".into())),
        ]
    }

    /// The settings from the list; a count that is not a positive number is an error.
    pub(super) fn from_fields(fields: &[(String, String)]) -> Res<GraphOpts> {
        let get = |n: &str| fields.iter().find(|f| f.0 == n).map(|f| f.1.trim()).unwrap_or("");
        let count = |n: &str| -> Res<usize> { get(n).parse().ok().filter(|&v| v > 0).ok_or_else(|| format!("{n}: a number above 0, not {:?}", get(n))) };
        Ok(GraphOpts {
            chart: match get("chart") {
                "distribution" => ChartKind::Distribution,
                "bars" => ChartKind::Bars,
                "points" => ChartKind::Points,
                "stacked" => ChartKind::Stacked,
                _ => ChartKind::Auto,
            },
            bins: if get("bins") == "auto" || get("bins").is_empty() { None } else { Some(count("bins")?) },
            bars: count("bars shown")?,
            by_label: get("bars sorted by") == "label",
            series: count("series shown")?,
            points: count("points per series")?,
            lines: get("points drawn as") == "lines",
            interval: Some(get("stacked interval")).filter(|v| !v.is_empty() && *v != "auto").map(String::from),
        })
    }
}

pub enum Graph {
    Points { title: String, x: Scale, y: Scale, series: Vec<(String, Vec<(f64, f64)>)>, lines: bool },
    /// One group per label, one bar per series in each.
    Bars { title: String, series: Vec<String>, groups: Vec<(String, Vec<f64>)> },
    /// One vertical bar per interval, one segment per series (in `series` order) in each.
    Stacked { title: String, series: Vec<String>, groups: Vec<(String, Vec<f64>)> },
}

/// An axis: its name, bounds and three labels (low, middle, high).
pub struct Scale {
    name: String,
    lo: f64,
    hi: f64,
    labels: Vec<String>,
}

fn is_date(c: &Column) -> bool {
    c.kind() == Kind::Date
}

/// A column as a number to plot: dates as seconds since 1970.
fn number(c: &Column) -> String {
    if is_date(c) { format!("epoch({})", c.expr()) } else { format!("CAST({} AS DOUBLE)", c.expr()) }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 { format!("{v:.0}") } else { format!("{v:.2}") }
}

/// The aggregators bars show for `c`, one series each: those it has that give a number, else sum
/// (count for text).
fn bar_aggs(c: &Column) -> Vec<String> {
    let numeric = ["sum", "mean", "min", "max", "count", "distinct", "median", "stdev"];
    let set: Vec<String> = c.aggs.iter().filter(|a| numeric.contains(&a.as_str())).cloned().collect();
    if !set.is_empty() {
        set
    } else if c.kind().numeric() {
        vec!["sum".into()]
    } else {
        vec!["count".into()]
    }
}

/// The label of a row from the category columns: their values joined by spaces.
fn cat_expr(cats: &[Column]) -> String {
    if cats.is_empty() {
        return "''".to_string();
    }
    format!("concat_ws(' ', {})", cats.iter().map(|c| format!("coalesce(CAST({} AS VARCHAR), 'null')", c.expr())).collect::<Vec<_>>().join(", "))
}

/// `sql` (label first, value second) limited to the `n` largest values, in the order the
/// settings ask for.
fn top(sql: &str, o: &GraphOpts) -> String {
    let top = format!("{sql} ORDER BY 2 DESC NULLS LAST, 1 LIMIT {}", o.bars);
    if o.by_label { format!("SELECT * FROM ({top}) ORDER BY 1") } else { top }
}

impl<B: Backend> App<B> {
    /// `z.`: the graph settings in a list, then the graph of the cursor column.
    pub(super) fn plot_form(&mut self) -> Res<()> {
        let mut fields = self.graph_opts.fields();
        self.options_form("graph settings: ", "plot", &mut fields, |_| {}, "")?;
        self.graph_opts = GraphOpts::from_fields(&fields)?;
        self.plot(false)
    }

    pub(super) fn plot(&mut self, all: bool) -> Res<()> {
        let s = self.sh();
        let vis: Vec<Column> = s.vis().iter().map(|&i| s.cols[i].clone()).collect();
        let keys: Vec<Column> = vis.iter().filter(|c| c.key).cloned().collect();
        let cur = self.col()?;
        let ys: Vec<Column> = if all {
            vis.iter().filter(|c| !c.key && c.kind().numeric()).cloned().collect()
        } else {
            vec![cur.clone()]
        };
        if ys.is_empty() {
            return Err("no visible numeric column to plot".into());
        }
        let t = s.table.q();
        let x = keys.iter().find(|c| c.kind().numeric() || is_date(c)).cloned();
        let chart = match self.graph_opts.chart {
            ChartKind::Auto if keys.is_empty() || (!all && cur.key) => ChartKind::Distribution,
            ChartKind::Auto if x.is_some() && !all && !cur.kind().numeric() => ChartKind::Stacked,
            ChartKind::Auto if x.is_some() => ChartKind::Points,
            chart => chart,
        };
        let graph = match chart {
            ChartKind::Distribution => self.distribution(&cur, &t)?,
            ChartKind::Points => {
                let x = x.ok_or("points need a number or date key column (! on it)")?;
                if let Some(c) = ys.iter().find(|c| !c.kind().numeric()) {
                    return Err(format!("{} is not a number: points need a numeric column (or no number key, for bars)", c.name));
                }
                let cats: Vec<Column> = keys.iter().filter(|c| c.name != x.name).cloned().collect();
                self.points(&x, &ys, &cat_expr(&cats), &t)?
            }
            ChartKind::Stacked => {
                let x = x.ok_or("stacked bars need a number or date key column (! on it)")?;
                if cur.name == x.name {
                    return Err("stacked bars: put the cursor on the column whose values color the bars".into());
                }
                self.stacked(&x, &cur, &t)?
            }
            // every key is a category (with Auto there is no number key)
            ChartKind::Bars | ChartKind::Auto => {
                if keys.is_empty() {
                    return Err("bars need a key column (! on it)".into());
                }
                self.bars(&ys, &keys, &cat_expr(&keys), &t)?
            }
        };
        self.graph = Some(graph);
        if self.status.is_empty() {
            self.msg("q or Esc closes the graph");
        }
        Ok(())
    }

    fn distribution(&mut self, c: &Column, t: &str) -> Res<Graph> {
        let title = format!("{}: distribution", c.name);
        let o = self.graph_opts.clone();
        let rows: Vec<(String, f64)> = if c.kind().numeric() || is_date(c) {
            // as many bins as lines to show them; integers on a short range: one bin per value
            let fit = o.bins.unwrap_or_else(|| (self.height as usize).saturating_sub(4).clamp(5, BINS));
            let int = c.kind() == Kind::Int;
            let label = if is_date(c) { "strftime(to_timestamp(lo + i * w), '%Y-%m-%d %H:%M')" } else { "CASE WHEN w = 1 THEN CAST(CAST(lo + i AS BIGINT) AS VARCHAR) ELSE CAST(round(lo + i * w, 2) AS VARCHAR) END" };
            let sql = format!(
                "WITH d AS (SELECT {v} AS v FROM {t} WHERE {e} IS NOT NULL), \
                 r0 AS (SELECT min(v) AS lo, max(v) - min(v) AS span FROM d), \
                 b AS (SELECT lo, CASE WHEN {int} AND span + 1 <= {fit} THEN 1 ELSE span / {fit} END AS w, \
                         CASE WHEN {int} AND span + 1 <= {fit} THEN CAST(span + 1 AS INTEGER) ELSE {fit} END AS nb FROM r0), \
                 h AS (SELECT coalesce(least(CAST(floor((v - lo) / nullif(w, 0)) AS INTEGER), nb - 1), 0) AS bin, count(*) AS n FROM d, b GROUP BY 1) \
                 SELECT {label}, CAST(coalesce(h.n, 0) AS DOUBLE) FROM b CROSS JOIN range({fit}) r(i) LEFT JOIN h ON h.bin = r.i \
                 WHERE b.lo IS NOT NULL AND i < nb ORDER BY i",
                v = number(c),
                e = c.expr(),
            );
            self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())?
        } else {
            let sql = top(&format!("SELECT coalesce(CAST({} AS VARCHAR), 'null'), CAST(count(*) AS DOUBLE) FROM {t} GROUP BY 1", c.expr()), &o);
            self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())?
        };
        if rows.is_empty() {
            return Err(format!("{} has no values", c.name));
        }
        Ok(Graph::Bars { title, series: vec!["rows".into()], groups: rows.into_iter().map(|(l, n)| (l, vec![n])).collect() })
    }

    fn points(&mut self, x: &Column, ys: &[Column], cat: &str, t: &str) -> Res<Graph> {
        let o = self.graph_opts.clone();
        let mut series: Vec<(String, Vec<(f64, f64)>)> = vec![];
        let mut shown = (0u64, 0u64);
        for y in ys {
            let base = format!("SELECT {} AS x, CAST({} AS DOUBLE) AS y, {cat} AS s FROM {t} WHERE {} IS NOT NULL AND {} IS NOT NULL", number(x), y.expr(), x.expr(), y.expr());
            let sql = format!(
                "WITH d AS ({base}), top AS (SELECT s FROM d GROUP BY s ORDER BY count(*) DESC, s LIMIT {}) \
                 SELECT x, y, s, (SELECT count(*) FROM d) FROM (SELECT * FROM d WHERE s IN (SELECT s FROM top)) \
                 USING SAMPLE reservoir({} ROWS) REPEATABLE (1)",
                o.series, o.points
            );
            let rows: Vec<(f64, f64, String, i64)> = self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())?;
            shown = (shown.0 + rows.len() as u64, shown.1.max(rows.first().map_or(0, |r| r.3 as u64)));
            let mut by: Vec<(String, Vec<(f64, f64)>)> = vec![];
            for (px, py, s, _) in rows {
                let name = match (ys.len() > 1, s.is_empty()) {
                    (true, true) => y.name.clone(),
                    (true, false) => format!("{} {s}", y.name),
                    (false, _) => s,
                };
                match by.iter_mut().find(|b| b.0 == name) {
                    Some(b) => b.1.push((px, py)),
                    None => by.push((name, vec![(px, py)])),
                }
            }
            series.extend(by);
        }
        series.truncate(o.series);
        if o.lines {
            // a line goes through its points in x order
            series.iter_mut().for_each(|s| s.1.sort_by(|a, b| a.0.total_cmp(&b.0)));
        }
        let all: Vec<(f64, f64)> = series.iter().flat_map(|s| s.1.iter().copied()).collect();
        if all.is_empty() {
            return Err("nothing to plot: no row has both values".into());
        }
        let bounds = |f: fn(&(f64, f64)) -> f64| {
            let (lo, hi) = all.iter().map(f).fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
            if lo == hi { (lo - 1.0, hi + 1.0) } else { (lo, hi) }
        };
        let ((xlo, xhi), (ylo, yhi)) = (bounds(|p| p.0), bounds(|p| p.1));
        let ticks = |lo: f64, hi: f64| [lo, (lo + hi) / 2.0, hi];
        let xlabels: Vec<String> = if is_date(x) {
            let [a, b, c] = ticks(xlo, xhi);
            let sql = format!("SELECT strftime(to_timestamp({a}), '%Y-%m-%d'), strftime(to_timestamp({b}), '%Y-%m-%d'), strftime(to_timestamp({c}), '%Y-%m-%d')");
            let (a, b, c): (String, String, String) = self.db.conn.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
            vec![a, b, c]
        } else {
            ticks(xlo, xhi).iter().map(|v| fmt_num(*v)).collect()
        };
        let names: Vec<&str> = ys.iter().map(|c| c.name.as_str()).collect();
        let mut title = format!("{} by {}", names.join(", "), x.name);
        if shown.0 < shown.1 {
            title.push_str(&format!("  (a sample of {} points of {})", shown.0, shown.1));
        }
        Ok(Graph::Points {
            title,
            x: Scale { name: x.name.clone(), lo: xlo, hi: xhi, labels: xlabels },
            y: Scale { name: names.join(", "), lo: ylo, hi: yhi, labels: ticks(ylo, yhi).iter().map(|v| fmt_num(*v)).collect() },
            series,
            lines: o.lines,
        })
    }

    fn bars(&mut self, ys: &[Column], cats: &[Column], cat: &str, t: &str) -> Res<Graph> {
        let aggs: Vec<(String, String)> = ys
            .iter()
            .flat_map(|y| {
                bar_aggs(y).into_iter().map(|a| {
                    let e = agg_sql(&a, &y.expr()).unwrap_or_else(|| format!("count({})", y.expr()));
                    (format!("{a} {}", y.name), format!("CAST({e} AS DOUBLE)"))
                })
            })
            .collect();
        let sel: Vec<&str> = aggs.iter().map(|a| a.1.as_str()).collect();
        let sql = top(&format!("SELECT {cat}, {} FROM {t} GROUP BY 1", sel.join(", ")), &self.graph_opts);
        let n = aggs.len();
        let rows: Vec<(String, Vec<f64>)> = self.bg("plotting", move |c| {
            c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, (1..=n).map(|i| r.get::<_, Option<f64>>(i).map(|v| v.unwrap_or(0.0))).collect::<Result<_, _>>()?)))?.collect()
        })?;
        let names: Vec<&str> = cats.iter().map(|c| c.name.as_str()).collect();
        let series: Vec<String> = aggs.into_iter().map(|a| a.0).collect();
        Ok(Graph::Bars { title: format!("{} by {}", series.join(", "), names.join(", ")), series, groups: rows })
    }

    /// Rows per interval of `x`, split by the values of `c` (the most frequent ones, the rest as
    /// "(other)"). Every interval between the first and the last is shown, empty ones too.
    fn stacked(&mut self, x: &Column, c: &Column, t: &str) -> Res<Graph> {
        const MAX: usize = 1000;
        let o = self.graph_opts.clone();
        let (v, e) = (number(x), x.expr());
        let s = format!("coalesce(CAST({} AS VARCHAR), 'null')", c.expr());
        let day = |ts: &str| format!("CASE WHEN bool_and({ts} = date_trunc('day', {ts})) OVER () THEN strftime({ts}, '%Y-%m-%d') ELSE strftime({ts}, '%Y-%m-%d %H:%M') END");
        let num = |a: &str| format!("CASE WHEN {a} = round({a}) THEN CAST(CAST({a} AS BIGINT) AS VARCHAR) ELSE CAST(round({a}, 2) AS VARCHAR) END");
        let interval = match o.interval {
            Some(iv) => iv,
            None => {
                // the shortest round interval that gives at most as many bars as fit the width
                let fit = ((self.term.size().map_or(80, |s| s.width) as usize).saturating_sub(12) / 3).clamp(5, 60) as f64;
                let sql = format!("SELECT CAST(coalesce(max({v}) - min({v}), 0) AS DOUBLE) FROM {t}");
                let span: f64 = self.bg("plotting", move |c| c.query_row(&sql, [], |r| r.get(0)))?;
                let raw = span / fit;
                if is_date(x) {
                    let units = [(1.0, "1 second"), (60.0, "1 minute"), (300.0, "5 minutes"), (900.0, "15 minutes"), (3600.0, "1 hour"), (21600.0, "6 hours"), (86400.0, "1 day"), (604800.0, "7 days"), (2629800.0, "1 month"), (7889400.0, "3 months"), (31557600.0, "1 year")];
                    match units.iter().find(|u| u.0 >= raw) {
                        Some(u) => u.1.to_string(),
                        None => format!("{} years", (raw / 31557600.0).ceil()),
                    }
                } else {
                    let mag = 10f64.powf(raw.max(f64::MIN_POSITIVE).log10().floor());
                    let nice = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|w| *w >= raw).unwrap_or(10.0 * mag);
                    // whole numbers for an integer key
                    let nice = if x.kind() == Kind::Int { nice.ceil().max(1.0) } else if span == 0.0 { 1.0 } else { nice };
                    nice.to_string()
                }
            }
        };
        // d: each row's interval k and value s; b: every interval k and its label
        let (d, b) = if is_date(x) {
            // "day" is "1 day"
            let iv = if interval.starts_with(|ch: char| ch.is_ascii_alphabetic()) { format!("1 {interval}") } else { interval };
            let iv = format!("CAST({} AS INTERVAL)", lit(&iv));
            (
                format!("d AS (SELECT time_bucket({iv}, CAST({e} AS TIMESTAMP)) AS k, {s} AS s FROM {t} WHERE {e} IS NOT NULL)"),
                format!("b AS (SELECT k, {} AS label FROM (SELECT unnest(range(lo, least(hi, lo + {MAX} * {iv}) + {iv}, {iv})) AS k FROM (SELECT min(k) AS lo, max(k) AS hi FROM d)))", day("k")),
            )
        } else {
            let w: f64 = interval.trim().parse().ok().filter(|w: &f64| *w > 0.0).ok_or_else(|| format!("stacked interval: a number above 0 for {}, not {interval:?}", x.name))?;
            (
                format!("d AS (SELECT CAST(floor({v} / {w}) AS BIGINT) AS k, {s} AS s FROM {t} WHERE {e} IS NOT NULL)"),
                format!("b AS (SELECT k, {} AS label FROM (SELECT unnest(range(lo, least(hi, lo + {MAX}) + 1)) AS k FROM (SELECT min(k) AS lo, max(k) AS hi FROM d)))", num(&format!("k * {w}"))),
            )
        };
        let sql = format!(
            "WITH {d}, {b}, top AS (SELECT s FROM d GROUP BY s ORDER BY count(*) DESC, s LIMIT {series}), \
             n AS (SELECT k, CASE WHEN s IN (SELECT s FROM top) THEN s ELSE '(other)' END AS s, count(*) AS n FROM d GROUP BY ALL) \
             SELECT label, n.s, CAST(coalesce(n.n, 0) AS DOUBLE), (SELECT count(*) FROM b) > {MAX} FROM b LEFT JOIN n USING (k) ORDER BY b.k, n.s",
            series = o.series
        );
        let rows: Vec<(String, Option<String>, f64, bool)> = self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())?;
        if rows.is_empty() {
            return Err(format!("{} has no values", x.name));
        }
        if rows[0].3 {
            return Err(format!("more than {MAX} intervals: set a longer stacked interval (z.)"));
        }
        // series by total, the largest first, "(other)" last
        let mut series: Vec<(String, f64)> = vec![];
        for (_, s, n, _) in &rows {
            if let Some(s) = s {
                match series.iter_mut().find(|e| &e.0 == s) {
                    Some(e) => e.1 += n,
                    None => series.push((s.clone(), *n)),
                }
            }
        }
        series.sort_by(|a, b| (a.0 == "(other)").cmp(&(b.0 == "(other)")).then(b.1.total_cmp(&a.1)).then(a.0.cmp(&b.0)));
        let series: Vec<String> = series.into_iter().map(|e| e.0).collect();
        let mut groups: Vec<(String, Vec<f64>)> = vec![];
        for (label, s, n, _) in rows {
            if groups.last().is_none_or(|g| g.0 != label) {
                groups.push((label, vec![0.0; series.len()]));
            }
            if let Some(i) = s.and_then(|s| series.iter().position(|e| *e == s)) {
                groups.last_mut().unwrap().1[i] = n;
            }
        }
        Ok(Graph::Stacked { title: format!("rows by {} and {}", x.name, c.name), series, groups })
    }
}

impl Graph {
    pub fn render(&self, f: &mut ratatui::Frame, area: Rect, ascii: bool) {
        let block = |title: &str| ratatui::widgets::Block::bordered().title(format!(" {title} "));
        match self {
            Graph::Points { title, x, y, series, lines } => {
                let marker = if ascii { Marker::Dot } else { Marker::Braille };
                let sets: Vec<Dataset> = series
                    .iter()
                    .enumerate()
                    .map(|(i, (name, pts))| {
                        let kind = if *lines { GraphType::Line } else { GraphType::Scatter };
                        let d = Dataset::default().marker(marker).graph_type(kind).style(Style::new().fg(COLORS[i % COLORS.len()])).data(pts);
                        if name.is_empty() { d } else { d.name(name.clone()) }
                    })
                    .collect();
                let axis = |s: &Scale| Axis::default().title(s.name.clone()).bounds([s.lo, s.hi]).labels(s.labels.clone());
                let half = ratatui::layout::Constraint::Ratio(1, 2);
                let chart = Chart::new(sets).block(block(title)).x_axis(axis(x)).y_axis(axis(y)).legend_position(Some(LegendPosition::TopRight)).hidden_legend_constraints((half, half));
                f.render_widget(chart, area);
            }
            Graph::Bars { title, series, groups } => {
                // bars take integers: each series scaled to its own largest value (they can be in
                // different units), the true value written on the bar
                let max: Vec<f64> = (0..series.len()).map(|i| groups.iter().filter_map(|g| g.1.get(i).copied()).fold(0.0, f64::max).max(f64::MIN_POSITIVE)).collect();
                let scaled = |i: usize, v: f64| (v.max(0.0) / max[i] * 1_000_000.0) as u64;
                // title, then each series in its color when there are several
                let mut head = vec![ratatui::text::Span::raw(format!(" {title} "))];
                if series.len() > 1 {
                    for (i, s) in series.iter().enumerate() {
                        head.push(ratatui::text::Span::styled(format!(" {} {s} ", if ascii { "#" } else { "■" }), Style::new().fg(COLORS[i % COLORS.len()])));
                    }
                }
                let one = series.len() == 1;
                let mut chart = BarChart::default()
                    .block(ratatui::widgets::Block::bordered().title(Line::from(head)))
                    .direction(Direction::Horizontal)
                    .bar_width(1)
                    .bar_gap(0)
                    .group_gap(if one { 0 } else { 1 })
                    .max(1_000_000);
                for (label, vals) in groups {
                    let bars: Vec<Bar> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            // the value's label on the first bar of its group
                            let b = Bar::default().value(scaled(i, *v)).text_value(fmt_num(*v)).style(Style::new().fg(COLORS[i % COLORS.len()]));
                            b.label(Line::from(if i == 0 { label.clone() } else { String::new() }))
                        })
                        .collect();
                    chart = chart.data(BarGroup::default().bars(&bars));
                }
                if ascii {
                    chart = chart.bar_set(ratatui::symbols::bar::Set { full: "#", seven_eighths: "#", three_quarters: "#", five_eighths: "#", half: "#", three_eighths: "#", one_quarter: "#", one_eighth: "#", empty: " " });
                }
                f.render_widget(chart, area);
            }
            Graph::Stacked { title, series, groups } => {
                let color = |i: usize| if series[i] == "(other)" { Color::DarkGray } else { COLORS[i % COLORS.len()] };
                let mut head = vec![ratatui::text::Span::raw(format!(" {title} "))];
                for (i, s) in series.iter().enumerate() {
                    head.push(ratatui::text::Span::styled(format!(" {} {s} ", if ascii { "#" } else { "■" }), Style::new().fg(color(i))));
                }
                let b = ratatui::widgets::Block::bordered().title(Line::from(head));
                let inner = b.inner(area);
                f.render_widget(b, area);
                let max = groups.iter().map(|g| g.1.iter().sum::<f64>()).fold(0.0, f64::max).max(1.0);
                let ylabels = [fmt_num(max), fmt_num(max / 2.0), "0".to_string()];
                let yw = ylabels.iter().map(|l| l.chars().count()).max().unwrap_or(1) as u16 + 1;
                // one row under the bars for the x labels
                let (h, w) = (inner.height.saturating_sub(1), inner.width.saturating_sub(yw));
                if h == 0 || w == 0 || groups.is_empty() {
                    return;
                }
                let (x0, bottom) = (inner.x + yw, inner.y + h);
                let step = (w as usize / groups.len()).clamp(1, 8) as u16;
                // a gap between bars when they are wide enough
                let bar = if step >= 3 { step - 1 } else { step };
                let shown = groups.len().min((w / step) as usize);
                let buf = f.buffer_mut();
                let sym = if ascii { "#" } else { "█" };
                for (gi, (_, vals)) in groups.iter().take(shown).enumerate() {
                    let x = x0 + gi as u16 * step;
                    let (mut cum, mut prev) = (0.0, 0u16);
                    for (si, v) in vals.iter().enumerate() {
                        cum += v;
                        // rounded on the running total, so the segments add up to the bar
                        let top = ((cum / max * h as f64).round() as u16).min(h);
                        for row in prev..top {
                            for dx in 0..bar {
                                buf[(x + dx, bottom - 1 - row)].set_symbol(sym).set_fg(color(si));
                            }
                        }
                        prev = prev.max(top);
                    }
                }
                for (i, l) in ylabels.iter().enumerate() {
                    let y = [inner.y, inner.y + h / 2, bottom - 1][i];
                    buf.set_stringn(inner.x, y, l, yw as usize - 1, Style::new());
                }
                // the first, middle and last labels, each where its bar is, if they do not overlap
                let mut free = x0;
                for gi in [0, shown / 2, shown - 1] {
                    let label = &groups[gi].0;
                    // moved left to fit before the border
                    let x = (x0 + gi as u16 * step).min(inner.right().saturating_sub(label.chars().count() as u16)).max(inner.x);
                    if x >= free && x < inner.right() {
                        buf.set_stringn(x, bottom, label, (inner.right() - x) as usize, Style::new());
                        free = x + label.chars().count() as u16 + 1;
                    }
                }
                if shown < groups.len() {
                    let note = format!(" first {shown} of {} intervals ", groups.len());
                    buf.set_stringn(inner.x, area.bottom() - 1, note, inner.width as usize, Style::new());
                }
            }
        }
    }
}
