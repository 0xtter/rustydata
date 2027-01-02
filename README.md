# rustydata

A keyboard-driven terminal spreadsheet in Rust, built on DuckDB.

    nix-shell                      # on NixOS: gives the C++ compiler the bundled DuckDB needs
    cargo build --release
    target/release/rustydata data.csv other.parquet 'logs/*.jsonl.gz' db.duckdb
    cat data.csv | target/release/rustydata
    target/release/rustydata --ascii data.csv     # plain ASCII drawing characters

## Screenshots

![A sheet: 900 orders from a CSV file, sorted by amount](docs/screenshots/sheet.svg)

| | |
|---|---|
| ![The menu](docs/screenshots/menu.svg) The menu (`F10`) | ![The command palette](docs/screenshots/palette.svg) The command palette (`Space`) |
| ![Frequency table](docs/screenshots/frequency.svg) Frequency of a column (`F`) | ![The columns sheet](docs/screenshots/columns.svg) The columns (`C`) |
| ![Rows over time by status](docs/screenshots/over-time.svg) Rows over time, one color per value (`.`) | ![Lines per region](docs/screenshots/lines.svg) A sum per week, one line per region (`z.`) |
| ![Bars per product](docs/screenshots/bars.svg) Aggregators per value of a key (`.`) | ![Distribution](docs/screenshots/distribution.svg) The distribution of a column (`.`) |
| ![Graph settings](docs/screenshots/settings.svg) The graph settings (`z.`) | ![An SQL query](docs/screenshots/sql.svg) Any SQL on the sheets (`X`) |
| ![One series picked](docs/screenshots/picked.svg) Overlaid bars, one series picked (`Tab`), zoomed in (`+`) | ![Categories](docs/screenshots/categories.svg) Rows in categories, each in its color (`b`) |

## Building

| Build | Command | Result |
|---|---|---|
| daily (quick rebuilds) | `cargo build --release` | `target/release/rustydata` |
| final, single binary (DuckDB compiled in) | `cargo build --profile dist` | `target/dist/rustydata` |
| final, no DuckDB compile (fast) | `RUSTFLAGS='-C link-arg=-Wl,-rpath,$ORIGIN' cargo build --profile dist --no-default-features` | `target/dist/rustydata` + `target/duckdb-download/*/*/libduckdb.so` |
| Nix package (final profile) | `nix build` (flake) or `nix-build` | `result/bin/rustydata` |

- The "no DuckDB compile" build uses DuckDB's official pre-built `libduckdb.so` (json, parquet and icu built in).
  Copy it next to `rustydata`: the binary loads it from its own folder.
- A build runs on the distro it was built on and newer ones, for the CPU it was built on
  (x86-64, arm64...). To run on another distro, build on the oldest one you need.
- Nix: `nix run github:0xtter/rustydata -- data.csv` without installing; in a NixOS or home-manager
  configuration, add the flake as an input and its `overlays.default`, then `pkgs.rustydata`.

## Features

- **Remote files and databases**: `rustydata s3://bucket/logs/2026.parquet`, `https://...csv`, `gs://`, `r2://`,
  `hf://`, `az://` (credentials from the usual chain: environment, `~/.aws` with `AWS_PROFILE`, `az login`);
  `postgres://user@host/db`, `mysql://...`, `md:db` attach the database. `quack://host:port` attaches a DuckDB
  served by another one (`quack_serve`); give its token with `--reader-opts "TOKEN '...'"` (and `DISABLE_SSL
  true` for a server without TLS), or a `CREATE SECRET (TYPE quack, TOKEN '...')` in `init.sql`. DuckDB installs the extension it
  needs on first use. A remote Parquet file opens as a view (only what is shown is fetched).
- **Queries from the command line**: `rustydata -q "FROM 's3://b/*.parquet' WHERE status >= 500"` opens
  the result as a sheet; `-q` is repeatable, and a statement (`ATTACH`, `SET`, `CREATE SECRET`) runs first.
