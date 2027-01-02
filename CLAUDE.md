# rustydata

Keyboard-driven terminal spreadsheet in Rust (ratatui) on DuckDB. User docs: README.md.

## Build and test

- NixOS: `nix-shell` first (gcc/g++ for the bundled DuckDB C++).
- `cargo build --release` for daily work (incremental, ~5 s after a Rust change). The first build of
  a profile compiles DuckDB's C++ (15-30 min); `.cargo/config.toml` caps it at 4 jobs (RAM).
- `cargo build --profile dist`: final optimized build. Only when asked: it recompiles DuckDB.
- `--no-default-features`: links DuckDB's official prebuilt libduckdb.so instead of compiling it.
- Nix package: `package.nix` (used by `default.nix` and `flake.nix`); `nix build` is a full build too.
- `cargo test --release`: end-to-end tests in a headless terminal (`src/tests/`, by topic). Ignored tests
  need the network (`-- --ignored`) or a big file (`RD_BENCH=file.csv ... bench`).
- `cargo clippy --release`: keep it at the current warnings (too-many-arguments, collapsible-if).

## Architecture

- `src/loader.rs`: a loader returns the SQL relation DuckDB reads (`read_csv(...)`, `ATTACH`...),
  never parses data. New format = one `Loader` in `registry()`.
- `src/engine.rs`: sheet tables, `Column` (a SQL expression: base column or `Expr`, plus cast and
  display format), `fetch` / `fetch_tolerant` (one rowid range per screen).
- `src/app/`: one file per topic (see README "Code"). `mod.rs` holds `App`; child modules add
  `impl App` blocks and reach each other's items through `use super::*` (`pub(super)` items).
- `src/svg.rs`: a terminal buffer as an SVG image (graphs saved with `s`, README screenshots).
- Graphs (`src/app/graph.rs`: settings `GraphOpts`, chart choice in `plot`, the queries;
  `graph/view.rs`: the `Graph` every chart is, with its shared frame, side panel, cursor keys and
  series pick; `graph/intervals.rs`: charts over time, zoom). A chart is a `Graph` with a `Body`
  (`Columns`, `Rows`, `Points`); set `drill` (the SQL condition of each group's rows, and the
  series expression) so `Enter` can open its rows. While a graph is shown, `App::key` sends keys
  to it first: `+ - Enter s` at App level, the rest to `Graph::key` (returns false: q/Esc close).
  Series colors: `COLORS` in graph.rs, gray beyond.
