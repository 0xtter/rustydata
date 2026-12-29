//! System clipboard: copy and paste through wl-copy, xclip, xsel, pbcopy or OSC 52.

use super::*;

/// Runs a command with `text` on its stdin; Err if it is missing or fails.
pub(super) fn pipe_to(cmd: &[&str], text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(cmd[0]).args(&cmd[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    child.stdin.take().ok_or_else(|| std::io::Error::other("no stdin to write to"))?.write_all(text.as_bytes())?;
    let status = child.wait()?;
    if status.success() { Ok(()) } else { Err(std::io::Error::other(format!("exited with {status}"))) }
}

pub(super) fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

impl<B: Backend> App<B> {
    /// The rows of `select` as text in `format` (tsv, csv, json, md), and how many rows.
    pub(super) fn rows_text(&mut self, select: String, format: &str) -> Res<(String, usize)> {
        if format == "md" {
            let (names, rows): (Vec<String>, Vec<Vec<String>>) = self.bg("copying", move |c| {
                let mut st = c.prepare(&format!("SELECT CAST(COLUMNS(*) AS VARCHAR) FROM ({select})"))?;
                let rows: Vec<Vec<String>> = st
                    .query_map([], |r| (0..r.as_ref().column_count()).map(|i| Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default())).collect())?
                    .collect::<Result<_, _>>()?;
                Ok((st.column_names(), rows))
            })?;
            let cell = |s: &str| s.replace('|', "\\|").replace(['\n', '\r'], " ");
            let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
            let mut text = line(names.iter().map(|n| cell(n)).collect());
            text += &line(names.iter().map(|_| "---".to_string()).collect());
            for r in &rows {
                text += &line(r.iter().map(|v| cell(v)).collect());
            }
            return Ok((text, rows.len()));
        }
        let opts = match format {
            "json" => "FORMAT json, ARRAY true",
            "csv" => "FORMAT csv, HEADER true",
            _ => "FORMAT csv, DELIMITER '\t', HEADER true",
        };
        let tmp = std::env::temp_dir().join(format!("rustydata-clip-{}.tsv", std::process::id()));
        let count = format!("SELECT count(*) FROM ({select})");
        self.bg_exec("copying", format!("COPY ({select}) TO {} ({opts})", lit(&tmp.to_string_lossy())))?;
        let n: i64 = self.bg("copying", move |c| c.query_row(&count, [], |r| r.get(0)))?;
        let text = std::fs::read_to_string(&tmp).map_err(err);
        let _ = std::fs::remove_file(&tmp);
        Ok((text?, n as usize))
    }

    /// Copies to the system clipboard: RUSTYDATA_COPY, else wl-copy / xclip / xsel / pbcopy,
    /// else the terminal itself through the OSC 52 escape sequence.
    pub(super) fn sys_copy(&mut self, text: &str) -> Res<()> {
        if let Some(cmd) = &self.clip_copy {
            return pipe_to(&["sh", "-c", cmd], text).map_err(|e| format!("{cmd}: {e}"));
        }
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let tools: [&[&str]; 4] = [&["wl-copy"], &["xclip", "-selection", "clipboard"], &["xsel", "--clipboard", "--input"], &["pbcopy"]];
        for tool in tools.iter().filter(|t| wayland || t[0] != "wl-copy") {
            if pipe_to(tool, text).is_ok() {
                return Ok(());
            }
        }
        use std::io::Write;
        let mut out = std::io::stdout();
        write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes())).and_then(|_| out.flush()).map_err(err)
    }

    /// Reads the system clipboard: RUSTYDATA_PASTE, else wl-paste / xclip / xsel / pbpaste.
    pub(super) fn sys_paste(&mut self) -> Res<String> {
        let custom: Vec<String>;
        let tools: Vec<Vec<&str>> = match &self.clip_paste {
            Some(cmd) => {
                custom = vec!["sh".into(), "-c".into(), cmd.clone()];
                vec![custom.iter().map(String::as_str).collect()]
            }
            None => vec![
                vec!["wl-paste", "--no-newline"],
                vec!["xclip", "-selection", "clipboard", "-o"],
                vec!["xsel", "--clipboard", "--output"],
                vec!["pbpaste"],
            ],
        };
        for tool in &tools {
            if let Ok(out) = std::process::Command::new(tool[0]).args(&tool[1..]).stderr(std::process::Stdio::null()).output() {
                if out.status.success() {
                    return String::from_utf8(out.stdout).map_err(|_| "the clipboard is not text".into());
                }
            }
        }
        Err("cannot read the system clipboard: install wl-clipboard or xclip, or set RUSTYDATA_PASTE".into())
    }
}