- **Command palette**: `Space`, then a few letters of a command's name or description; `Enter` runs it.
- **Function palette**: `Shift+Space` (or `g Space`) does the same over every DuckDB function: a scalar one
  becomes a new column on the cursor column, an aggregate or table function a query. Most terminals send
  `Shift+Space` as a plain space; in kitty, add `map shift+space send_text all \x1b[32;2u` to `kitty.conf`.
- **Graphs**: `.` graphs the cursor column against the key columns (`!`): no key, its distribution (bins
  for numbers, most frequent values for text); a number or date key, points (x: the key; the other
  keys give one colored series per value); only text keys, bars of the column's aggregators (`+`, one series each; sum by
  default) per value. `g.` does it for every visible numeric column. Every graph looks the same: its
  title on top, its keys at the bottom, and a panel on the right with each series in its color and
  the values under the cursor (the bar, bin or interval: its label, where it ends, the total, each
  series' value and share). The arrows (`h`/`j`/`k`/`l`, `Home`/`End`) move the cursor, `PgUp`/`PgDn`
  scroll the panel when the series do not fit, `Tab`/`Shift-Tab` pick one series (in its color, the
  others in gray; `Esc` shows them all again), `Enter` opens the rows of the bar or interval under
  the cursor (of the picked series only, if one is picked) as a new sheet, and closing it (`q`) comes
  back to the graph; `s` saves the graph as an SVG image; `q` or `Esc` closes the graph. Eleven series get
  their own color, the ones beyond are gray (pick one to see it). Stacked bars are drawn in half
  lines, so a line can hold two series.
- **Over time** (interval charts): `.` on a date column shows the rows per interval (per hour, day,
  week... chosen to fit the width). With a date key (`!`), `.` on a text column splits each interval by
  its values, one color each (the most frequent ones, the rest as `(other)`); on a numeric column it
  shows its sum per interval (split by the other keys). A grid, a tick under each labeled interval,
  and a line with the highlighted date at the cursor show where each date is. `+` and `-` zoom: the
  next shorter or longer round interval (1 hour, 6 hours, 1 day, 7 days, 1 month..., or 1, 2, 5 times
  a power of ten for a number), the cursor staying on its date; more intervals than fit the width
  scroll with the cursor.
- **Graph settings**: `z.` shows them in a list first: chart (auto, distribution, bars, points,
  intervals), bins, bars shown and their order (value or label), series shown, points per series,
  dots or lines; for interval charts, the interval (`auto`, or `1 hour`, `day`, `7 days`, `month`...
  for a date, a number for a number), the value (count, sum, mean, min, max, median of the cursor
  column), drawn as stacked bars, overlaid bars (each series from 0, the smaller in front), 100% bars
  (each series' share) or lines (one color per series; the default for mean, min...), and
  cumulative (each interval adds up the ones before). They stay for `.` and `g.` until rustydata quits.
- **Regex**: `;` adds a column with the part of the cursor column matching a regex, `z;` one column per capture
  group (`(?P<name>...)` names it), `:` the column split on a regex (a list: `zM` unfurls it into rows); `g*` replaces a regex in the selected rows (`\1` for a group), `gz*` in
  every visible column. `z/` sets how every regex matches (search, select, column names too): case
  (auto: search and select ignore it, the others match it), `.` across line breaks (`s`), `^` `$` on
  each line (`m`), literal text. The prompt shows what is set, e.g. `search regex (i s):`.
- **Menu**: `Backspace` or `F10` (or Alt + the underlined letter, e.g. `Alt+o` for Sort). `^H`/`F1` lists every command.
  Entries with `›` open a submenu (`Enter` or `→`; `←` goes back). The **Ext** menu groups the
  loaded extensions' functions by extension, then by DuckDB's function category.
- **Prompt keys** (as in a shell): `Ctrl-A`/`Ctrl-E` start/end, `Ctrl-B`/`Ctrl-F` and `Alt-B`/`Alt-F`
  (or `Ctrl+←`/`Ctrl+→`) by char / word, `Ctrl-W` and `Alt-Backspace` cut the word before,
  `Alt-D` the word after, `Ctrl-U`/`Ctrl-K` to the start/end, `Ctrl-Y` pastes back, `Ctrl-T` swaps.
- **History**: in any prompt (SQL, new column, search...), `↑`/`↓` recall earlier entries of that
  prompt, listed in a window above it. `Ctrl-R` searches them (fzf-like: the letters in order):
  `↑`/`↓` choose, `Enter` puts the entry in the line, `Esc` goes back. Kept in
  `~/.local/state/rustydata/history` between runs. A prompt with two fields (`g*` regex and
  replacement) shows them on one line: `Tab`/`Shift+Tab` move between them.
- **Move columns**: `Shift+←`/`Shift+→` (or `H`/`L`).
- **Mouse**: the wheel scrolls, a click picks a cell or a column, opens a menu or runs one of its
  entries (`--no-mouse` leaves the mouse to the terminal, to select text).
- **Files**: with no file, rustydata lists the current directory: `Enter` opens a file or a folder,
  `zEnter` shows the reader settings first, in a list like `g^S`: delimiter, header row, quote, rows to
  skip, sample size, all as text, other DuckDB reader options (empty: DuckDB detects it).
  `o` opens a path, `zo` the path and the same settings in the list. Piped input is recognized as JSON, Parquet or CSV.
  `^S` saves (the format from the extension); `g^S` shows the settings in a list first: path, delimiter
  (`\t` for a tab), header, quote, text for empty cells and other DuckDB `COPY` options (`COMPRESSION gzip`...).
  `↑`/`↓` move, `Enter` edits one, `Enter` on "save" saves.
- **Columns**: `C` lists them, hidden ones last; `e` there changes a column's name, width, hidden or
  key (`hidden` → `false` shows it again), `Enter` goes to it (and shows it if hidden). `gv` shows
  all hidden columns; the header ends with `+N hidden` when some are.
- **Dates and formats**: `@` makes a column date and time (`YYYY-mm-dd hh:MM:ss`); `zf` sets a
  display format (strftime for dates, printf for numbers). Sorting, filters and saved files use the
  real values.
- **Time zones**: `zT` picks the time zone times are shown in (from the list of zones; DuckDB's icu
  extension is installed once for it). It applies to times with a zone (`TIMESTAMPTZ`: Windows events,
  access logs...); `z@` makes a column such a time, a time without a zone taken as UTC (one with an
  offset, `+02:00`, keeps it). `--timezone` or `timezone:` in config.yaml sets it at start.
- **Categories**: `b` puts the cursor row in a category, `gb` the selected rows: pick one from the list
  or type a new name (`(none)` takes them out). Each category has its color, in the left margin and in
  the `category` column the first use adds (a real column: `F` counts them, `z|` selects them, saving
  keeps them; `U` undoes).
- **Freeze**: `'` adds a frozen copy of the cursor column (its values computed once and stored, so
  they are not recomputed on every screen and can be edited), `z'` replaces the column by its frozen
  values. Cells whose expression fails are left empty.
- **Computed columns**: a cell whose expression fails shows the error (in red), the rest of the row
  is shown as usual. An expression giving several rows per row (`unnest(...)`) opens a new sheet
  with one row per value.
- **Column names in SQL**: in `=`, `z|` and `z\`, columns are named as shown (renamed, typed or
  computed ones too). In `X`, sheets are queried by name with their columns as shown:
  `SELECT name, qty FROM people`.
- **Keys**: `hjkl`, `[` `]` sort, `F` frequency, `s/t/u` select, `"` open selection,
  `e` edit, `Enter` dive, `^S` save, `q` quit...
- **SQL instead of Python**: `=` (new column) and `z|` (select where) take DuckDB SQL expressions.
- **See the SQL**: `Q` lists the DuckDB statements behind the current sheet; saving with `^S` to a
  `.sql` file writes them as a script that replays in any DuckDB. Opening that `.sql` file in rustydata
  brings the sheet back as it was shown.
- **Sessions kept**: after every change, the sheets of the session are written as `.sql` scripts in
  `~/.local/state/rustydata/sessions/<time>_<pid>/` (the last 30 sessions are kept). Quit by
  mistake or crashed: `rustydata --restore` reopens the last session's sheets in their order, `zR`
  (File menu) picks an earlier one. A file opened by a relative path is recorded by its full path,
  so the scripts replay from any folder (piped input cannot be replayed).
- **Run SQL**: `X` runs any SQL. A query (`SELECT`, `FROM`, `WITH`, `SUMMARIZE`...) opens as a sheet;
  other statements (`SET`, `ATTACH`, `LOAD`...) just run and are kept for `.sql` scripts.
- **Multiline**: `v` toggles rows that grow to show whole cell contents.
- **Frequency selection**: selecting rows (bins) in a frequency sheet (`F`) selects the rows they count
  in the sheet below, unselecting them unselects those rows; it stays when the frequency sheet is closed.
- **Unfurl** (`zM`): the cursor column into rows, in a new sheet: one row per item
  of a list or JSON array (`<col>_item`), or per key of a JSON object or struct (`<col>_key`,
  `<col>_value`), the other columns repeated.
- **JSON**: `(` expands a JSON column (or text holding JSON, a struct, a list) into one column per key
  or array position; repeat on the new columns to go deeper, `)` folds a level back. `zEnter` opens the cursor cell as a sheet:
  an object as key/value rows, an array as one row per element.
- **Clipboard**: `y`/`gy` copy rows, `zy` a cell; `p`/`P` paste rows, `zp` a cell,
  `gzp` into the selected rows. System clipboard: `Y` row, `gY` selected rows (the settings in a list, like `g^S`: format tsv,
  csv, json or Markdown table, delimiter, header...; `Enter` right away copies tab-separated), `zY` cell, `gzY` column of the selected rows; `zP`/`gzP` paste from it into the cell /
  selected rows. Uses wl-copy/wl-paste, xclip, xsel or pbcopy/pbpaste (else OSC 52 for copying);
  `RUSTYDATA_COPY` / `RUSTYDATA_PASTE` set other commands.
- **Functions**: the **Ext** menu (`Alt+x`) lists "all functions" and each extension's functions.
  `Enter` on a function goes back to your data with `=` already filled in, e.g. `upper("name")`
  for the column you were on. An aggregate opens an `X` query instead; a table function, `FROM f()`.

## Views or copies

Frequency bins and tables of database files open as **DuckDB views** by default (no data is
copied); selected rows open as a table by default. The other key gives the other kind:

| Opens | View | Table copy |
|---|---|---|
| selected rows | `z"` | `"` |
| a frequency bin | `Enter` (`g Enter` for all selected bins) | `zEnter` |
| a table of a `.duckdb`/`.sqlite` file | `Enter`, or opening a one-table file | `zEnter` |
| the whole sheet | | `g"` |

- A view costs no disk space: on a 10M-row file, a view of 5M rows adds 0 MB, a copy adds 55 MB.
- A view shows its source's current data: `z"` follows the source's selection (refreshed when you
  come back to it).
- A view can't hold a selection, an edit or a new row order. The first command that needs one
  (`s`, `e`, `[`, `d`...) turns the view into a table, and `U` goes back to the view.
- Files that are not tables already (csv, json...) are always loaded into a table. A view over
  them would re-read the file on every scroll.

## DuckDB extensions

Any core or [community](https://duckdb.org/community_extensions/list_of_extensions) extension works.
Its functions can then be used in `=` columns, `z|` conditions and `X` queries.

    target/release/rustydata -x netquack logs.csv      # load at start (repeatable)

- Inside the app: `zX` opens the list of every extension: core ones from DuckDB, community ones
  from DuckDB's published list (with last week's downloads). It shows whether each is installed and
  loaded. `Enter` installs and loads the one under the cursor, `g Enter` all selected ones; `/` searches.
  Offline, the list shows the core extensions only.
- Always loaded: put the statements in `~/.config/rustydata/init.sql`, for example
  `INSTALL netquack FROM community; LOAD netquack;`, or `SET` settings an extension needs.
- Example with netquack: `=` then `extract_domain(url)` adds a domain column; `F` on it counts domains.
- An extension must be built for the DuckDB version built in (2.0.1). `duckdb_geoip_rs` is published for
  it but was built for 2.0.0, so DuckDB refuses it until its author rebuilds it.
- **Colors** are the 16 ANSI colors only, so your terminal theme (Catppuccin, Gruvbox...) applies as is.

## Plugins

rustydata is a viewer: what a field needs on top (decoding, indicators, log parsers...) comes as
plugins. A plugin is a YAML file of DuckDB macros (functions and table functions), commands that use
them, and file formats. Three come with rustydata, loaded only when asked for:

- **decode**: base64 (`b64_text`), PowerShell `-EncodedCommand` (`powershell_enc`, UTF-16), hex,
  URL decoding, `key=value` pairs to JSON (`kv_json`, then `(` expands it), Shannon `entropy`.
- **ioc**, on DuckDB's [netquack](https://duckdb.org/community_extensions/extensions/netquack)
  extension (installed with the plugin): extract IPv4 and IPv6 addresses, domains (known top-level
  domains only), URLs (also defanged `hxxp`, `[.]`), MD5/SHA-1/SHA-256 hashes, emails (each a list
  column, `zM` makes rows); the type of an IP (public, private, cgnat...) and the registrable domain
  of a URL; select the rows matching an IOC list (a text file, one per line, `#` comments; equal to,
  or containing, one of them), private or public IPs, an IPv4 or IPv6 range. netquack's own
  functions (`ip_type`, `extract_domain`, `get_tranco_rank`...) are then in the function palette.
- **logs**: file formats. `Enter` (or `rustydata file`) opens a log with its parser by itself: by
  the file's name (`auth.log.2.gz`, `access.log`, `pfirewall.log`...), else by its first lines (a
  syslog, access log or Windows event export with any name); the plugin loads itself for it. Also
  or `-f NAME`, or `O` (a list of formats for the file under the cursor of a directory, or the
  selected files; also File > open as) or Ext > Plugins > logs > open as: `syslog`, `authlog` (sshd, sudo, PAM: event, user,
  source IP), `journal` (`journalctl -o json`), `auditd`, `access-log` (Apache/nginx), `evtx-json`
  (Windows event logs as JSON lines from `evtx_dump -o jsonl`: event id, user, IP, logon type,
  process, command line), `pfirewall` (Windows Firewall), `iptables` (ufw), `filterlog` (pfSense),
  `kv-log` (FortiGate and other `key=value` logs), `lines` (any text, one row per line). Each is a
  table macro too: `X` then `FROM read_authlog('/var/log/auth.log*')`.

Load one with `zL` (a list of the bundled ones and of `~/.config/rustydata/plugins/*.yaml`, or a
file), `-p NAME` on the command line, or `plugins: [logs, ioc]` in config.yaml. Its commands are in
the command palette (`Space`) and in Ext > Plugins; its functions in the function palette
(`Shift+Space`) and in any expression (`=`, `z|`, `X`). Saved `.sql` sessions create the macros again.

Writing one (`~/.config/rustydata/plugins/mine.yaml`, then `zL` or `plugins: [mine]`):

```yaml
name: mine
description: what it is for
extensions: [netquack]           # DuckDB extensions it needs (core, else community), loaded first
macros:                          # CREATE OR REPLACE MACRO name(args) AS sql (or AS TABLE table)
  - name: shout
    args: [s]
    sql: upper(s) || '!'
    help: shown in the function palette
  - name: read_mylog
    args: [path]
    table: SELECT * FROM read_csv(path, delim = '|', header = false)
commands:                        # one action each: column, select, open or run
  - name: shout-col
    key: zK                      # optional; keys of built-in commands are left out
    help: add a column with this column shouted
    column: shout({col})         # a new column, named by title
    title: "{colname}_shout"
  - name: select-value
    ask: ["value: "]             # answers: {1}, {2}... (as SQL strings)
    select: "{col} = {1}"        # select the rows where it holds
  - name: same-value
    open: "SELECT * FROM {table} WHERE {col} = {value}"   # a query, as a new sheet
formats:
  - name: mylog
    macro: read_mylog            # a table macro called with the path
    files: ["*.mylog", "mylog.*"]
    detect: '^\d{4}-\d{2}-\d{2}\|'          # or: a regex at least half of its first lines match
```

In commands, `{col}` is the cursor column (as SQL), `{colname}` its name, `{table}` the sheet,
`{value}` the cursor cell. A file whose extension a built-in reader knows (csv, json...) opens with a
format only when the pattern names that extension (`*.evtx.json`).

## Configuration

`~/.config/rustydata/config.yaml` (or `$XDG_CONFIG_HOME/rustydata/config.yaml`); every setting is optional and
the command line wins over it:

```yaml
ascii: false            # plain ASCII drawing (--ascii)
mouse: true             # false leaves the mouse to the terminal (--no-mouse)
extensions: [netquack]  # installed and loaded at start (-x)
sql:                    # statements run at start, after init.sql
  - SET threads = 4
keys:                   # your keys: key: command name (^H lists the names)
  "^F": search-all
  gx: function-palette
plugins: [logs, ioc]     # loaded at start (-p): bundled ones, files, or NAME.yaml in ~/.config/rustydata/plugins/
timezone: Europe/Paris  # times with a zone are shown in it (--timezone, zT)
```

Keys are written as rustydata names them: `^F` (Ctrl), `M-x` (Alt), `S-Space`, `F5`, and `g`/`z` prefixes
(`gx`). A mistake (unknown setting or command) shows at start; the rest still applies.

## How it works

```mermaid
flowchart LR
    subgraph Input
        F["files: csv, tsv, json/jsonl,<br/>parquet, xlsx, .gz, globs, URLs"]
        D["databases: .duckdb, .sqlite"]
        P["stdin"]
    end

    L["loader.rs<br/>picks a loader by extension or -f<br/>returns SQL only: read_csv(...), read_json(...),<br/>ATTACH ... READ_ONLY"]

    subgraph DuckDB["DuckDB working database (temporary file on disk)"]
        T1[("t1: loaded table<br/>rowid = display order<br/>+ hidden selection column")]
        T2[("t2: sorted / filtered /<br/>deleted / pasted copy")]
        T3[("t3: frequency, pivot,<br/>melt, join, describe")]
        V1[["v4: view<br/>selected rows, a frequency bin,<br/>an attached table (no copy)"]]
        E["extensions: LOAD netquack...<br/>(-x, zX, init.sql)"]
    end

    subgraph App["app.rs (terminal UI)"]
        S["sheet stack<br/>columns = SQL expressions<br/>(types, computed, expanded)"]
        K["keys and menu"]
        W["worker thread<br/>long queries with progress, ^C cancels"]
        V["screen<br/>fetches only visible rows:<br/>WHERE rowid BETWEEN top AND bottom"]
    end

    O["^S: COPY TO csv, tsv, json, parquet, xlsx, duckdb<br/>or the .sql script of the sheet"]

    F --> L
    D --> L
    P --> L
    L -- "CREATE TABLE t1 AS SELECT ... FROM reader" --> T1
    K --> S
    S -- "sort, delete, paste:<br/>CREATE TABLE t2 AS ... ORDER BY" --> W
    S -- "F, W, M, &, I" --> W
    W --> T2
    W --> T3
    S -- "select, edit:<br/>UPDATE in place" --> T1
    S -- "open selection, dive:<br/>CREATE VIEW" --> V1
    V1 -. "reads" .-> T1
    V1 -- "first edit, select or sort:<br/>becomes a table" --> T2
    E -. "functions usable in = / z| / X" .-> S
    T1 --> V
    T2 --> V
    T3 --> V
    V1 -- "LIMIT / OFFSET" --> V
    V --> S
    S --> O
```

- Nothing is parsed in Rust: DuckDB's readers do the loading, so every format DuckDB reads works the same way.
- Each sheet is a DuckDB table whose `rowid` runs 0..n-1 in display order. Scrolling anywhere in a
  100M-row table only reads the rows on screen.
- Operations that reorder or remove rows build a new table; selections and cell edits are `UPDATE`s.
  Undo keeps the previous table (up to 10 steps), so a step costs disk space, not time.
- Column types (`#` `%` `$` `@` `~`) and `=` columns are SQL expressions over the table, not copies of the data.
- The working database is a temporary file, so data larger than memory spills to disk. It is deleted on exit.

## Code

- `src/loader.rs`: the `Loader` trait and the built-in loaders. A new format is one `Loader` impl in `registry()`;
  it returns the SQL DuckDB should read (a format DuckDB cannot read can create a table itself and return its name).
- `src/engine.rs`: sheet tables, columns as SQL expressions, row fetching.
- `src/svg.rs`: a screen as an SVG image (graphs saved with `s`, the README screenshots).
- `src/plugin.rs`: plugin files (YAML: macros, commands, formats); `plugins/`: the bundled ones.
- `src/app/`: the terminal app, one file per topic:
  - `mod.rs`: the `App` state, main loop, key handling
  - `commands.rs`: the command table (keys, name, help, works on a view or not); `menu.rs`: the menu
    bar and its submenus; `exec.rs`: dispatches to the command families `cmd_move.rs`,
    `cmd_columns.rs`, `cmd_rows.rs`, `cmd_sheets.rs`
  - `sheet.rs`: a sheet (table, columns, cursor, row cache, layout); `draw.rs`: the screen and prompt;
    `line.rs`: the prompt line editor and fuzzy search; `history.rs`: prompt history; `mouse.rs`:
    clicks and the wheel; `options.rs`: the settings lists (save, copy, open, graph, regex) and what
    each makes of them; `graph.rs`: graphs (`graph/view.rs`: the frame, panel and keys they share;
    `graph/intervals.rs`: the charts over time)
  - `table_ops.rs`: background queries, new tables and views, undo
  - `edit.rs`: cells, rows, columns, selection, JSON expand, freeze; `derive.rs`: frequency, dive,
    pivot, melt, join, unfurl, functions
  - `sql.rs`: `X` and extensions; `sqlparse.rs`: column names in user SQL (DuckDB's parser);
    `files.rs`: open, save, directories, `.sql` scripts; `clipboard.rs`; `theme.rs`: colors and glyphs
  - `plugins.rs`: loading plugins, their commands and formats; categories of rows; the time zone
- `src/tests/`: end-to-end tests driving the app with keystrokes in a headless terminal, by topic.

## Tests

    cargo test --release
    RD_BENCH=big.csv cargo test --release bench -- --ignored --nocapture
    cargo test --release readme_screenshots -- --ignored     # the screenshots above (docs/screenshots/)

## License

MIT, see [LICENSE](LICENSE). The binary includes DuckDB, which is MIT licensed as well
(Copyright DuckDB Foundation); its notice ships with DuckDB's sources in the `duckdb` crate.