- Plugins (`src/plugin.rs`: the YAML format, tests and `check` (`--check-plugin`), repository
  `index.yaml`; `BUNDLED` = `bundled/*.yaml` compiled in, general ones only; `src/app/plugins.rs`:
  loading (plugins folder, bundled, file/URL, cache, repositories), commands, formats, plus
  categories `b` and time zone `zT`). Field-specific features (log parsers, decoding, IOCs) live in
  the plugins repository (`../rustydata_plugins`, the default `plugin_repos`; `rustydata
  --check-plugin .` there runs their tests), not in this one; they use an existing extension's
  functions when one has them (`extensions: [netquack]`) rather than hand-written regexes.
  Downloads go through DuckDB (`read_text`, httpfs): no HTTP crate.
  `update_plugins` at start (config `plugin_updates`) fills the cache: a repository is downloaded
  again only when its revision changed (GitHub: last commit via the API, files at that commit;
  else a hash of index.yaml; folders: always), state in `cache/repos.txt`. `offline` (config,
  --offline) stops every network use: `fetch_sql` refuses, DuckDB's extension autoinstall is off.
  Network reads use `http_timeout = 5`, no retries.
  Macros are created with `run_statement` (both connections, kept in `setup` for `.sql` replays).
  Plugin SQL: lambdas are `lambda x: ...` (DuckDB 2 refuses `x -> ...`); quote YAML values that
  contain `: `; every plugin carries `tests:` (samples of its formats). Opening a file tries the
  plugin formats first (`plugin_format`: -f, file names, then `detect` on its first lines), those
  of bundled and downloaded plugins not loaded yet included (`plugin::choose`): the specific formats
  in order, then the `generic: true` ones (syslog), so plugins can split formats freely. Check a
  repository folder against rustydata's opening rules: `RD_PLUGINS=../rustydata_plugins cargo test
  --release repo_files -- --ignored`.
- Sessions: `App::backup` (files.rs) writes every data sheet's script (`setup` + `sql_lines`) to
  `backup_dir/<time>_<pid>/` after each event of `run`, when they changed; `restore_session`
  (zR, --restore) replays them with `open_script`. Anything a sheet depends on must be in its
  `history` or in `setup`, or the backup does not replay.
- Times with a zone (TIMESTAMPTZ) display in DuckDB's `TimeZone` when the icu extension is loaded
  (it autoloads, and then uses the machine's zone): tests compare `epoch(...)`, not the text.

Invariants that everything relies on:

- Every sheet is a DuckDB table or view in a temporary working database. A table's `rowid` is
  0..n-1 in display order, plus the hidden boolean column `__rd_sel` (`engine::SEL`) for selection.
- Reordering or removing rows builds a new table (`CREATE TABLE AS ... ORDER BY`) via
  `replace_table` (undo snapshot + history); selections and cell edits are `UPDATE`s.
- Views have no rowid: read with LIMIT/OFFSET, `table.order()` instead of `ORDER BY rowid`.
  Commands declared `table(...)` (not `any(...)`) in commands.rs turn a view into a table first
  (`exec`). `Table::row(r)`, `cursor_value`, `rows_cond` hide the table/view difference.
- Every statement that changes a sheet goes into its `history` (shown by `Q`, saved as `.sql`).
- Heavy queries run through `bg()` on one long-lived worker connection; session settings (`SET`)
  must be run on both connections (`run_statement`).
- `data_gen` goes up on every data change; views are recounted when it moved (`draw_table`).
- Column names in user SQL go through `sqlparse::resolve_names` (DuckDB's parser), never by hand.

## Adding a command

1. Entry in `COMMANDS` (commands.rs): `any(keys, name, help)` if it works on a view as it is
   (only reads), else `table(...)`.
2. Place it in `MENU` (menu.rs); a test fails if a command is missing or appears twice.
3. Match arm in the right family: `cmd_move.rs`, `cmd_columns.rs`, `cmd_rows.rs` or
   `cmd_sheets.rs`; larger logic as a method in the topic file.
4. A prompt asks with `ask(label, init)`: give the label a kind in `history::history_key` (or use
   `ask_value` for a cell value, whose label names a column).
   Several settings: a list with `options_form` (`options.rs`), values to pick from in `choices`.
5. A test in `src/tests/<topic>.rs` driving keys with `T::keys` (`"Enter"`, `"^x"`, `"M-x"`, `"S-Left"`,
   `"Home"`, `"PgDn"`, `"S-Tab"`... are keys; other tokens are typed). A command that fails before its
   prompt leaves the typed text to run as commands: send only its key in that case. When the keys
   run out an open prompt is cancelled: `t.last_screen` is the screen just before (menus, lists,
   prompts); `t.screen()` / `t.buffer()` the screen after. `T::sized` for another terminal size.

## Screenshots

- `cargo test --release readme_screenshots -- --ignored` redraws `docs/screenshots/*.svg` (scenes in
  `src/tests/shots.rs`, on generated orders) and writes that sample as `orders.csv` at the root
  (git-ignored). Run it after a visible change, look at the images (`magick x.svg x.png`), commit
  them with the change. A new feature worth showing gets a scene and a README table cell.

## Conventions

- Smallest change that fully works; keep the module layout; comment only the why.
- Run the full test suite and clippy before saying something works; rebuild `target/release`.
  Commit only when the suite passes (check the result line, not just that it printed one).
- Multi-line edits: exact-match edits (the Edit tool), not regex replacements over large spans.
- Commits: author is the git config identity (GitHub noreply email). Never add a
  `Co-Authored-By` line or any AI attribution. No mention of other tools in code, docs or commits.
- Releases: bump `version` in Cargo.toml (semver), build (updates Cargo.lock), commit
  `vX.Y.Z: summary`, annotated tag `vX.Y.Z`, `git push origin master --tags` (remote is SSH).
- Never commit the big sample files at the root (`employees_*`, `orders.csv`): stage with
  `git add -A src README.md docs` (plus `CLAUDE.md`, `Cargo.*`, `.gitignore` when changed).
- License: MIT.
