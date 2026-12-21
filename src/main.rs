mod app;
mod engine;
mod loader;
#[cfg(test)]
mod tests;

use app::{App, Ev};
use ratatui::crossterm::event;
use std::io::IsTerminal;

const USAGE: &str = "usage: rustydata [options] [file ...]

Opens csv, tsv, json/jsonl, parquet, xlsx, duckdb and sqlite files (also .gz/.zst,
globs like 'logs/*.csv' and URLs DuckDB can read). Reads stdin when piped.
With no file, lists the current directory (Enter opens a file or folder).

options:
  -f, --filetype TYPE   loader to use: csv tsv json parquet xlsx duckdb sqlite
  -d, --delimiter C     csv delimiter (\\t for tab)
      --header 0|1      whether the csv has a header row
      --reader-opts S   extra DuckDB reader arguments, e.g. \"all_varchar=true\"
      --ascii           draw with plain ASCII characters only
      --no-mouse        leave the mouse to the terminal (to select text)
  -x, --extension NAME  install and load a DuckDB extension, core or community
                        (repeatable), e.g. -x netquack
  -h, --help            this help; press ^H or F1 inside for the commands

At start, ~/.config/rustydata/init.sql (or $XDG_CONFIG_HOME/rustydata/init.sql) is run
if it exists: put LOAD, SET or ATTACH statements there.

System clipboard (Y, zY, zP...): wl-copy/wl-paste, xclip, xsel or pbcopy/pbpaste, else the
terminal (OSC 52, copy only). Set RUSTYDATA_COPY / RUSTYDATA_PASTE to use other commands.";

fn main() {
    let mut opts = loader::Options::default();
    let mut files = vec![];
    let mut ascii = false;
    let mut mouse = true;
    let mut extensions = vec![];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |name: &str| args.next().unwrap_or_else(|| fail(&format!("{name} needs a value")));
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return;
            }
            "-f" | "--filetype" => opts.filetype = Some(val(&a)),
            "-d" | "--delimiter" => opts.delimiter = Some(val(&a)),
            "--header" => {
                opts.header = Some(match val(&a).as_str() {
                    "0" | "false" => false,
                    "1" | "true" => true,
                    v => fail(&format!("--header takes 0 or 1, not {v}")),
                })
            }
            "--reader-opts" => opts.reader_opts = Some(val(&a)),
            "--ascii" => ascii = true,
            "--no-mouse" => mouse = false,
            "-x" | "--extension" => extensions.push(val(&a)),
            f if f.starts_with('-') && f != "-" => fail(&format!("unknown option {f}")),
            f => files.push(f.to_string()),
        }
    }
    if files.is_empty() {
        // no file: the current directory; piped input: stdin
        files.push(if std::io::stdin().is_terminal() { ".".into() } else { "-".into() });
    }

    // files left by rustydata processes that crashed
    engine::clean_stale_temp_files(&std::env::temp_dir());
    let tmp = std::env::temp_dir().join(format!("rustydata-{}.duckdb", std::process::id()));
    let db = engine::Db::open(Some(tmp)).unwrap_or_else(|e| fail(&e));
    let events = Box::new(|t: std::time::Duration| match event::poll(t) {
        Ok(true) => event::read().map(Ev::Event).unwrap_or(Ev::Timeout),
        _ => Ev::Timeout,
    });
    let mut app = App::new(db, ratatui::init(), events, opts);
    // clicks and the wheel (Shift+drag still selects text in most terminals)
    if mouse {
        let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::EnableMouseCapture);
        // a crash must give the mouse back too (ratatui's own hook restores the rest)
        let restore = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::DisableMouseCapture);
            restore(info);
        }));
    }
    if ascii {
        app.glyphs = &app::ASCII;
    }
    app.clip_copy = std::env::var("RUSTYDATA_COPY").ok().filter(|c| !c.is_empty());
    app.clip_paste = std::env::var("RUSTYDATA_PASTE").ok().filter(|c| !c.is_empty());
    let mut errors = vec![];
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/state")));
    if let Some(dir) = state {
        app.load_history(dir.join("rustydata/history"));
    }
    let config =std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")));
    if let Some(init) = config.map(|c| c.join("rustydata/init.sql")).filter(|p| p.exists()) {
        match std::fs::read_to_string(&init) {
            Ok(sql) if !sql.trim().is_empty() => {
                if let Err(e) = app.run_init(&sql) {
                    errors.push(format!("{}: {e}", init.display()));
                }
            }
            Ok(_) => {}
            Err(e) => errors.push(format!("{}: {e}", init.display())),
        }
    }
    for x in &extensions {
        if let Err(e) = app.load_extension(x) {
            errors.push(format!("extension {x}: {e}"));
        }
    }
    // The first file ends on top of the stack; q goes to the next one.
    for f in files.iter().rev() {
        if let Err(e) = app.open(f) {
            errors.push(format!("{f}: {e}"));
        }
    }
    if let Some(e) = errors.first() {
        app.status = e.clone();
    }
    let opened = !app.sheets.is_empty();
    app.run();
    if mouse {
        let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::DisableMouseCapture);
    }
    ratatui::restore();
    for ext in ["csv", "json", "parquet"] {
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("rustydata-{}-stdin.{ext}", std::process::id())));
    }
    if !opened {
        drop(app);
        fail(&errors.join("\n"));
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("rustydata: {msg}");
    std::process::exit(1);
}
