use std::process::Command;

#[test]
fn help_version_and_invalid_startup() {
    let run = |arg| {
        Command::new(env!("CARGO_BIN_EXE_booru-cli"))
            .arg(arg)
            .output()
            .unwrap()
    };
    let help = run("--help");
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains(r#""command":"posts.search""#)
    );
    let version = run("--version");
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("booru-cli ", env!("CARGO_PKG_VERSION"))
    );
    let invalid = run("bad-command");
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    assert!(!invalid.stderr.is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn online_browsing_and_queue_commands_use_only_config_and_cache_before_downloading() {
    use serde_json::{Value, json};
    use std::{fs, io::Write, process::Stdio};
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config/boorur");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.json"), r#"{"ratings":["safe"]}"#).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_booru-cli"))
        .args(["session", "--online"])
        .env("XDG_CONFIG_HOME", root.path().join("config"))
        .env("XDG_CACHE_HOME", root.path().join("cache"))
        .env("XDG_DATA_HOME", root.path().join("data"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let commands = [
        json!({"command":"ratings.get"}),
        json!({"command":"site.open","site":"yande.re"}),
        json!({"command":"tags.suggest","prefix":"空"}),
        json!({"command":"site.open","site":"danbooru"}),
        json!({"command":"ratings.set","ratings":"default"}),
        json!({"command":"posts.search","tags":["a","b","c"],"size":1,"page":1}),
        json!({"command":"site.open","site":"other"}),
        json!({"command":"queue.status"}),
        json!({"command":"queue.add","selection":1}),
        json!({"command":"queue.retry","job_id":1}),
        json!({"command":"queue.cancel","job_id":1}),
        json!({"command":"download.one","selection":1}),
    ];
    let mut input = child.stdin.take().unwrap();
    for (n, mut command) in commands.into_iter().enumerate() {
        command["id"] = json!(n);
        writeln!(input, "{command}").unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies: Vec<Value> = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter::<Value>()
        .map(Result::unwrap)
        .filter(|v| v.get("id").is_some())
        .collect();
    assert_eq!(replies.len(), 12);
    for (n, reply) in replies.iter().enumerate() {
        assert_eq!(reply["id"], n);
        assert_eq!(reply["version"], 1);
    }
    assert_eq!(replies[0]["result"]["ratings"], json!(["safe"]));
    assert_eq!(replies[1]["result"]["site"], "yande.re");
    assert_eq!(replies[2]["result"]["suggestions"], json!([]));
    assert_eq!(replies[3]["result"]["site"], "danbooru");
    assert_eq!(replies[4]["result"]["ratings"], "default");
    assert_eq!(replies[5]["error"]["code"], "limit_exceeded");
    assert_eq!(replies[6]["error"]["code"], "unknown_site");
    assert_eq!(replies[7]["result"], json!({"jobs":[]}));
    for (reply, code) in replies[8..].iter().zip([
        "unknown_selection",
        "unknown_job",
        "unknown_job",
        "unknown_selection",
    ]) {
        assert_eq!(reply["error"]["code"], code);
    }
    assert!(root.path().join("cache/boorur/cache.sqlite3").is_file());
    assert!(!root.path().join("cache/boorur/offline").exists());
    assert!(!root.path().join("data").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn gui_edits_never_change_terminal_ratings() {
    use booru_core::{Rating, SiteId};
    use booru_storage::{AppPaths, PreferenceStore};
    use serde_json::{Value, json};
    use std::{fs, io::Write, process::Stdio};

    for (legacy, expected) in [
        (None, json!("default")),
        (Some(r#"{"ratings":[]}"#), json!([])),
    ] {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        let paths = AppPaths::new(
            base.join("config/boorur"),
            base.join("data/boorur"),
            base.join("cache/boorur"),
        );
        if let Some(input) = legacy {
            fs::create_dir_all(paths.config_dir()).unwrap();
            fs::write(paths.config_file(), input).unwrap();
        }
        let check = || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_booru-cli"));
            command.arg("session");
            if !cfg!(feature = "offline") {
                command.arg("--online");
            }
            // No site is opened. Only the local session policy is queried.
            let mut child = command
                .env("XDG_CONFIG_HOME", base.join("config"))
                .env("XDG_CACHE_HOME", base.join("cache"))
                .env("XDG_DATA_HOME", base.join("data"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"{\"id\":1,\"command\":\"ratings.get\"}\n")
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(reply["result"]["ratings"], expected);
        };
        check();
        let mut gui = PreferenceStore::open(&paths).unwrap();
        gui.apply(0, |p| {
            p.set_ratings(
                &SiteId::new("danbooru").unwrap(),
                Some([Rating::General].into()),
            )
        })
        .unwrap();
        check();
        fs::write(paths.gui_file(), "{").unwrap();
        check();
        assert_eq!(
            fs::read_to_string(paths.config_file()).ok().as_deref(),
            legacy
        );
    }
}
