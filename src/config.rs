//! `~/.config/rustydata/config.yaml` (or `$XDG_CONFIG_HOME/rustydata/config.yaml`):
//!
//! ```yaml
//! ascii: false           # plain ASCII drawing (like --ascii)
//! mouse: true            # false: leave the mouse to the terminal (like --no-mouse)
//! extensions: [netquack] # installed and loaded at start (like -x)
//! sql:                   # run at start, after init.sql
//!   - SET threads = 4
//! keys:                  # your keys: key: command name (^H lists them)
//!   "^F": search-all
//!   gx: function-palette
//! plugins: [decode, logs] # loaded at start: bundled ones by name, files, or NAME.yaml in
//!                        # ~/.config/rustydata/plugins/
//! timezone: Europe/Paris  # times with a zone are shown in it (like zT)
//! plugin_repos:           # where zL lists plugins from (URLs or folders with an index.yaml);
//!   - https://raw.githubusercontent.com/0xtter/rustydata_plugins/main   # the default
//! plugin_updates: start   # check the repositories at start (start), once a day (daily), or never
//! offline: false          # true: no network at all (no plugin updates, no extension downloads)
//! ```
//!
//! Options given on the command line win. Mistakes are reported at start, the rest still applies.

use yaml_rust2::{Yaml, YamlLoader};

#[derive(Default, Debug, PartialEq)]
pub struct Config {
    pub ascii: Option<bool>,
    pub mouse: Option<bool>,
    pub extensions: Vec<String>,
    pub sql: Vec<String>,
    /// (keys, command name), checked against the command table by the app.
    pub keys: Vec<(String, String)>,
    pub plugins: Vec<String>,
    pub timezone: Option<String>,
    /// None: the default repository.
    pub plugin_repos: Option<Vec<String>>,
    /// start, daily or never (None: start).
    pub plugin_updates: Option<String>,
    pub offline: Option<bool>,
}

/// Parses the file's text; the errors are about what could not be used.
pub fn parse(text: &str) -> (Config, Vec<String>) {
    let mut cfg = Config::default();
    let mut errors = vec![];
    let doc = match YamlLoader::load_from_str(text) {
        Ok(mut docs) if !docs.is_empty() => docs.remove(0),
        Ok(_) => return (cfg, errors),
        Err(e) => return (cfg, vec![e.to_string()]),
    };
    let Yaml::Hash(map) = doc else {
        if !matches!(doc, Yaml::Null) {
            errors.push("the file must be a list of `name: value` settings".into());
        }
        return (cfg, errors);
    };
    let strings = |v: &Yaml, name: &str, errors: &mut Vec<String>| -> Vec<String> {
        match v {
            Yaml::Array(a) => a.iter().filter_map(|x| scalar(x).or_else(|| { errors.push(format!("{name}: {x:?} is not a value")); None })).collect(),
            Yaml::Null => vec![],
            x => scalar(x).map(|s| vec![s]).unwrap_or_else(|| { errors.push(format!("{name}: a list is expected")); vec![] }),
        }
    };
    for (k, v) in &map {
        let key = scalar(k).unwrap_or_default();
        match key.as_str() {
            "ascii" | "mouse" | "offline" => match v.as_bool() {
                Some(b) if key == "ascii" => cfg.ascii = Some(b),
                Some(b) if key == "offline" => cfg.offline = Some(b),
                Some(b) => cfg.mouse = Some(b),
                None => errors.push(format!("{key}: true or false")),
            },
            "extensions" => cfg.extensions = strings(v, "extensions", &mut errors),
            "sql" => cfg.sql = strings(v, "sql", &mut errors),
            "plugins" => cfg.plugins = strings(v, "plugins", &mut errors),
            "plugin_repos" => cfg.plugin_repos = Some(strings(v, "plugin_repos", &mut errors)),
            "plugin_updates" => match scalar(v).as_deref() {
                Some(m @ ("start" | "daily" | "never")) => cfg.plugin_updates = Some(m.to_string()),
                _ => errors.push("plugin_updates: start, daily or never".into()),
            },
            "timezone" => match scalar(v) {
                Some(z) => cfg.timezone = Some(z),
                None => errors.push("timezone: a name such as UTC or Europe/Paris".into()),
            },
            "keys" => match v {
                Yaml::Hash(h) => {
                    for (k, c) in h {
                        match (scalar(k), scalar(c)) {
                            (Some(k), Some(c)) => cfg.keys.push((k, c)),
                            _ => errors.push(format!("keys: {k:?}: {c:?} is not `key: command`")),
                        }
                    }
                }
                Yaml::Null => {}
                _ => errors.push("keys: `key: command` lines are expected".into()),
            },
            other => errors.push(format!("unknown setting {other} (known: ascii, mouse, offline, extensions, sql, keys, plugins, plugin_repos, plugin_updates, timezone)")),
        }
    }
    (cfg, errors)
}

/// A YAML scalar as text (`yes`, `12`, `^F`...).
fn scalar(v: &Yaml) -> Option<String> {
    match v {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_settings_and_reports_mistakes() {
        let (c, e) = parse("ascii: true\nextensions: [netquack, spatial]\nsql:\n  - SET threads = 2\nkeys:\n  \"^F\": search-all\n  gx: function-palette\ncolour: red\nmouse: maybe\n");
        assert_eq!(c.ascii, Some(true));
        assert_eq!(c.mouse, None);
        assert_eq!(c.extensions, ["netquack", "spatial"]);
        assert_eq!(c.sql, ["SET threads = 2"]);
        assert_eq!(c.keys, [("^F".to_string(), "search-all".to_string()), ("gx".into(), "function-palette".into())]);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].contains("unknown setting colour") && e[1].contains("mouse"), "{e:?}");
        assert_eq!(parse(""), (Config::default(), vec![]));
        assert_eq!(parse("keys: [").1.len(), 1);
        assert_eq!(parse("extensions: netquack").0.extensions, ["netquack"]);
        let (c, e) = parse("plugins: [logs, ~/p.yaml]\ntimezone: Europe/Paris\n");
        assert_eq!((c.plugins, c.timezone.as_deref(), e.len()), (vec!["logs".to_string(), "~/p.yaml".into()], Some("Europe/Paris"), 0));
        assert_eq!(parse("plugin_repos: [https://x.org/p, ~/mine]\n").0.plugin_repos, Some(vec!["https://x.org/p".to_string(), "~/mine".into()]));
        assert_eq!(parse("plugin_repos: []\n").0.plugin_repos, Some(vec![]));
        let (c, e) = parse("offline: true\nplugin_updates: daily\n");
        assert_eq!((c.offline, c.plugin_updates.as_deref(), e.len()), (Some(true), Some("daily"), 0));
        assert_eq!(parse("plugin_updates: sometimes\n").1.len(), 1);
    }
}
