//! Graphs (`.` and `g.`): the cursor column, or every numeric column, against the key columns.
//! No key: the column's distribution. A number or date key: points, one series per value of the
//! other keys. Only other keys: bars of each column's aggregator per value. The data is fetched
//! once, by DuckDB (bins, groups, a sample of the points), then drawn with ratatui's widgets.

use super::*;
use ratatui::layout::Direction;
use ratatui::symbols::Marker;
use ratatui::text::Line;
use ratatui::widgets::{Axis, Bar, BarChart, BarGroup, Chart, Dataset, GraphType, LegendPosition};

/// Points drawn per graph (a reservoir sample beyond), series and bars shown.
const POINTS: usize = 4000;
const SERIES: usize = 8;
const BARS: usize = 30;
const BINS: usize = 20;
const COLORS: [Color; SERIES] = [Color::Cyan, Color::Yellow, Color::Magenta, Color::Green, Color::Red, Color::Blue, Color::LightCyan, Color::LightYellow];

pub enum Graph {
    Points { title: String, x: Scale, y: Scale, series: Vec<(String, Vec<(f64, f64)>)> },
    /// One group per label, one bar per series in each.
    Bars { title: String, series: Vec<String>, groups: Vec<(String, Vec<f64>)> },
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

impl<B: Backend> App<B> {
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
        let cats: Vec<Column> = keys.iter().filter(|c| x.as_ref().is_none_or(|x| x.name != c.name)).cloned().collect();
        let cat = if cats.is_empty() {
            "''".to_string()
        } else {
            format!("concat_ws(' ', {})", cats.iter().map(|c| format!("coalesce(CAST({} AS VARCHAR), 'null')", c.expr())).collect::<Vec<_>>().join(", "))
        };
        let graph = if keys.is_empty() || (!all && cur.key) {
            self.distribution(&cur, &t)?
        } else if let Some(x) = x {
            if let Some(c) = ys.iter().find(|c| !c.kind().numeric()) {
                return Err(format!("{} is not a number: points need a numeric column (or no number key, for bars)", c.name));
            }
            self.points(&x, &ys, &cat, &t)?
        } else {
            self.bars(&ys, &cats, &cat, &t)?
        };
        self.graph = Some(graph);
        if self.status.is_empty() {
            self.msg("q or Esc closes the graph");
        }
        Ok(())
    }

    fn distribution(&mut self, c: &Column, t: &str) -> Res<Graph> {
        let title = format!("{}: distribution", c.name);
        let rows: Vec<(String, f64)> = if c.kind().numeric() || is_date(c) {
            // as many bins as lines to show them; integers on a short range: one bin per value
            let fit = (self.height as usize).saturating_sub(4).clamp(5, BINS);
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
            let sql = format!("SELECT coalesce(CAST({} AS VARCHAR), 'null'), CAST(count(*) AS DOUBLE) FROM {t} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT {BARS}", c.expr());
            self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())?
        };
        if rows.is_empty() {
            return Err(format!("{} has no values", c.name));
        }
        Ok(Graph::Bars { title, series: vec!["rows".into()], groups: rows.into_iter().map(|(l, n)| (l, vec![n])).collect() })
    }

    fn points(&mut self, x: &Column, ys: &[Column], cat: &str, t: &str) -> Res<Graph> {
        let mut series: Vec<(String, Vec<(f64, f64)>)> = vec![];
        let mut shown = (0u64, 0u64);
        for y in ys {
            let base = format!("SELECT {} AS x, CAST({} AS DOUBLE) AS y, {cat} AS s FROM {t} WHERE {} IS NOT NULL AND {} IS NOT NULL", number(x), y.expr(), x.expr(), y.expr());
            let sql = format!(
                "WITH d AS ({base}), top AS (SELECT s FROM d GROUP BY s ORDER BY count(*) DESC, s LIMIT {SERIES}) \
                 SELECT x, y, s, (SELECT count(*) FROM d) FROM (SELECT * FROM d WHERE s IN (SELECT s FROM top)) \
                 USING SAMPLE reservoir({POINTS} ROWS) REPEATABLE (1)"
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
        series.truncate(SERIES);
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
        let sql = format!("SELECT {cat}, {} FROM {t} GROUP BY 1 ORDER BY 2 DESC NULLS LAST, 1 LIMIT {BARS}", sel.join(", "));
        let n = aggs.len();
        let rows: Vec<(String, Vec<f64>)> = self.bg("plotting", move |c| {
            c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, (1..=n).map(|i| r.get::<_, Option<f64>>(i).map(|v| v.unwrap_or(0.0))).collect::<Result<_, _>>()?)))?.collect()
        })?;
        let names: Vec<&str> = cats.iter().map(|c| c.name.as_str()).collect();
        let series: Vec<String> = aggs.into_iter().map(|a| a.0).collect();
        Ok(Graph::Bars { title: format!("{} by {}", series.join(", "), names.join(", ")), series, groups: rows })
    }
}

impl Graph {
    pub fn render(&self, f: &mut ratatui::Frame, area: Rect, ascii: bool) {
        let block = |title: &str| ratatui::widgets::Block::bordered().title(format!(" {title} "));
        match self {
            Graph::Points { title, x, y, series } => {
                let marker = if ascii { Marker::Dot } else { Marker::Braille };
                let sets: Vec<Dataset> = series
                    .iter()
                    .enumerate()
                    .map(|(i, (name, pts))| {
                        let d = Dataset::default().marker(marker).graph_type(GraphType::Scatter).style(Style::new().fg(COLORS[i % SERIES])).data(pts);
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
                        head.push(ratatui::text::Span::styled(format!(" {} {s} ", if ascii { "#" } else { "■" }), Style::new().fg(COLORS[i % SERIES])));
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
                            let b = Bar::default().value(scaled(i, *v)).text_value(fmt_num(*v)).style(Style::new().fg(COLORS[i % SERIES]));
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
        }
    }
}
