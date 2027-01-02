//! A terminal screen as an SVG image: its cells, colors and styles in a window (graphs saved with
//! `s`, the README screenshots).

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

/// Cell size and margins of the image, in pixels.
const CW: f64 = 8.4;
const LH: f64 = 18.0;
const PAD: f64 = 14.0;
const BAR: f64 = 26.0;
const BG: &str = "#1e2127";
const FG: &str = "#c8ccd4";

fn hex(c: Color, default: &str) -> String {
    match c {
        Color::Reset => default,
        Color::Black => "#181a1f",
        Color::Red => "#e06c75",
        Color::Green => "#98c379",
        Color::Yellow => "#e5c07b",
        Color::Blue => "#61afef",
        Color::Magenta => "#c678dd",
        Color::Cyan => "#56b6c2",
        Color::Gray => "#abb2bf",
        Color::DarkGray => "#5c6370",
        Color::LightRed => "#ff8b94",
        Color::LightGreen => "#b5e890",
        Color::LightYellow => "#f0d58a",
        Color::LightBlue => "#8cc8ff",
        Color::LightMagenta => "#de9bf0",
        Color::LightCyan => "#7fd8e0",
        Color::White => "#ffffff",
        Color::Rgb(r, g, b) => return format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Indexed(208) => "#ff8700",
        Color::Indexed(205) => "#ff5faf",
        Color::Indexed(130) => "#af5f00",
        Color::Indexed(99) => "#875fff",
        Color::Indexed(_) => default,
    }
    .to_string()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A block character as the part of the cell it fills (x, y, width, height in cells), drawn as a
/// rectangle so that bars have no gaps between lines.
fn block(sym: &str) -> Option<(f64, f64, f64, f64)> {
    let left = "▏▎▍▌▋▊▉█";
    let low = "▁▂▃▄▅▆▇█";
    if let Some(i) = left.chars().position(|c| c.to_string() == sym) {
        return Some((0.0, 0.0, (i + 1) as f64 / 8.0, 1.0));
    }
    low.chars().position(|c| c.to_string() == sym).map(|i| {
        let h = (i + 1) as f64 / 8.0;
        (0.0, 1.0 - h, 1.0, h)
    })
}

/// The screen as an SVG image: a window, then per row the backgrounds, blocks and runs of text.
pub fn svg(buf: &Buffer, title: &str) -> String {
    let (w, h) = (buf.area.width, buf.area.height);
    let (iw, ih) = (w as f64 * CW + 2.0 * PAD, h as f64 * LH + 2.0 * PAD + BAR);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{iw:.0}\" height=\"{ih:.0}\" viewBox=\"0 0 {iw:.0} {ih:.0}\" \
         font-family=\"'DejaVu Sans Mono', Menlo, Consolas, monospace\" font-size=\"14\">\n\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{BG}\"/>\n\
         <circle cx=\"18\" cy=\"14\" r=\"5\" fill=\"#e06c75\"/><circle cx=\"34\" cy=\"14\" r=\"5\" fill=\"#e5c07b\"/><circle cx=\"50\" cy=\"14\" r=\"5\" fill=\"#98c379\"/>\n\
         <text x=\"{:.0}\" y=\"18\" fill=\"#5c6370\" text-anchor=\"middle\" font-size=\"12\">{}</text>\n",
        iw / 2.0,
        escape(title)
    );
    let (x0, y0) = (PAD, PAD + BAR);
    for y in 0..h {
        let top = y0 + y as f64 * LH;
        let cells: Vec<(String, String, String, bool, bool)> = (0..w)
            .map(|x| {
                let c = &buf[(x, y)];
                let (mut fg, mut bg) = (hex(c.fg, FG), hex(c.bg, BG));
                if c.modifier.contains(Modifier::REVERSED) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                (c.symbol().to_string(), fg, bg, c.modifier.contains(Modifier::BOLD), c.modifier.contains(Modifier::UNDERLINED))
            })
            .collect();
        // backgrounds, in runs of one color
        let mut x = 0;
        while x < cells.len() {
            let end = (x..cells.len()).find(|&e| cells[e].2 != cells[x].2).unwrap_or(cells.len());
            if cells[x].2 != BG {
                out += &format!("<rect x=\"{:.1}\" y=\"{top:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{}\"/>\n", x0 + x as f64 * CW, (end - x) as f64 * CW + 0.6, LH + 0.6, cells[x].2);
            }
            x = end;
        }
        // text in runs of one style; block characters as rectangles
        let mut x = 0;
        while x < cells.len() {
            if let Some((bx, by, bw, bh)) = block(&cells[x].0) {
                out += &format!("<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{}\"/>\n", x0 + (x as f64 + bx) * CW, top + by * LH, bw * CW + 0.6, bh * LH + 0.6, cells[x].1);
                x += 1;
                continue;
            }
            let style = |c: &(String, String, String, bool, bool)| (c.1.clone(), c.3, c.4);
            let end = (x..cells.len()).find(|&e| style(&cells[e]) != style(&cells[x]) || block(&cells[e].0).is_some()).unwrap_or(cells.len());
            let text: String = cells[x..end].iter().map(|c| c.0.as_str()).collect();
            if !text.trim().is_empty() {
                let (fg, bold, under) = style(&cells[x]);
                out += &format!(
                    "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{fg}\" textLength=\"{:.1}\" lengthAdjust=\"spacingAndGlyphs\" xml:space=\"preserve\"{}{}>{}</text>\n",
                    x0 + x as f64 * CW,
                    top + LH * 0.75,
                    (end - x) as f64 * CW,
                    if bold { " font-weight=\"bold\"" } else { "" },
                    if under { " text-decoration=\"underline\"" } else { "" },
                    escape(&text)
                );
            }
            x = end;
        }
    }
    out + "</svg>\n"
}

