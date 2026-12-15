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
