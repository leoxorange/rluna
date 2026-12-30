//! Exercise the actual CLI, library loader and ABI, including stack arguments.
use rluna::target::Target;
use std::{fs, path::Path, process::Command};

fn compile(input: &Path, output: &Path, flags: &[&str]) {
    let run = Command::new(env!("CARGO_BIN_EXE_lunac"))
        .arg(input)
        .args(flags)
        .arg("-o")
        .arg(output)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn shared_formats() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let source = root.join("shared-formats.luna");
    fs::write(&source, "add a b :: Int, Int -> Int = a + b\nscale x k bias :: Float, Int, Float -> Float = x * k + bias\n").unwrap();
    for (target, ext, magic) in [
        ("windows-x64", "dll", &b"MZ"[..]),
        ("macos-arm64", "dylib", &b"\xcf\xfa\xed\xfe"[..]),
        ("linux-x64", "so", &b"\x7fELF"[..]),
    ] {
        let output = root.join(format!("math.{ext}"));
        compile(
            &source,
            &output,
            &["--shared", &format!("--target={target}"), "--export=scale"],
        );
        let bytes = fs::read(output).unwrap();
        assert!(bytes.starts_with(magic));
        assert!(bytes.windows(6).any(|s| s == b"scale\0"));
        assert!(!bytes.windows(4).any(|s| s == b"add\0"));
        if ext == "so" {
            assert_eq!(&bytes[16..20], &[3, 0, 62, 0]);
            assert_eq!(u16::from_le_bytes(bytes[56..58].try_into().unwrap()), 4);
        }
        if ext == "dylib" {
            assert_eq!(bytes[12], 6);
        }
    }
}

#[test]
fn two_projects_call_by_address() {
    let Some(host) = Target::host() else { return };
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dyn-abi");
    fs::create_dir_all(&root).unwrap();
    let source = root.join("library.luna");
    fs::write(
        &source,
        r#"
add a b :: Int, Int -> Int = a + b
scale x k b :: Float, Int, Float -> Float = x * k + b
sum9 a b c d e f g h i :: Int, Int, Int, Int, Int, Int, Int, Int, Int -> Int =
    a + b + c + d + e + f + g + h + i
private x :: Int -> Int = x
"#,
    )
    .unwrap();
    let lib = root
        .join("test-abi")
        .with_extension(rluna::target::LibraryTarget::Native(host).extension());
    compile(&source, &lib, &["--shared", "--export=scale,sum9,add"]);
    let consumer = root.join("client.luna");
    fs::write(
        &consumer,
        r#"
main =
    lib = dyn_open (at args 0)
    if lib == 0 || dyn_symbol lib "private" != 0:
        exit 1
    add = dyn_symbol lib "add"
    scale = dyn_symbol lib "scale"
    sum9 = dyn_symbol lib "sum9"
    echo (dyn_call add 20 22)
    echo (dyn_float scale 2.5 4 0.25)
    echo (dyn_call sum9 1 2 3 4 5 6 7 8 9)
    dyn_close lib
"#,
    )
    .unwrap();
    let exe = root.join("client").with_extension(host.exe_extension());
    compile(&consumer, &exe, &["--emit=ir"]);
    let round = root.join("roundtrip").with_extension(host.exe_extension());
    compile(&exe.with_extension("lir"), &round, &[]);
    for binary in [exe, round] {
        let out = Command::new(binary).arg(&lib).output().unwrap();
        assert!(out.status.success(), "{:?}", out);
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
            "42\n10.25\n45\n"
        );
    }
}

#[test]
fn graphics_presentation_is_optional() {
    if Target::host() != Some(Target::WindowsX64) {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let exe = root.join("gui-fallback.exe");
    let source = root.join("gui-fallback.luna");
    fs::write(
        &source,
        r#"main =
    w = open_window "Presentation test" 360 240
    c = canvas_of w
    c.fill (rgb 17 32 48)
    present w
    echo (gui_gpu_active w.id)
    close_window w
"#,
    )
    .unwrap();
    compile(&source, &exe, &["--console"]);
    let out = Command::new(&exe)
        .env("LUNA_GUI_SOFTWARE", "1")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "false");
}

#[test]
fn private_functions_cannot_be_exported() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let source = root.join("visibility.luna");
    fs::write(
        &source,
        "_hidden x :: Int -> Int = x + 1\nvisible x :: Int -> Int = hidden x\n",
    )
    .unwrap();
    let output = root.join("visibility.dll");
    compile(&source, &output, &["--shared", "--target=windows-x64"]);
    let bytes = fs::read(&output).unwrap();
    assert!(bytes.windows(8).any(|s| s == b"visible\0"));
    assert!(!bytes.windows(7).any(|s| s == b"hidden\0"));
    for name in ["hidden", "_hidden"] {
        let run = Command::new(env!("CARGO_BIN_EXE_lunac"))
            .arg(&source)
            .args([
                "--shared",
                "--target=windows-x64",
                &format!("--export={name}"),
            ])
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(!run.status.success());
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            stderr.contains("cannot export private function"),
            "{stderr}"
        );
    }
}

#[test]
fn reject_ambiguous_or_managed_exports() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let source = root.join("invalid-export.luna");
    for program in [
        "identity x = x\n",
        "identity @s :: String -> Int = len s\n",
        "identity x :: Float -> Float = x\nidentity x :: Int -> Int = x\n",
    ] {
        fs::write(&source, program).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_lunac"))
            .arg(&source)
            .args(["--shared", "--export=identity"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("invalid export"));
    }
}

#[test]
fn linux_executable_and_glibc_abi() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let source = root.join("linux-runtime.luna");
    fs::write(
        &source,
        r#"
main =
    lib = dyn_open "libc.so.6"
    format = dyn_cstr "%.2f %ld %ld %ld %ld %.1f"
    buffer = dyn_alloc 128
    count = dyn_call (dyn_symbol lib "snprintf") buffer 128 format 2.25 10 20 30 40 1.5
    echo (dyn_text buffer)
    echo (at args 0)
    dyn_free buffer
    dyn_free format
    dyn_close lib
"#,
    )
    .unwrap();
    let exe = root.join("linux-runtime");
    compile(&source, &exe, &["--target=linux-x64"]);
    let bytes = fs::read(&exe).unwrap();
    assert_eq!(&bytes[..6], b"\x7fELF\x02\x01");
    assert_eq!(&bytes[16..20], &[3, 0, 62, 0]);
    assert_ne!(&bytes[24..32], &[0; 8]);
    if Target::host() == Some(Target::LinuxX64) {
        let run = Command::new(exe).arg("🌙").output().unwrap();
        assert!(run.status.success(), "{run:?}");
        assert_eq!(
            String::from_utf8(run.stdout).unwrap(),
            "2.25 10 20 30 40 1.5\n🌙\n"
        );
    }
}
