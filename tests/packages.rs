use std::{fs, path::Path, process::Command};

fn lunac(dir: &Path, args: &[&str], ok: bool) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_lunac"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.success(), ok, "{args:?}: {log}");
    log
}

#[test]
fn offline_packages() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "offline-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let app = root.join("app");
    let lib = root.join("my lib");
    let util = root.join("util");
    for dir in [&app, &lib, &util] {
        fs::create_dir_all(dir).unwrap();
    }
    lunac(&util, &["pkg", "init", "util"], true);
    fs::write(util.join("util.luna"), "double n = n * 2\n").unwrap();
    lunac(&lib, &["pkg", "init", "calc", "1.0.0"], true);
    fs::write(
        lib.join("calc.luna"),
        "| util\nquad n = Result<Int, String> {value = util.double (util.double n)}\n",
    )
    .unwrap();
    fs::write(lib.join("private.luna"), "foo = 0\n").unwrap();
    lunac(&lib, &["pkg", "add", "../util"], true);
    assert!(lunac(&util, &["pkg", "add", "../my lib"], false).contains("cycle"));
    lunac(&app, &["pkg", "init", "app"], true);
    fs::write(app.join("main.luna"), "| calc\nshow @r :: Result<Int, String> -> Void = echo r.value\nmain = show (calc.quad 3)\n").unwrap();
    lunac(&app, &["pkg", "add", "../my lib"], true);
    assert!(lunac(&app, &["pkg", "list"], true).contains("calc 1.0.0"));
    lunac(&app, &["pkg", "pack", "dist"], true);
    lunac(&app, &["pkg", "pack", "dist"], false);
    let dist = app.join("dist");
    assert!(!dist.join("vendor/calc/private.luna").exists());
    fs::write(util.join("luna.pkg"), "util 0.2.0\n").unwrap();
    assert!(lunac(&app, &["pkg", "list"], false).contains("expected util 0.1.0"));
    lunac(&app, &["pkg", "remove", "calc"], true);
    assert!(lunac(&app, &["pkg", "list"], true).is_empty());
    if rluna::target::Target::host().is_some() {
        assert_eq!(lunac(&dist, &["main.luna", "-r"], true).trim(), "12");
    } else {
        lunac(&dist, &["main.luna", "--target=windows-x64"], true);
    }
}
