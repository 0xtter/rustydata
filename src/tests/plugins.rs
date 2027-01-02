//! Plugins (bundled decode, ioc and logs; a plugin file), categories of rows, time zones.

use super::*;

/// Runs the loaded plugin command `name` (its answers typed after).
fn plugin_cmd(t: &mut T, name: &str, answers: &[&str]) {
    let (p, c) = t.app.plugins.iter().enumerate().find_map(|(p, pl)| pl.commands.iter().position(|c| c.name == name).map(|c| (p, c))).unwrap_or_else(|| panic!("no command {name}"));
    let mut keys: Vec<&str> = vec![];
    for a in answers {
        keys.extend([*a, "Enter"]);
    }
    // the answers wait in the input while the command asks
    t.input.borrow_mut().extend(keys.iter().flat_map(|k| if *k == "Enter" { vec![Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))] } else { k.chars().map(|ch| Event::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))).collect() }));
    t.app.run_plugin(p, c);
    t.app.draw();
}

#[test]
fn decode_plugin() {
    let mut t = T::new("decode");
    // "IEX" in UTF-16LE, base64: SQBFAFgA
    let p = t.file("d.csv", "b64,ps,url,hex,kv\naGVsbG8gd29ybGQ=,powershell.exe -nop -enc SQBFAFgA,a%20b%2Fc,0x6869,user=bob msg=\"a b\" n=3\nnot base64!,cmd.exe /c dir,plain,zz,none\n");
    t.app.open(&p).unwrap();
    t.app.load_plugin("decode").unwrap();
    assert!(t.app.status.contains("plugin decode"), "{}", t.app.status);
    for (col, cmd) in [("b64", "decode-base64"), ("ps", "decode-powershell"), ("url", "decode-url"), ("hex", "decode-hex"), ("kv", "parse-key-values")] {
        t.goto(col);
        plugin_cmd(&mut t, cmd, &[]);
        assert!(!t.app.status_err, "{cmd}: {}", t.app.status);
    }
    assert_eq!(t.strs("b64_b64"), ["hello world", "NULL"]);
    assert_eq!(t.strs("ps_ps"), ["IEX", "NULL"]);
    assert_eq!(t.strs("url_url"), ["a b/c", "plain"]);
    assert_eq!(t.strs("hex_hex"), ["hi", "NULL"]);
    assert_eq!(t.strs("kv_kv")[0], r#"{"user":"bob","msg":"a b","n":"3"}"#);
    // the macros are functions for any expression, and in the function palette
    t.keys(&["=", "round(entropy('aaaa'), 2) + round(entropy('abcd'), 2)", "Enter"]);
    assert_eq!(t.strs(&t.names()[t.sheet().cur_col].clone())[0], "2.0");
    t.keys(&["S-Space", "b64_utf16"]);
    let s = t.last_screen.borrow().clone().unwrap();
    let text: String = (0..s.area.height).map(|y| (0..s.area.width).map(|x| s[(x, y)].symbol()).collect::<String>()).collect();
    assert!(text.contains("PowerShell"), "the macro's help: {text}");
}

#[test]
fn ioc_plugin() {
    let mut t = T::new("ioc");
    let p = t.file("e.csv", "msg,ip\n\"beacon to evil.example.com (1.2.3.4) via hxxp://bad[.]org/x sha 0123456789abcdef0123456789abcdef\",10.1.2.3\nsaw cmd.exe and 256.1.1.1,8.8.8.8\nmail bob@corp.fr,192.168.0.9\n");
    t.app.open(&p).unwrap();
    t.app.load_plugin("ioc").unwrap();
    t.goto("msg");
    for cmd in ["extract-ips", "extract-domains", "extract-urls", "extract-hashes", "extract-emails"] {
        plugin_cmd(&mut t, cmd, &[]);
        assert!(!t.app.status_err, "{cmd}: {}", t.app.status);
        t.goto("msg");
    }
    assert_eq!(t.strs("msg_ips"), ["[1.2.3.4]", "[]", "[]"]);
    assert_eq!(t.strs("msg_domains"), ["[evil.example.com, bad.org]", "[]", "[corp.fr]"]);
    assert_eq!(t.strs("msg_urls")[0], "['http://bad.org/x']", "refanged");
    assert_eq!(t.strs("msg_hashes")[0], "[0123456789abcdef0123456789abcdef]");
    assert_eq!(t.strs("msg_emails")[2], "[bob@corp.fr]");
    // private addresses, a range, a list of indicators
    t.goto("ip");
    plugin_cmd(&mut t, "select-private-ips", &[]);
    assert_eq!(t.sheet().nsel, 2, "{}", t.app.status);
    t.keys(&["gu"]);
    plugin_cmd(&mut t, "select-in-range", &["10.0.0.0/8"]);
    assert_eq!(t.sheet().nsel, 1);
    t.keys(&["gu"]);
    let list = t.file("iocs.txt", "# feed\n8.8.8.8\r\nEVIL.example.com\n\n");
    plugin_cmd(&mut t, "select-ioc-equal", &[&list]);
    assert_eq!(t.sheet().nsel, 1, "{}", t.app.status);
    t.keys(&["gu"]);
    t.goto("msg");
    plugin_cmd(&mut t, "select-ioc-contains", &[&list]);
    assert_eq!(t.sheet().nsel, 1, "{}", t.app.status);
}

#[test]
fn log_formats() {
    let mut t = T::sized("logs", 160, 20);
    t.app.load_plugin("logs").unwrap();
    // a time with a zone as seconds since 1970 (its text depends on the time zone in use)
    let epoch = |t: &T| -> Vec<i64> {
        let sql = format!("SELECT CAST(epoch(time) AS BIGINT) FROM {}", t.sheet().table.q());
        let mut st = t.app.db.conn.prepare(&sql).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    let open = |t: &mut T, name: &str, text: &str| {
        let p = t.file(name, text);
        t.app.open(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!t.app.status_err, "{name}: {}", t.app.status);
    };
    open(&mut t, "auth.log", "Mar  1 10:00:00 srv sshd[123]: Failed password for invalid user admin from 1.2.3.4 port 50000 ssh2\nMar  1 10:00:05 srv sshd[124]: Accepted publickey for bob from 10.0.0.5 port 50001 ssh2: RSA SHA256:xx\nMar  1 10:01:00 srv sudo:      bob : TTY=pts/0 ; PWD=/home/bob ; USER=root ; COMMAND=/bin/cat /etc/shadow\n");
    assert_eq!(t.strs("event"), ["Failed", "Accepted", "COMMAND"]);
    assert_eq!(t.strs("user"), ["admin", "bob", "bob"]);
    assert_eq!(t.strs("src_ip"), ["1.2.3.4", "10.0.0.5", "NULL"]);
    assert_eq!(t.strs("command")[2], "/bin/cat /etc/shadow");
    assert!(t.strs("time")[0].ends_with("-03-01 10:00:00"), "{:?}", t.strs("time"));
    open(&mut t, "access.log", "1.2.3.4 - frank [10/Oct/2000:13:55:36 -0700] \"GET /a.gif HTTP/1.0\" 200 2326 \"http://x.com/s\" \"Mozilla/4.08\"\n5.6.7.8 - - [10/Oct/2000:14:00:00 +0000] \"POST /login HTTP/1.1\" 401 -\n");
    assert_eq!(t.strs("status"), ["200", "401"]);
    assert_eq!(t.strs("path"), ["/a.gif", "/login"]);
    assert_eq!(t.strs("user_agent"), ["Mozilla/4.08", "NULL"]);
    assert_eq!(epoch(&t)[0], 971211336, "2000-10-10 20:55:36 UTC");
    open(&mut t, "sec.evtx.jsonl", r##"{"Event":{"System":{"Provider":{"#attributes":{"Name":"Microsoft-Windows-Security-Auditing"}},"EventID":4624,"Level":0,"TimeCreated":{"#attributes":{"SystemTime":"2024-03-01T10:00:00.123456Z"}},"EventRecordID":1001,"Channel":"Security","Computer":"WS01"},"EventData":{"TargetUserName":"alice","IpAddress":"10.0.0.5","LogonType":3}}}
{"Event":{"System":{"EventID":{"#text":1,"#attributes":{"Qualifiers":0}},"TimeCreated":{"#attributes":{"SystemTime":"2024-03-01T10:00:01Z"}},"Channel":"Microsoft-Windows-Sysmon/Operational","Computer":"WS01"},"EventData":{"Image":"C:\\Windows\\System32\\cmd.exe","CommandLine":"cmd /c whoami"}}}
"##);
    assert_eq!(t.strs("event_id"), ["4624", "1"]);
    assert_eq!(t.strs("user"), ["alice", "NULL"]);
    assert_eq!(t.strs("logon_type"), ["3", "NULL"]);
    assert_eq!(t.strs("command_line"), ["NULL", "cmd /c whoami"]);
    assert_eq!(epoch(&t)[1], 1709287201, "2024-03-01 10:00:01 UTC");
    open(&mut t, "sys.journal.json", "{\"__REALTIME_TIMESTAMP\":\"1709287200000000\",\"_HOSTNAME\":\"srv\",\"SYSLOG_IDENTIFIER\":\"sshd\",\"_PID\":\"123\",\"PRIORITY\":\"6\",\"MESSAGE\":\"Accepted publickey for bob\"}\n");
    assert_eq!((t.strs("program"), epoch(&t)), (v(&["sshd"]), vec![1709287200]));
    open(&mut t, "audit.log", "type=USER_LOGIN msg=audit(1709287200.123:456): pid=1 uid=0 auid=1000 msg='op=login acct=\"root\" exe=\"/usr/sbin/sshd\" addr=1.2.3.4 res=failed'\n");
    assert_eq!((t.strs("type"), t.strs("event")), (v(&["USER_LOGIN"]), v(&["456"])));
    assert!(t.strs("fields")[0].contains(r#""exe":"/usr/sbin/sshd""#), "{:?}", t.strs("fields"));
    open(&mut t, "pfirewall.log", "#Version: 1.5\n#Fields: date time action protocol src-ip dst-ip src-port dst-port size tcpflags tcpsyn tcpack tcpwin icmptype icmpcode info path pid\n2024-03-01 10:00:00 DROP TCP 10.0.0.5 10.0.0.1 50000 445 52 S 123 0 64240 - - - RECEIVE 4\n");
    assert_eq!((t.strs("action"), t.strs("dst_port"), t.strs("direction")), (v(&["DROP"]), v(&["445"]), v(&["RECEIVE"])));
    open(&mut t, "ufw.log", "Mar  1 10:00:00 fw kernel: [12345.678] [UFW BLOCK] IN=eth0 OUT= MAC=aa SRC=1.2.3.4 DST=10.0.0.1 LEN=60 PROTO=TCP SPT=40000 DPT=22 SYN\nMar  1 10:00:01 fw kernel: something else\n");
    assert_eq!((t.strs("action"), t.strs("src_ip"), t.strs("dst_port")), (v(&["BLOCK"]), v(&["1.2.3.4"]), v(&["22"])));
    open(&mut t, "filter.log", "Mar  1 10:00:00 pfsense filterlog[123]: 5,,,1000000103,em0,match,block,in,4,0x0,,64,0,0,DF,6,tcp,60,1.2.3.4,10.0.0.1,40000,22,0,S,1,,64240,,mss\n");
    assert_eq!((t.strs("action"), t.strs("protocol"), t.strs("src_ip"), t.strs("dst_port")), (v(&["block"]), v(&["tcp"]), v(&["1.2.3.4"]), v(&["22"])));
    open(&mut t, "fortigate.log", "date=2024-03-01 time=10:00:00 devname=\"FG100\" type=\"traffic\" srcip=10.0.0.5 srcport=50000 dstip=8.8.8.8 dstport=53 action=\"deny\" service=\"DNS\"\n");
    assert_eq!((t.strs("device"), t.strs("action"), t.strs("dst_port"), t.strs("time")), (v(&["FG100"]), v(&["deny"]), v(&["53"]), v(&["2024-03-01 10:00:00"])));
    // a name no pattern knows: -f, as for the built-in readers
    t.app.opts.filetype = Some("syslog".into());
    open(&mut t, "box1.txt", "2024-01-02T03:04:05.123+01:00 h2 cron[9]: job done\nnot a syslog line\n");
    assert_eq!((t.strs("host"), t.strs("program"), t.strs("message")), (v(&["h2", "NULL"]), v(&["cron", "NULL"]), v(&["job done", "not a syslog line"])));
    t.app.opts.filetype = None;
    // a file named like a CSV stays a CSV
    open(&mut t, "messages.csv", "a,b\n1,2\n");
    assert_eq!(t.names(), ["a", "b"]);
}

#[test]
fn plugin_file_and_keys() {
    let mut t = T::with_csv("pluginfile");
    let yaml = "name: mine\nmacros:\n  - name: shout\n    args: [s]\n    sql: upper(s) || '!'\ncommands:\n  - name: shout-col\n    key: zK\n    column: shout({col})\n  - name: select-value\n    key: zJ\n    ask: [\"value: \"]\n    select: \"{col} = {1}\"\n  - name: same-city\n    key: gK\n    open: \"SELECT name FROM {table} WHERE city = {value} ORDER BY name\"\n";
    let p = t.file("mine.yaml", yaml);
    t.app.plugin_dir = Some(t.dir.clone());
    // by name in the plugins folder
    t.app.load_plugin("mine").unwrap();
    t.goto("name");
    t.keys(&["zK"]);
    assert_eq!(t.strs("name_shout-col"), ["ALICE!", "BOB!", "CAROL!", "DAVE!", "EVE!"]);
    t.goto("city");
    t.keys(&["zJ", "Lyon", "Enter"]);
    assert_eq!(t.sheet().nsel, 2, "{}", t.app.status);
    t.keys(&["gK"]);
    assert_eq!(t.strs("name"), ["alice", "carol"]);
    // loaded again from its file: replaced, not doubled
    t.app.load_plugin(&p).unwrap();
    assert_eq!(t.app.plugins.len(), 1);
    // the Ext menu lists it, and the palette its commands
    t.keys(&["q", " ", "shout-col"]);
    let s = t.last_screen.borrow().clone().unwrap();
    let text: String = (0..s.area.height).map(|y| (0..s.area.width).map(|x| s[(x, y)].symbol()).collect::<String>()).collect();
    assert!(text.contains("plugin mine"), "{text}");
    assert!(t.app.load_plugin("nope").unwrap_err().contains("decode, ioc, logs"));
}

#[test]
fn categories_of_rows() {
    let mut t = T::with_csv("cats");
    // a new category for the cursor row: the column appears, the row is colored
    t.keys(&["j", "b", "suspicious", "Enter"]);
    assert_eq!(t.strs("category"), ["NULL", "suspicious", "NULL", "NULL", "NULL"]);
    assert_eq!(t.names()[0], "category", "shown first");
    // selected rows (s selects and moves down): an existing category picked by a part of its name
    t.keys(&["gk", "s", "j", "s", "gb", "susp", "Up", "Enter"]);
    assert_eq!(t.strs("category"), ["suspicious", "suspicious", "suspicious", "NULL", "NULL"]);
    t.keys(&["gu", "gj", "b", "benign", "Enter"]);
    assert_eq!(t.strs("category")[4], "benign");
    assert_eq!(t.app.categories, ["suspicious", "benign"]);
    // each category its color: in the gutter and the category cell
    let buf = t.buffer();
    let gutter = |y: u16| (buf[(0, y)].symbol().to_string(), buf[(0, y)].fg);
    assert_eq!(gutter(2).0, "▌");
    assert_ne!(gutter(2).1, buf[(2, 6)].bg);
    assert_eq!(buf[(2, 2)].bg, gutter(2).1);
    // (none): out of the category; undo puts it back
    t.keys(&["b", "(none)", "Enter"]);
    assert_eq!(t.strs("category")[4], "NULL");
    t.keys(&["U"]);
    assert_eq!(t.strs("category")[4], "benign");
}

#[test]
fn utc_times() {
    let mut t = T::new("utc");
    let p = t.file("t.csv", "t\n2024-03-01 10:00:00\n2024-03-01T10:00:00+02:00\n");
    t.app.open(&p).unwrap();
    t.keys(&["z@"]);
    // without zT: shown in UTC; a written offset is kept
    assert_eq!(t.strs("t"), ["2024-03-01 10:00:00 +00", "2024-03-01 08:00:00 +00"]);
}

/// zT needs DuckDB's icu extension (downloaded once): `cargo test -- --ignored`.
#[test]
#[ignore]
fn time_zone() {
    let mut t = T::new("tz");
    let p = t.file("t.csv", "t\n2024-03-01 10:00:00\n");
    t.app.open(&p).unwrap();
    t.keys(&["z@"]);
    t.app.use_timezone("Europe/Paris").unwrap();
    t.app.draw();
    assert_eq!(t.strs("t"), ["2024-03-01 11:00:00 +01"]);
    t.keys(&["zT", "Asia/Tokyo", "Enter"]);
    assert_eq!(t.strs("t"), ["2024-03-01 19:00:00 +09"]);
}

#[test]
fn open_as_from_a_directory() {
    let mut t = T::new("openas");
    t.file("notes.txt", "first line, with a comma\nsecond\n");
    t.file("other.txt", "x\n");
    t.app.load_plugin("logs").unwrap();
    let dir = t.dir.to_string_lossy().into_owned();
    t.app.open(&dir).unwrap();
    // the cursor on notes.txt: O, a format from the list, no path to type
    let row = t.strs("name").iter().position(|n| n == "notes.txt").unwrap();
    t.app.sheets.last_mut().unwrap().cur_row = row as u64;
    t.keys(&["O", "lines", "Enter"]);
    assert_eq!(t.strs("line"), ["first line, with a comma", "second"], "{}", t.app.status);
    // the selected files, each as a sheet; a built-in reader too
    t.keys(&["q"]);
    let first = t.strs("name").iter().position(|n| n == "notes.txt").unwrap().min(t.strs("name").iter().position(|n| n == "other.txt").unwrap());
    t.app.sheets.last_mut().unwrap().cur_row = first as u64;
    t.keys(&["s", "s"]);
    let n = t.app.sheets.len();
    t.keys(&["O", "csv  (built", "Enter"]);
    assert_eq!(t.app.sheets.len(), n + 2, "{}", t.app.status);
}

#[test]
fn enter_recognizes_logs_by_their_content() {
    let mut t = T::new("detect");
    t.file("box1.txt", "Mar  1 10:00:00 srv sshd[1]: Failed password for root from 1.2.3.4 port 22 ssh2\nMar  1 10:00:01 srv CRON[2]: pam_unix(cron:session): session opened for user root\n");
    t.file("kernel.txt", "Mar  1 10:00:00 h systemd[1]: Started x.\nMar  1 10:00:01 h kernel: eth0 up\n");
    t.file("export.json", "{\"Event\":{\"System\":{\"EventID\":4688,\"TimeCreated\":{\"#attributes\":{\"SystemTime\":\"2024-03-01T10:00:00Z\"}}},\"EventData\":{\"CommandLine\":\"whoami\"}}}\n");
    t.file("web.out", "1.2.3.4 - - [10/Oct/2000:13:55:36 -0700] \"GET / HTTP/1.1\" 200 5\n");
    t.file("plain.csv", "a,b\n1,2\n");
    let dir = t.dir.to_string_lossy().into_owned();
    t.app.open(&dir).unwrap();
    let mut enter = |t: &mut T, name: &str| {
        let row = t.strs("name").iter().position(|n| n == name).unwrap();
        t.app.sheets.last_mut().unwrap().cur_row = row as u64;
        t.keys(&["Enter"]);
        let (status, cols) = (t.app.status.clone(), t.names());
        t.keys(&["q"]);
        (status, cols)
    };
    // the logs plugin loads itself for them
    let (s, cols) = enter(&mut t, "box1.txt");
    assert!(s.starts_with("read as authlog"), "{s}");
    assert!(cols.contains(&"src_ip".to_string()), "{cols:?}");
    assert!(t.app.plugins.iter().any(|p| p.name == "logs"));
    assert!(enter(&mut t, "kernel.txt").0.starts_with("read as syslog"));
    let (s, cols) = enter(&mut t, "export.json");
    assert!(s.starts_with("read as evtx-json") && cols.contains(&"command_line".to_string()), "{s} {cols:?}");
    assert!(enter(&mut t, "web.out").0.starts_with("read as access-log"));
    // anything else opens as before
    assert_eq!(enter(&mut t, "plain.csv").1, ["a", "b"]);
}
