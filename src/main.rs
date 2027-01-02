mod app;
mod config;
mod engine;
mod loader;
mod plugin;
mod svg;
#[cfg(test)]
mod tests;

use app::{App, Ev};
use ratatui::crossterm::event;
use std::io::IsTerminal;

/// What to open, in the order given on the command line.
enum Source {
    File(String),
    /// `-q`: a query opens as a sheet; a statement (ATTACH, SET...) runs first.
    Sql(String),
}

const USAGE: &str = "usage: rustydata [options] [file ...]

Opens csv, tsv, json/jsonl, parquet, xlsx, duckdb and sqlite files (also .gz/.zst,
globs like 'logs/*.csv'), remote files (s3://, gs://, r2://, http(s)://, hf://, az://: credentials
from the usual chain, AWS_PROFILE...) and databases (postgres://, mysql://, md:). Reads stdin
when piped.
With no file, lists the current directory (Enter opens a file or folder).

options:
  -f, --filetype TYPE   loader to use: csv tsv json parquet xlsx duckdb sqlite, or a plugin format
  -d, --delimiter C     csv delimiter (\\t for tab)
      --header 0|1      whether the csv has a header row
      --reader-opts S   extra DuckDB reader arguments, e.g. \"all_varchar=true\"
      --ascii           draw with plain ASCII characters only
      --no-mouse        leave the mouse to the terminal (to select text)
  -q, --query SQL       open the result of a DuckDB query as a sheet (repeatable); a statement
                        such as ATTACH or SET runs before the files and queries
  -x, --extension NAME  install and load a DuckDB extension, core or community
                        (repeatable), e.g. -x netquack
  -p, --plugin NAME     load a plugin (repeatable): NAME.yaml in ~/.config/rustydata/plugins/,
                        a bundled one (text), a YAML file or URL, or one of the plugin
                        repositories (plugin_repos in config.yaml; zL lists them), e.g. -p logs
      --check-plugin PATH...  check plugin files or repository folders (index.yaml): they
                        parse, and their tests pass
      --timezone ZONE   show times with a zone in ZONE (UTC, Europe/Paris...)
      --offline         no network: no plugin updates at start, no extension downloads
                        (also `offline: true` in config.yaml)
      --restore         reopen the sheets of the last session (every session is kept as .sql
                        scripts in ~/.local/state/rustydata/sessions/; zR picks an older one)
  -h, --help            this help; press ^H or F1 inside for the commands

At start, ~/.config/rustydata/init.sql (or $XDG_CONFIG_HOME/rustydata/init.sql) is run
if it exists: put LOAD, SET or ATTACH statements there. ~/.config/rustydata/config.yaml sets ascii, mouse,
extensions, sql (statements to run at start), keys (key: command name), plugins, plugin_repos and timezone, e.g.
  keys:
    \"^F\": search-all

System clipboard (Y, zY, zP...): wl-copy/wl-paste, xclip, xsel or pbcopy/pbpaste, else the
terminal (OSC 52, copy only). Set RUSTYDATA_COPY / RUSTYDATA_PASTE to use other commands.";

fn main() {
    let mut opts = loader::Options::default();
    let mut sources: Vec<Source> = vec![];
    let mut ascii = false;
    let mut mouse = true;
    let mut extensions = vec![];
    let mut plugins: Vec<String> = vec![];
    let mut timezone: Option<String> = None;
    let mut restore_last = false;
    let mut offline = false;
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
            "-p" | "--plugin" => plugins.push(val(&a)),
            "--timezone" => timezone = Some(val(&a)),
            "--restore" => restore_last = true,
            "--offline" => offline = true,
            "--check-plugin" => {
                let paths: Vec<String> = args.by_ref().collect();
                std::process::exit(if plugin::check_paths(&paths) { 0 } else { 1 });
            }
            "-q" | "--query" => sources.push(Source::Sql(val(&a))),
            f if f.starts_with('-') && f != "-" => fail(&format!("unknown option {f}")),
            f => sources.push(Source::File(f.to_string())),
        }
    }
    // nothing that opens a sheet (no file, no query: maybe only statements)
    let opens = |s: &Source| matches!(s, Source::File(_)) || matches!(s, Source::Sql(q) if app::is_query(q));
    if !sources.iter().any(opens) && !restore_last {
        // no file: the current directory; piped input: stdin
        sources.push(Source::File(if std::io::stdin().is_terminal() { ".".into() } else { "-".into() }));
    }

    // files left by rustydata processes that crashed
    engine::clean_stale_temp_files(&std::env::temp_dir());
    let tmp = std::env::temp_dir().join(format!("rustydata-{}.duckdb", std::process::id()));
    let db = engine::Db::open(Some(tmp)).unwrap_or_else(|e| fail(&e));
    let events = Box::new(|t: std::time::Duration| match event::poll(t) {
        Ok(true) => event::read().map(Ev::Event).unwrap_or(Ev::Timeout),
        _ => Ev::Timeout,
    });
    // config.yaml: what the command line does not say
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")));
    let cfg_path = config_dir.as_ref().map(|c| c.join("rustydata/config.yaml")).filter(|p| p.exists());
    let (cfg, cfg_errors) = match &cfg_path {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(text) => config::parse(&text),
            Err(e) => (config::Config::default(), vec![e.to_string()]),
        },
        None => (config::Config::default(), vec![]),
    };
    ascii |= cfg.ascii.unwrap_or(false);
    mouse &= cfg.mouse.unwrap_or(true);
    let extensions: Vec<String> = cfg.extensions.iter().cloned().chain(extensions).collect();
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
    let mut errors: Vec<String> = vec![];
    let cfg_name = "config.yaml";
    errors.extend(cfg_errors.iter().map(|e| format!("{cfg_name}: {e}")));
    for (keys, name) in &cfg.keys {
        match app::COMMANDS.iter().find(|c| c.name == name) {
            _ if keys == "g" || keys == "z" || keys.is_empty() => errors.push(format!("{cfg_name}: {keys:?} can't be bound: g and z start other keys")),
            Some(c) => app.user_keys.push((keys.clone(), c.name)),
            None => errors.push(format!("{cfg_name}: keys: no command named {name} (^H lists them)")),
        }
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/state")));
    if let Some(dir) = state {
        app.load_history(dir.join("rustydata/history"));
        app.backup_dir = Some(dir.join("rustydata/sessions"));
    }
    if let Some(init) = config_dir.as_ref().map(|c| c.join("rustydata/init.sql")).filter(|p| p.exists()) {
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
    if !cfg.sql.is_empty() && let Err(e) = app.run_init(&cfg.sql.join(";\n")) {
        errors.push(format!("{cfg_name}: sql: {e}"));
    }
    for x in &extensions {
        if let Err(e) = app.load_extension(x) {
            errors.push(format!("extension {x}: {e}"));
        }
    }
    // plugins before the files: their formats open them
    app.plugin_dir = config_dir.as_ref().map(|c| c.join("rustydata/plugins"));
    app.plugin_repos = cfg.plugin_repos.clone().unwrap_or_else(|| vec![plugin::DEFAULT_REPO.to_string()]);
    app.plugin_cache = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache")))
        .map(|c| c.join("rustydata/plugins"));
    // offline: nothing tries the network (DuckDB would try to download a missing extension)
    app.offline = offline || cfg.offline.unwrap_or(false);
    if app.offline {
        let _ = app.db.conn.execute_batch("SET GLOBAL autoinstall_known_extensions = false;");
    }
    let updates = cfg.plugin_updates.as_deref().unwrap_or("start");
    if !app.offline && updates != "never" {
        let failed = app.update_plugins(updates == "daily");
        if !failed.is_empty() {
            errors.push(format!("plugin repositories not reached ({}): the plugins downloaded before are used; `offline: true` in config.yaml stops trying", failed.join("; ")));
        }
    }
    for p in cfg.plugins.iter().chain(&plugins) {
        if let Err(e) = app.load_plugin(p) {
            errors.push(format!("plugin {p}: {e}"));
        }
    }
    if let Some(z) = timezone.or(cfg.timezone.clone())
        && let Err(e) = app.use_timezone(&z)
    {
        errors.push(format!("timezone {z}: {e}"));
    }
    // Statements first, in order (an ATTACH before the query that reads it); then files and
    // queries, the first one ending on top of the stack (q goes to the next one).
    for s in &sources {
        if let Source::Sql(sql) = s
            && !app::is_query(sql)
            && let Err(e) = app.run_sql(sql)
        {
            errors.push(format!("{sql}: {e}"));
        }
    }
    for s in sources.iter().rev() {
        let (what, res) = match s {
            Source::File(f) => (f, app.open(f)),
            Source::Sql(q) if app::is_query(q) => (q, app.run_sql(q)),
            Source::Sql(_) => continue,
        };
        if let Err(e) = res {
            errors.push(format!("{what}: {e}"));
        }
    }
    if restore_last && let Err(e) = app.restore_session(true) {
        errors.push(format!("--restore: {e}"));
    }
    if !errors.is_empty() {
        app.status = errors.join("  |  ");
        app.status_err = true;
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
