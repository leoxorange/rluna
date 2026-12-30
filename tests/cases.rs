//! End-to-end tests: compile every `tests/cases/*.luna` for the host, run
//! the executable and compare its stdout with `<name>.out` (and stderr with
//! `<name>.err`, in which case the program must exit with code 1).
//! A case may give the program its input in `<name>.in` and its arguments,
//! one per line, in `<name>.args`, where `$OUT` is a folder for the files
//! it writes.
//!
//! Each program is also compiled a second time from its own emitted `.lir`,
//! which checks that the IR printer and parser round-trip.
//!
//! A case can also be a hand-written `tests/cases/*.lir` program, for
//! testing the runtime directly; it is compiled once, as written.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rluna::diag::SourceFile;
use rluna::driver::{self, Input, Options};
use rluna::target::Target;

/// Cases named `window_*` open windows, so they only run where the host
/// can open them (`Target::gui`). Cases named `macos_*` test the macOS OS
/// layer itself, so they only run on macOS.
fn runs_here(case: &Path) -> bool {
    let name = case.file_stem().unwrap().to_string_lossy();
    if name.starts_with("macos_") {
        return Target::host() == Some(Target::MacosArm64);
    }
    !name.starts_with("window_") || Target::host().is_some_and(Target::gui)
}

fn out_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cases");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Reads linked files below `tests/cases` (`| links/geometry`).
fn case_file(path: &str) -> Option<String> {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/cases")
            .join(path),
    )
    .ok()
}

/// What a case gives the program it runs: `<name>.in` and `<name>.args`.
fn case_inputs(luna: &Path) -> (Vec<u8>, Vec<String>) {
    let input = std::fs::read(luna.with_extension("in")).unwrap_or_default();
    let out = out_dir().display().to_string();
    let args = std::fs::read_to_string(luna.with_extension("args"))
        .unwrap_or_default()
        .lines()
        .map(|a| a.replace("$OUT", &out))
        .collect();
    (input, args)
}

fn run_exe(
    exe: &[u8],
    path: &Path,
    (input, args): &(Vec<u8>, Vec<String>),
) -> (String, String, i32) {
    driver::write_executable(path, exe).unwrap();
    let mut child = Command::new(path)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A program may end without reading all of its input.
    let _ = child.stdin.take().unwrap().write_all(input);
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
        out.status.code().unwrap_or(-1),
    )
}

fn check_case(luna: &Path) -> Result<(), String> {
    let name = luna.file_stem().unwrap().to_string_lossy().to_string();
    let is_lir = luna.extension().is_some_and(|e| e == "lir");
    let read = |ext: &str| {
        std::fs::read_to_string(luna.with_extension(ext))
            .ok()
            .map(|s| s.replace("\r\n", "\n"))
    };
    let expected_out = read("out").ok_or_else(|| format!("{name}: missing .out file"))?;
    let expected_err = read("err");

    let src = SourceFile::new(
        luna.display().to_string(),
        std::fs::read_to_string(luna).unwrap(),
    );
    let opts = Options {
        want_asm: true,
        name: &name,
        files: Some(&case_file),
        ..Options::default()
    };
    let input = if is_lir {
        Input::Lir(&src.text)
    } else {
        Input::Luna(&src)
    };
    let artifacts = driver::compile(input, &opts)
        .map_err(|e| format!("{name}: compile error:\n{}", e.message))?;

    let check = |label: &str, (out, err, code): (String, String, i32)| -> Result<(), String> {
        if out != expected_out {
            return Err(format!(
                "{name} ({label}): stdout differs\n--- expected\n{expected_out}--- actual\n{out}"
            ));
        }
        match &expected_err {
            Some(e) if *e != err || code != 1 => Err(format!(
                "{name} ({label}): expected exit 1 with stderr\n{e}\ngot exit {code} with stderr\n{err}"
            )),
            None if code != 0 || !err.is_empty() => Err(format!(
                "{name} ({label}): expected success, got exit {code}\n{err}"
            )),
            _ => Ok(()),
        }
    };

    let dir = out_dir();
    let exe_path = |stem: String| dir.join(stem).with_extension(opts.target.exe_extension());
    let inputs = case_inputs(luna);
    check(
        "luna",
        run_exe(
            artifacts.exe.as_ref().unwrap(),
            &exe_path(name.clone()),
            &inputs,
        ),
    )?;
    if is_lir {
        return Ok(());
    }

    let ir = artifacts.ir.unwrap();
    let again = driver::compile(Input::Lir(&ir), &Options::default())
        .map_err(|e| format!("{name}: emitted IR does not compile:\n{}", e.message))?;
    check(
        "lir",
        run_exe(
            again.exe.as_ref().unwrap(),
            &exe_path(format!("{name}-lir")),
            &inputs,
        ),
    )?;
    Ok(())
}

#[test]
fn cases() {
    if Target::host().is_none() {
        eprintln!("skipped: no target runs on this system");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "luna" || e == "lir"))
        .filter(|p| runs_here(p))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    let failures: Vec<String> = files.iter().filter_map(|f| check_case(f).err()).collect();
    if !failures.is_empty() {
        panic!(
            "{} of {} case(s) failed:\n\n{}",
            failures.len(),
            files.len(),
            failures.join("\n\n")
        );
    }
}

#[test]
fn standard_library_helpers_are_file_private() {
    for name in [
        "sequence_get",
        "merge_runs",
        "key_position",
        "gui_same",
        "gui_window_open",
        "gui_pick",
        "gui_draw",
        "task_defer",
        "task_status",
    ] {
        let src = SourceFile::new("main.luna", format!("main = echo {name}\n"));
        let err = driver::compile(Input::Luna(&src), &Options::default())
            .err()
            .unwrap();
        assert!(
            err.message
                .contains(&format!("cannot find symbol `{name}`")),
            "{}",
            err.message
        );
    }
    for (module, name) in [
        ("fs", "inspect"),
        ("path", "last_at"),
        ("json", "parse_one"),
        ("http", "socket_reader"),
        ("math", "quarter_turns"),
    ] {
        for link in [
            format!("| {module}#{name} > f\nmain = echo 1"),
            format!("| {module} > m\nmain = echo m.{name}"),
        ] {
            let src = SourceFile::new("main.luna", link);
            let opts = Options {
                files: Some(&|_| None),
                ..Options::default()
            };
            let err = driver::compile(Input::Luna(&src), &opts).err().unwrap();
            assert!(
                err.message
                    .contains(&format!("function `{name}` is private")),
                "{}",
                err.message
            );
        }
    }
}

#[test]
fn compile_errors() {
    let cases = [
        (
            "same<T> a b :: T, T -> T = a\nmain = echo same 1 \"x\"",
            "inconsistent type for `T`",
        ),
        (
            "wrong<T> x :: T -> [T] = x\nmain = echo wrong 1",
            "expected an array",
        ),
        (
            "trail Box<T>:\n    value :: T\nmain = echo Box<Int,String> {value = 1}",
            "expected 1 type arguments",
        ),
        (
            "sum a b :: numeric, numeric -> numeric = a + b\nmain = sum \"hello\" 5",
            "argument 1 of `sum` must be Numeric",
        ),
        ("main = echo missing", "SymbolNotFoundError"),
        (
            "main =\n    over",
            "`over` leaves a loop, but this is not inside a `loop`",
        ),
        (
            "main =\n    loop i in [0..3]:\n        echo [jump | x in [0..3]]",
            "`jump` goes on with a loop's next round, but this is not inside a `loop`",
        ),
        ("main =\n    xs = [0..infinite]\n    echo len xs", "len"),
        (
            "main =\n    echo [x | x in [0..infinite]]",
            "a lazy sequence may never end",
        ),
        (
            "choose flag = check flag:\n    true -> [0..infinite];\n    false -> [x + 0.5 | x in [0..infinite]]\nmain = echo take 2 (choose true)",
            "incompatible sequence element types",
        ),
        (
            "forever n = forever (n + 1)\nmain = echo [x | x in forever 0]",
            "cannot infer the iterable type of this generator",
        ),
        (
            "take s = s\nmain =\n    s = \"a\"\n    loop i in [0..3]:\n        take s\n        if i == 1:\n            over\n        s = \"b\"",
            "so after the loop it would have no value; give `s` a new value before this `over`",
        ),
        (
            "take s = s\nmain =\n    s = \"a\"\n    loop i in [0..3]:\n        take s\n        if i == 1:\n            jump\n        s = \"b\"",
            "give `s` a new value before this `jump`",
        ),
        ("foo = 1", "no `main` function"),
        (
            "main = check 3:\n    1 -> echo \"a\"",
            "needs an `else` branch",
        ),
        (
            "main = echo (\"a\" - 1)",
            "operator `-` cannot be applied to String and Int",
        ),
        (
            "main = echo 1 2",
            "`echo` is called with 2 argument(s), but it takes 1",
        ),
        (
            "main =\n    loop i, x in [5, 6]:\n        i = \"s\"",
            "`i` is the variable of a loop and must stay an int",
        ),
        (
            "main =\n    echo [s | s in [\"a\"], n in [0..2]]",
            "`s` is moved in a list comprehension",
        ),
        // an error inside the standard library points into std.luna
        ("main = echo sum [\"a\", \"b\"]", "--> std.luna:"),
        (
            "main = echo [x | x in [1, 2], x]",
            "a condition in a list comprehension must be a boolean",
        ),
        (
            "f x = x\nf x y = x\ng x = x\ng x y = y\nmain = echo f g 1 2",
            "the arguments of `echo` can be grouped in more than one way",
        ),
        (
            "main = echo ([\"a\"] ** [1])",
            "`**` multiplies two arrays of numbers",
        ),
        (
            "main = echo [ret 1 | x in [0..3]]",
            "`ret` cannot leave the function from inside a list comprehension",
        ),
        (
            "f x :: int -> int =\n    ret \"s\"\nmain = echo (f 1)",
            "the function is declared to return Int",
        ),
        ("PI = 3\nmain = echo PI", "`PI` is a built-in constant"),
        (
            "native now :: Int\nmain = echo now",
            "only the standard library can declare native functions",
        ),
        (
            "main = print read_line",
            "argument 1 of `print` is String?, which may be void",
        ),
        (
            "trail F:\n    x :: Int = 1\nf a :: F? -> Int = 1\nmain = echo (f void)",
            "`F?` cannot be written yet",
        ),
        (
            "f x :: Int -> Int? = \"s\"\nmain = echo (f 1)",
            "`f` is declared to return Int?",
        ),
        (
            "main = echo (len 5)",
            "no definition of `len` accepts arguments of type (Int)",
        ),
        (
            "main = echo (head [1] [2])",
            "`head` is called with 2 argument(s)",
        ),
        (
            "main = echo [1, \"a\"]",
            "the elements of an array must all have the same type",
        ),
        (
            "main = echo ([1] ++ [\"a\"])",
            "`++` joins arrays whose elements have the same type",
        ),
        (
            "main =\n    s = \"x\"\n    echo [s | i in [0..3]]",
            "`s` is moved in a list comprehension",
        ),
        (
            "main =\n    if 5:\n        echo 1",
            "the condition of `if` must be a Boolean, but this is Int",
        ),
        (
            "main =\n    if true:\n        y = 1\n    echo y",
            "cannot find symbol `y`",
        ),
        (
            "f n :: Int -> Int = if n > 0:\n    1\nmain = echo (f 1)",
            "`f` is declared to return Int, but this is Int?",
        ),
        (
            "main =\n    if true: echo 1",
            "the block of `if` goes on the following lines",
        ),
        ("main =\n    if true:\n    echo 1", "`if` has no block"),
        (
            "main =\n    if true:\n        echo 1\n        else:\n        echo 2",
            "this `else` belongs to no `if`",
        ),
        (
            "main =\n    t = 0\n    echo [(if x > 1:\n        t = x\n    else:\n        0) | x in [1, 2]]",
            "a list comprehension cannot give `t` a new value",
        ),
        (
            "main =\n    s = \"a\"\n    if true:\n        t = s\n    echo s",
            "`s` is used after its value was moved",
        ),
        (
            "trail A:\n    x :: Int\ntrail B:\n    y :: Int\nmain = echo (if true:\n    A {x = 1}\nelse:\n    B {y = 2})",
            "the blocks of this `if` give A and B",
        ),
        (
            "main = echo (7.5 % 2)",
            "operator `%` cannot be applied to Float and Int",
        ),
        (
            "trail Box follow Numeric:\n    x :: Int\n    add @other :: Self -> Self = Box {x = x}\n    sub @other :: Self -> Self = Box {x = x}\n    mul @other :: Self -> Self = Box {x = x}\n    div @other :: Self -> Self = Box {x = x}\n    compare @other :: Self -> Int = 0\n    textualize = \"box\"\nmain = echo (Box {x = 1} % Box {x = 2})",
            "`%` on `Box` values calls its `mod @other :: Self -> Self`",
        ),
        (
            "main = echo ([1, 2] !! \"a\")",
            "the position in `!!` must be an int",
        ),
        (
            "f n = check n:\n1 -> 1;\nelse -> 2\nmain = echo (f 1)",
            "the arms of a `check` go on the following lines",
        ),
        (
            "f n = check n: 1 -> 1; else -> 2\nmain = echo (f 1)",
            "the arms of a `check` go on the following lines",
        ),
        (
            "f n = check n:\n    1 -> 1; else -> 2\nmain = echo (f 1)",
            "expected another arm of the `check` after `;`",
        ),
        (
            "f a b = check a:\n    true -> check b:\n        true -> 1;\n        false -> 2;\n    false -> 3\nmain = echo (f true true)",
            "the last arm of a `check` has no `;` after it",
        ),
        (
            "f n = check n:\n    1 -> 1\n    else -> 2\nmain = echo (f 1)",
            "expected `;` after this arm",
        ),
        (
            "f n = check n:\n    else -> 1;\n    1 -> 2\nmain = echo (f 1)",
            "the `else` branch must be the last branch",
        ),
        (
            "main =\n    s = \"x\"\n    loop i in [0..3]:\n        y = s\n    echo 1",
            "`s` is moved in this loop",
        ),
        (
            "main =\n    s = \"x\"\n    y = s\n    loop i in [0..3]:\n        s = \"new\"\n    echo 1",
            "`s` gets a value in this loop, but it was moved before the loop",
        ),
        (
            "main =\n    loop i in [0..2]:\n        inner = i\n    echo inner",
            "cannot find symbol `inner`",
        ),
        (
            "main =\n    loop i in [0..2]:\n    echo 1",
            "this loop has no body",
        ),
        (
            "main =\n    loop i in [0..2.5]:\n        echo i",
            "the end of a range must be an int",
        ),
        (
            "main =\n    loop x in [0..5]:\n        x = \"s\"",
            "`x` is the variable of a loop and must stay an int, but this is String",
        ),
        (
            "main =\n    loop x in [0..2]:\n        loop y in [0..2]:\n            x = 2.5",
            "`x` is the variable of a loop and must stay an int, but this is Float",
        ),
        // borrowing: what is borrowed cannot be given away or changed
        (
            "f @a = a\nmain = echo (f \"x\")",
            "`a` is borrowed (`@a`): its value still belongs to the caller, so it cannot be given away",
        ),
        (
            "f @a = [a]\nmain = echo (f \"x\")",
            "`a` is borrowed (`@a`)",
        ),
        (
            "f @a =\n    a = \"y\"\n    a\nmain = echo (f \"x\")",
            "`a` is borrowed, so it cannot get a new value",
        ),
        (
            "main =\n    a = [\"x\"]\n    y = a !! 0\n    echo y",
            "this is an element still inside `a`",
        ),
        (
            "main =\n    a = [\"x\"]\n    echo [a !! 0]",
            "this is an element still inside `a`",
        ),
        (
            "f @x y = x + y\nmain =\n    s = \"x\"\n    echo (f s s)",
            "`s` is moved here while it is borrowed",
        ),
        (
            "g a = a\nmain =\n    a = \"x\"\n    echo (a == g a)",
            "`a` is moved here while it is borrowed",
        ),
        (
            "main =\n    a = [\"x\"]\n    loop w in @a:\n        b = a\n    echo 1",
            "`a` is moved here while it is borrowed",
        ),
        (
            "main =\n    a = [\"x\"]\n    loop w in @a:\n        a = [\"y\"]\n    echo 1",
            "`a` gets a new value here while it is borrowed",
        ),
        (
            "main =\n    a = [\"x\"]\n    loop w in @a:\n        w = \"z\"\n    echo 1",
            "`w` is borrowed, so it cannot get a new value",
        ),
        (
            "main =\n    a = [\"x\"]\n    loop w in @a:\n        b = w\n    echo 1",
            "`w` is an element borrowed from what the loop goes through",
        ),
        (
            "main =\n    a = [\"x\"]\n    echo [w | w in @a]",
            "`w` is an element borrowed",
        ),
        (
            "f @(x:xs) = x\nmain = echo 1",
            "`@` borrows a parameter given by name",
        ),
        (
            "f @a = 1\nf a :: int = 2\nmain = echo (f 1)",
            "every definition of `f` with 1 parameter(s) must borrow (`@`) the same parameters",
        ),
        (
            "f a = a\nmain =\n    s = \"x\"\n    echo (f @s)",
            "`@` only marks a borrowed parameter",
        ),
        // trails
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nbuy m :: Int -> Fruit = {name = 1}\nmain = echo (buy 1).peel",
            "the field `name` of `Fruit` is String, but this is Int",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nbuy m :: Int -> Fruit = {peel = true}\nmain = echo (buy 1).peel",
            "every `Fruit` needs a value for `name`, which has no default",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nbuy m :: Int -> Fruit = {name = \"a\", money = 5}\nmain = echo (buy 1).peel",
            "`Fruit` has no field `money`",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nmain =\n    t = {x = \"a\"}\n    echo 1",
            "this `{...}` needs the name of its trail",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nmain =\n    t = Fruit {name = \"a\"}\n    n = t.name\n    echo n",
            "a field cannot be moved out of its value",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nmain =\n    t = Fruit {name = \"a\"}\n    echo (copy t)",
            "argument 1 of `copy` must follow Copy, but this is Fruit, which does not",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nmain =\n    t = Fruit {name = \"a\"}\n    echo (t == t)",
            "`Fruit` values cannot be compared: `Fruit` does not follow Compare",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\ntrail Shop:\n    x :: Int\nmain = echo [Fruit {name = \"a\"}, Shop {x = 1}]",
            "give Fruit and Shop, but a value has one trail at a time",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\ntrail Fruit:\n    x :: Int\nmain = echo 1",
            "the trail `Fruit` is defined more than once",
        ),
        (
            "trail Int:\n    x :: Int\nmain = echo 1",
            "`Int` is an embedded trail",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nFruit = 1\nmain = echo 1",
            "names both a trail and a function",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nmain = echo Fruit",
            "`Fruit` is a trail, not a value",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nmain = echo (Fruit {name = \"a\"}).color",
            "`Fruit` has no field `color`",
        ),
        (
            "main =\n    x = 5\n    echo x.name",
            "`.name` reads a field of a trail's value, but this is Int",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\ntrail C follow Copy:\n    f :: Fruit\nmain = echo (copy (C {f = Fruit {name = \"a\"}}))",
            "`C` follows Copy, so its fields must too",
        ),
        (
            "trail Fruit:\n    name :: String\n    peel :: Boolean = false\nmain =\n    t = Fruit {name = \"a\"}\n    echo (t.name 5)",
            "`name` is a field of `Fruit`, not a function",
        ),
        (
            "trail Fruit:\n    name :: String\n    label = name\nmain = echo (Fruit {name = \"a\"}).label",
            "a default cannot give it away",
        ),
        (
            "trail Fruit:\n    name :: Shape\nmain = echo 1",
            "cannot find the trail `Shape`",
        ),
        // following trails
        (
            "trail Shop follow Show:\n    name :: String\nmain = echo (Shop {name = \"a\"})",
            "every `Shop` needs a value for `textualize`",
        ),
        (
            "trail Fruit follow Show:\n    name :: String\n    textualize = copy name\ntrail Plain:\n    x :: Int\ndescribe @f :: Fruit -> String = f.name\nmain = echo (describe 5)",
            "argument 1 of `describe` must follow Fruit, but this is Int",
        ),
        (
            "trail Fruit follow Show:\n    name :: String\n    textualize = copy name\ntrail Plain:\n    x :: Int\nshow @x :: Show -> Int = 1\nmain = echo (show (Plain {x = 1}))",
            "argument 1 of `show` must follow Show, but this is Plain",
        ),
        (
            "trail A follow B:\n    x :: Int\ntrail B follow A:\n    y :: Int\nmain = echo 1",
            "follows itself",
        ),
        (
            "trail A follow Iterable:\n    x :: Int\nmain = echo 1",
            "only the embedded values follow `Iterable`, for now",
        ),
        (
            "trail Fruit follow Show:\n    name :: String\n    textualize = copy name\ntrail Plain:\n    x :: Int\ntrail A follow Fruit:\n    textualize :: Int = 5\nmain = echo 1",
            "`textualize` is String in the trail `A` follows, so it cannot be Int here",
        ),
        (
            "trail A:\n    x = y + 1\n    y = x + 1\nmain = echo (A {}).x",
            "the defaults of `x` and `y` use each other",
        ),
        (
            "trail Fruit follow Show:\n    name :: String\n    textualize = copy name\ntrail Plain:\n    x :: Int\nmain = echo (Plain {x = 1}).textualize",
            "`Plain` has no field `textualize` (it does not follow Show)",
        ),
        (
            "trail Fruit follow Show:\n    name :: String\n    textualize = copy name\ntrail Plain:\n    x :: Int\npick n :: Int -> Fruit = Plain {x = 1}\nmain = echo (pick 1)",
            "`pick` is declared to return Fruit, but this is Plain, which does not follow it",
        ),
        // functions of trails
        (
            "trail Half follow Compare:\n    x :: Int\nmain = echo (Half {x = 1}).x",
            "a `Half` cannot be made: it does not give the function `compare`, which `Compare` asks for",
        ),
        (
            "trail Bad follow Compare:\n    x :: Int\n    compare other :: Self -> Int = 0\nmain = echo 1",
            "`compare` must take the parameters `Compare` asks for",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain = echo ((Box {x = 1}).get 1 2)",
            "`get` of `Box` takes 1 argument(s), but it is given 2",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain = echo ((Box {x = 1}).nope 1)",
            "`Box` has no function `nope`",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain =\n    b = Box {x = 1}\n    echo (b.x 1)",
            "`x` is a field of `Box`, not a function",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain =\n    b = Box {x = 1}\n    echo b.get",
            "(it is a function: give it its arguments)",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain = echo (Plain {x = 1} < Plain {x = 2})",
            "`Plain` values cannot be compared: `Plain` does not follow Compare",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain = echo (Box {x = 1} < Plain {x = 2})",
            "on values of a trail it needs two of the same trail",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain = echo (Box {x = 1} + Box {x = 2})",
            "`Box` values cannot be used as numbers: `Box` does not follow Numeric",
        ),
        (
            "trail Box follow Compare:\n    x :: Int\n    compare @other :: Self -> Int = x - other.x\n    get n = x + n\ntrail Plain:\n    x :: Int\nmain = echo (check Plain {x = 1}:\n    Plain {x = 1} -> 1;\n    else -> 2)",
            "`Plain` does not follow Compare",
        ),
        (
            "f x :: Self -> Int = 1\nmain = echo 1",
            "cannot find the trail `Self`",
        ),
        (
            "trail Q:\n    x :: Int\n    show n = x + n\n    use = show 1\nmain = echo (Q {x = 1}).use",
            "a field's default cannot call `show`",
        ),
        // embedded trails and trail functions
        (
            "trail Show:\n    x :: Int\nmain = echo 1",
            "`Show` is an embedded trail and cannot be defined again",
        ),
        (
            "main = echo (Show {textualize = \"a\"})",
            "`Show` is an embedded trail: it has no values of its own",
        ),
        (
            "trail T:\n    x :: Int\n    f @a = 1\n    f a = 2\nmain = echo 1",
            "every definition of `f` with 1 parameter(s) must borrow (`@`) the same parameters",
        ),
        (
            "trail T:\n    x :: Int\n    f @a = 1\ntrail U follow T:\n    f a = 2\nmain = echo 1",
            "must borrow (`@`) the same parameters as in `T`",
        ),
        (
            "describe @f :: Show -> Int = 1\ntrail P:\n    x :: Int\nmain = echo (describe [P {x = 1}])",
            "argument 1 of `describe` must follow Show, but this is [P]",
        ),
        // && and ||
        (
            "main = echo (1 && true)",
            "`&&` needs a Boolean on each side, but this is Int",
        ),
        (
            "main = echo (true || \"s\")",
            "`||` needs a Boolean on each side, but this is String",
        ),
        (
            "main = echo (head [true] && true)",
            "but this is Boolean?: it may be void",
        ),
        (
            "take s = len s > 1\nmain =\n    s = \"abc\"\n    echo (true && take s)\n    echo s",
            "`s` is used after its value was moved",
        ),
        ("main = echo (true & false)", "`&` alone is not an operator"),
        ("main = echo (!5)", "`!` needs a Boolean, but this is Int"),
        (
            "main = echo (!(head [true]))",
            "`!` needs a Boolean, but this is Boolean?: it may be void",
        ),
        ("main = echo (!!true)", "to negate twice, write `!(!b)`"),
        // moving: loops, `++` and `tail` take what they are given
        (
            "main =\n    a = [1]\n    loop x in a:\n        echo x\n    echo a",
            "`a` is used after its value was moved",
        ),
        (
            "main =\n    a = [1]\n    b = a ++ [2]\n    echo a",
            "`a` is used after its value was moved",
        ),
        (
            "main =\n    a = [1]\n    echo (a ++ [2])\n    echo a",
            "`a` is used after its value was moved",
        ),
        (
            "main =\n    a = [\"x\"]\n    loop i in [0..2]:\n        echo [w | w in a]",
            "`a` is moved in this loop",
        ),
        (
            "f n = check n:\n    1 -> void;\n    else -> 5\ng x :: int -> int = x\nmain = echo (g (f 1))",
            "argument 1 of `g` is Int?, which may be void, but `g` does not accept void",
        ),
        (
            "f n = check n:\n    1 -> void;\n    else -> 5\nmain =\n    loop i in [0..f 2]:\n        echo i",
            "the end of a range must be an int, but this is Int?, which may be void",
        ),
        (
            "f n = check n:\n    1 -> void;\n    else -> 5\nmain = check (f 1):\n    5 -> echo 1",
            "(or a `void ->` arm for the void case)",
        ),
        (
            "main =\n    x = \"s\"\n    y = x\n    echo x",
            "`x` is used after its value was moved",
        ),
        (
            "show s = echo s\nmain =\n    x = \"s\"\n    show x\n    show x",
            "the value of `x` (String) was moved here",
        ),
        (
            "both a b = a + b\ndup s = both s s\nmain = echo (dup \"x\")",
            "`s` is used after its value was moved",
        ),
        (
            "main =\n    s = \"s\"\n    t = check 1:\n        1 -> s;\n        else -> \"o\"\n    echo s",
            "`s` is used after its value was moved",
        ),
        ("f a = a\nmain = f 1 2", "called with 2 argument(s)"),
        ("main = echo (1 :? Nope)", "cannot find the trail `Nope`"),
        (
            "main = echo (1 :? Int == true)",
            "`:?` cannot be chained with another comparison",
        ),
        (
            "main = echo (1 == 1 :? Boolean)",
            "comparison operators cannot be chained",
        ),
        ("main = echo (1 + 2", "SyntaxError"),
        (
            "echo 5\nmain = 1",
            "top-level code must live inside a function",
        ),
        (
            "f x :: int -> string = x\nmain = f 1",
            "declared to return String",
        ),
        // function values
        (
            "main =\n    x = 5\n    echo x 1",
            "`x` is Int, not a function, so it cannot take arguments",
        ),
        (
            "double x = x * 2\nmain =\n    f = double\n    echo (f 1 2)",
            "`f` is `double`, which takes 1 argument(s), but it is called with 2 here",
        ),
        (
            "double x = x * 2\nmain =\n    f = head [double]\n    echo (f 1)",
            "`f` is Function?, which may be void, so it cannot be called yet",
        ),
        (
            "double x = x * 2\nmain = echo (double == double)",
            "operator `==` cannot be applied to functions",
        ),
        (
            "double x = x * 2\nmain = echo ([double] == [double])",
            "operator `==` cannot be applied to functions",
        ),
        (
            "grow f n = check n:\n    0 -> f 1;\n    else -> grow (\\x -> f x) (n - 1)\nmain = echo grow (\\x -> x) 3",
            "its type never ends",
        ),
        (
            "main =\n    s = \"a\"\n    f = \\x -> s + x\n    echo s",
            "`s` is used after its value was moved",
        ),
        (
            "main =\n    s = \"a\"\n    f = \\x -> s\n    echo (f 1)",
            "`s` is captured by this lambda, which keeps it",
        ),
        (
            "f @s =\n    g = \\x -> s + x\n    g \"b\"\nmain = echo f \"a\"",
            "this lambda uses `s`, which is borrowed",
        ),
        (
            "main =\n    n = 1\n    f = \\x -> check x:\n        0 -> n;\n        else -> 2\n    echo f 0\n    g = \\y -> if true:\n        n = 5\n        n\n    echo g 1",
            "`n` is captured by this lambda, which keeps its value",
        ),
        (
            "main =\n    fs = [len, \\x -> 0]\n    loop f in @fs:\n        echo (f \"ab\")",
            "which borrow (`@`) different arguments",
        ),
        // `!!` is for positions
        (
            "trail B:\n    name :: String\nmain =\n    b = B {name = \"x\"}\n    echo (b !! 0)",
            "a field of a trail's value is read with `.`: `t.name`",
        ),
        // calls without arguments, and trails of values
        (
            "main =\n    f = \\ -> 1\n    echo f ()",
            "`()` calls a function without arguments only right after it, with no space",
        ),
        (
            "old :: -> Int = 5\nmain = echo old",
            "the trail of a value is written without `->` before it",
        ),
        (
            "bad :: Int -> Int = \\x -> \"s\"\nmain = echo bad 1",
            "`bad` is declared to return (Int -> Int), but a lambda gives String",
        ),
        (
            "main =\n    x = check 1:\n        1 -> 5;\n        else -> \\ -> 5\n    echo x()",
            "not a function, so it cannot take arguments",
        ),
        // fields declared with an open trail hold what is stored in them
        (
            "trail P:\n    n :: Int\ntrail Q:\n    m :: Int\ntrail Box:\n    v :: Any\nmain =\n    a = Box {v = P {n = 1}}\n    b = Box {v = Q {m = 1}}\n    echo 1",
            "the values stored in the field `v` of `Box` give P and Q, but a value has one trail at a time",
        ),
        // fields that hold functions
        (
            "trail Button:\n    on_click :: Int -> Int\nmain = echo (Button {on_click = \\x -> x}).on_click 1",
            "takes only functions declared `:: Int -> Int`, but this is a lambda whose trails nothing declares",
        ),
        (
            "loose x = x * 2\ntrail Button:\n    on_click :: Int -> Int\nmain = echo (Button {on_click = loose}).on_click 1",
            "but this is `loose`, which has no definition declared `:: Int -> Int`",
        ),
        (
            "trail T:\n    f :: String, @Int -> Boolean\nh s n :: String, Int -> Boolean = len s > n\nmain =\n    u = T {f = h}\n    echo 1",
            "that borrows (`@`) its parameter 2",
        ),
        (
            "double x :: Int -> Int = x * 2\ntrail Handler:\n    run :: Function\nmain =\n    b = Handler {run = double}\n    echo b.run \"y\"",
            "argument 1 of `double` must be Int, but this is String",
        ),
        (
            "main = echo filter (\\s -> len s > 1) [\"a\", \"bb\"]",
            "this function takes its argument (`@` before its parameter would borrow it)",
        ),
        (
            "main = echo any (\\s -> len s > 1) [\"a\", \"bb\"]",
            "give a function that borrows its parameter instead",
        ),
        (
            "main =\n    f = \\x -> x\n    echo f()",
            "`f` is a lambda, which takes 1 argument(s), but it is called with 0 here",
        ),
        (
            "trail B:\n    on :: Function\nmain =\n    b = B {on = \\x -> x}\n    b.on()",
            "which takes 1 argument(s), but it is called with 0 here",
        ),
        (
            "apply f x = f x\nmain = echo apply \\x -> x 5",
            "a lambda here goes in parentheses",
        ),
        (
            "main = echo map (\\(x:xs) -> x) [[1]]",
            "the parameters of a lambda are names",
        ),
        (
            "main =\n    loop i in [0..3]:\n        f = \\x -> over\n        echo 1",
            "this is not inside a `loop`",
        ),
        // every function a field may hold must take the call's arguments
        (
            "double x :: Int -> Int = x * 2\nshout s = s + \"!\"\ntrail Handler:\n    run :: Function\nmain =\n    a = Handler {run = shout}\n    b = Handler {run = double}\n    echo a.run \"x\"",
            "argument 1 of `double` must be Int, but this is String",
        ),
        // the trails of functions in signatures
        (
            "apply_int f x :: (Int -> Int), Int -> Int = f x\nmain = echo apply_int (\\x -> \"s\") 4",
            "argument 1 of `apply_int` must be (Int -> Int), but a lambda gives String when called that way",
        ),
        (
            "apply_int f x :: (Int -> Int), Int -> Int = f x\nmain = echo apply_int (\\x y -> x) 4",
            "which takes 1 argument(s), but this is a lambda, which takes 2",
        ),
        (
            "check_all p a :: (@String -> Boolean), [String] -> Boolean = all p a\nmain = echo check_all (\\s -> len s > 0) [\"a\"]",
            "which borrows its argument 1 (`@`), but this is a lambda, which takes it",
        ),
        (
            "adder n :: Int -> (Int -> Int) = \\x -> \"no\"\nmain = echo (adder 1) 2",
            "`adder` is declared to return (Int -> Int), but a lambda gives String",
        ),
        (
            "apply_int f x :: (Int -> Int), Int -> Int = f x\nmain = echo apply_int 5 4",
            "argument 1 of `apply_int` must be (Int -> Int), but this is Int",
        ),
        (
            "f g :: (Int Int) = 1\nmain = 1",
            "`->` and the trail of the result",
        ),
    ];
    for (src, expected) in cases {
        let file = SourceFile::new("test.luna", src);
        match driver::compile(Input::Luna(&file), &Options::default()) {
            Ok(_) => panic!("expected an error for:\n{src}"),
            Err(e) => assert!(
                e.message.contains(expected),
                "for:\n{src}\nexpected `{expected}` in:\n{}",
                e.message
            ),
        }
    }
}

/// Mistakes in linking files: each program is a set of files, the first
/// one the main file.
#[test]
fn link_errors() {
    let cases: &[(&[(&str, &str)], &str)] = &[
        (
            &[
                ("main.luna", "| m#helper > alias\nmain = echo 1"),
                ("m.luna", "_helper x = x"),
            ],
            "function `helper` is private to `m.luna`",
        ),
        (
            &[
                ("main.luna", "| m#_helper\nmain = echo 1"),
                ("m.luna", "_helper x = x"),
            ],
            "function `_helper` is private to `m.luna`",
        ),
        (
            &[
                ("main.luna", "| m\nmain = echo (m.helper 1)"),
                ("m.luna", "_helper x = x"),
            ],
            "function `helper` is private to `m.luna`",
        ),
        (
            &[
                ("main.luna", "| m > q\nmain = echo q._helper"),
                ("m.luna", "_helper = 1"),
            ],
            "function `_helper` is private to `m.luna`",
        ),
        (
            &[
                ("main.luna", "| m > q\nmain = echo (map q.helper [1])"),
                ("m.luna", "_helper x = x"),
            ],
            "function `helper` is private to `m.luna`",
        ),
        (
            &[
                ("main.luna", "| m\n_helper = 1\nmain = echo m.value"),
                ("m.luna", "| main#helper\nvalue = helper"),
            ],
            "function `helper` is private to `main.luna`",
        ),
        (
            &[
                ("main.luna", "| m#Box\nmain = echo ((Box {}).step 1)"),
                ("m.luna", "trail Box:\n    _step x = x"),
            ],
            "function `step` is private",
        ),
        (
            &[
                (
                    "main.luna",
                    "| m#Box\ntrail Child follow Box:\n    n = 0\nmain = echo ((Child {}).step 1)",
                ),
                ("m.luna", "trail Box:\n    _step x = x"),
            ],
            "function `step` is private",
        ),
        (
            &[(
                "main.luna",
                "_f x :: Int = x\nf s :: String = s\nmain = echo 1",
            )],
            "all definitions of `f` must have the same visibility",
        ),
        (
            &[("main.luna", "_ = 1\nmain = echo 1")],
            "expected a valid function name",
        ),
        (
            &[("main.luna", "| nothere\nmain = echo 1")],
            "cannot find the file `nothere.luna` or `nothere/nothere.luna`",
        ),
        (
            &[
                ("main.luna", "| m > q\nmain = echo q.nope"),
                ("m.luna", "f a = a"),
            ],
            "cannot find symbol `q.nope`: `m.luna` has no definition `nope`",
        ),
        (
            &[
                ("main.luna", "| m\nmain = echo zz.f 1"),
                ("m.luna", "f a = a"),
            ],
            "no file is linked as `zz`",
        ),
        (
            &[("main.luna", "main = echo 1\n| m"), ("m.luna", "f a = a")],
            "links (`| file`) go at the top of the file",
        ),
        (
            &[
                ("main.luna", "| m#f\nf x = x\nmain = echo (f 1)"),
                ("m.luna", "f a = a"),
            ],
            "`f` is defined in this file and linked from `m.luna`",
        ),
        (
            &[
                ("main.luna", "| m\n| m\nmain = echo 1"),
                ("m.luna", "f a = a"),
            ],
            "two files are linked as `m`",
        ),
        (
            &[
                ("main.luna", "| m#f, g > a\nmain = echo 1"),
                ("m.luna", "f a = a\ng = 1"),
            ],
            "2 definition(s) are linked but 1 new name(s) are given",
        ),
        (
            &[
                ("main.luna", "| m#nope\nmain = echo 1"),
                ("m.luna", "f a = a"),
            ],
            "`m.luna` has no definition `nope`",
        ),
        (
            &[("main.luna", "m.f x = x\nmain = echo 1")],
            "a name defined here cannot contain `.`",
        ),
        // a linked file sees only its own names, what it links, and the library
        (
            &[
                ("main.luna", "| m\nhelper = 1\nmain = echo m.uses"),
                ("m.luna", "uses = helper"),
            ],
            "cannot find symbol `helper` (the main file defines it, but `m.luna` does not link it)",
        ),
        // an error in a linked file points into it
        (
            &[
                ("main.luna", "| lib/m\nmain = echo m.bad"),
                ("lib/m.luna", "bad = \"a\" - 1"),
            ],
            "--> lib/m.luna:1:7",
        ),
        (
            &[
                ("main.luna", "| m\nmain = echo m.f 1"),
                ("m.luna", "f a = a"),
                ("m/m.luna", "f a = a"),
            ],
            "both `m.luna` and `m/m.luna` exist",
        ),
    ];
    for (files, expected) in cases {
        let main = SourceFile::new(files[0].0, files[0].1);
        let load = |path: &str| {
            files[1..]
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, text)| text.to_string())
        };
        let opts = Options {
            files: Some(&load),
            ..Options::default()
        };
        match driver::compile(Input::Luna(&main), &opts) {
            Ok(_) => panic!("expected an error for:\n{files:?}"),
            Err(e) => assert!(
                e.message.contains(expected),
                "for:\n{files:?}\nexpected `{expected}` in:\n{}",
                e.message
            ),
        }
    }
}

/// Every target compiles on every host, even where its programs cannot run.
#[test]
fn all_targets_link() {
    let src = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases/readme.luna"),
    )
    .unwrap();
    let file = SourceFile::new("readme.luna", src);
    for target in Target::ALL {
        let opts = Options {
            target,
            want_asm: true,
            ..Options::default()
        };
        let artifacts = driver::compile(Input::Luna(&file), &opts)
            .unwrap_or_else(|e| panic!("{target}: {}", e.message));
        let exe = artifacts.exe.unwrap();
        let magic: &[u8] = match target {
            Target::WindowsX64 => b"MZ",
            Target::LinuxX64 => b"\x7fELF",
            Target::MacosArm64 => &[0xCF, 0xFA, 0xED, 0xFE],
        };
        assert!(exe.starts_with(magic), "{target}: wrong file format");
        assert!(artifacts.asm.unwrap().contains("rt.start:"), "{target}");
    }
}

/// A Windows program that opens windows is built for the GUI subsystem (no
/// console window), unless asked to keep the console; the others stay
/// console programs. A program with windows still links for every target.
#[test]
fn gui_subsystem() {
    let subsystem = |exe: &[u8]| {
        let pe = u32::from_le_bytes(exe[0x3C..0x40].try_into().unwrap()) as usize;
        // PE signature, COFF header (20 bytes), then Subsystem at 68
        u16::from_le_bytes(exe[pe + 24 + 68..pe + 24 + 70].try_into().unwrap())
    };
    let build = |src: &str, target: Target, console: bool| {
        let file = SourceFile::new("gui.luna", src);
        let opts = Options {
            target,
            console,
            ..Options::default()
        };
        driver::compile(Input::Luna(&file), &opts)
            .unwrap_or_else(|e| panic!("{target}: {}", e.message))
            .exe
            .unwrap()
    };
    let window = "main = close_window (open_window \"w\" 100 100)";
    let windows = Target::WindowsX64;
    assert_eq!(subsystem(&build(window, windows, false)), 2);
    assert_eq!(subsystem(&build(window, windows, true)), 3);
    assert_eq!(subsystem(&build("main = echo 1", windows, false)), 3);
    for target in Target::ALL {
        build(window, target, false);
    }
}

/// Runtime functions a program never reaches are left out of the executable.
#[test]
fn unused_runtime_is_removed() {
    let file = SourceFile::new("hello.luna", "main = print \"hi\"");
    let opts = Options {
        want_asm: true,
        ..Options::default()
    };
    let asm = driver::compile(Input::Luna(&file), &opts)
        .unwrap_or_else(|e| panic!("{}", e.message))
        .asm
        .unwrap();
    assert!(asm.contains("rt.print_str:"), "{asm}");
    assert!(!asm.contains("rt.print_float:"), "{asm}");
    assert!(!asm.contains("rt.alloc:"), "{asm}");
}

#[test]
fn emitted_ir_and_code_share_live_runtime() {
    for target in Target::ALL {
        let options = Options {
            target,
            want_asm: true,
            ..Options::default()
        };
        for src in [
            include_str!("cases/generics.luna"),
            r#"
main =
    if false:
        close_window (open_window "unreachable" 100 100)
        cancel (async (\_ -> "unused"))
        echo read_file "unreachable"
    echo "live"
"#,
        ] {
            let file = SourceFile::new("example.luna", src);
            let build = driver::compile(Input::Luna(&file), &options)
                .unwrap_or_else(|e| panic!("{}", e.message));
            let ir = build.ir.unwrap();
            let asm = build.asm.unwrap();
            let exe = build.exe.unwrap();
            let module = rluna::lir::parse::parse_module(&ir).unwrap();
            rluna::lir::verify::verify_module(&module).unwrap();
            let labels: Vec<_> = asm
                .lines()
                .filter_map(|l| l.strip_suffix(':'))
                .filter(|l| !l.starts_with('.'))
                .collect();
            assert_eq!(
                module
                    .funcs
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>(),
                labels
            );
            for name in [
                "rt.gui_",
                "rt.sys_window",
                "rt.read_file",
                "rt.write_file",
                "rt.task_",
                "rt.filebuf",
                "D3D11CreateDeviceAndSwapChain",
                "rt.w_d3d11",
                "CreateFileW",
                "AttachConsole",
                "CreateThreadpoolWork",
                "dispatch_async_f",
            ] {
                assert!(!ir.contains(name), "{target} IR kept {name}");
                assert!(!asm.contains(name), "{target} assembly kept {name}");
                assert!(
                    !exe.windows(name.len()).any(|s| s == name.as_bytes()),
                    "{target} image kept {name}"
                );
            }
        }
        let file = SourceFile::new(
            "worker.luna",
            r#"main = echo (await (async (\_ -> "hello"))).value"#,
        );
        let build = driver::compile(Input::Luna(&file), &options)
            .unwrap_or_else(|e| panic!("{}", e.message));
        let ir = build.ir.unwrap();
        let asm = build.asm.unwrap();
        for name in ["rt.task_spawn", "rt.task_worker", "rt.task_alloc"] {
            assert!(ir.contains(&format!("func @{name}(")));
            assert!(asm.contains(&format!("{name}:")));
        }
    }
}

/// Every value is freed exactly once: run each case with its `main` wrapped
/// in a function that prints the runtime's count of live heap objects when
/// the program is done. A leak leaves it above 0, a double free below.
#[test]
fn no_leaks() {
    if Target::host().is_none() {
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "luna"))
        // A program stopped by a runtime error never reaches the count.
        .filter(|p| !p.with_extension("err").exists())
        .filter(|p| runs_here(p))
        .collect();
    files.sort();
    let mut failures = Vec::new();
    for luna in &files {
        let name = luna.file_stem().unwrap().to_string_lossy().to_string();
        let src = SourceFile::new(name.clone(), std::fs::read_to_string(luna).unwrap());
        let mut artifacts = driver::Artifacts::default();
        let mut module = driver::frontend_files(&src, &case_file, &mut artifacts)
            .unwrap_or_else(|e| panic!("{name}: {}", e.message));
        for f in &mut module.funcs {
            if f.name == "luna.main" {
                f.name = "leak.program".into();
            }
        }
        module.extend(
            rluna::lir::parse::parse_module(
                "func @luna.main() {
entry:
  call void @leak.program()
  %slot = addr @rt.live
  %live = load i64 %slot, 0
  call void @rt.print_int(%live)
  call void @rt.print_newline()
  ret
}",
            )
            .unwrap(),
        );
        module.extend(driver::runtime_module(Target::default()));
        driver::backend(module, &Options::default(), &mut artifacts)
            .unwrap_or_else(|e| panic!("{name}: {}", e.message));
        let (out, err, code) = run_exe(
            artifacts.exe.as_ref().unwrap(),
            &out_dir()
                .join(format!("{name}-leaks"))
                .with_extension(Target::default().exe_extension()),
            &case_inputs(luna),
        );
        let live = out.lines().last().unwrap_or_default();
        if code != 0 || live != "0" {
            failures.push(format!(
                "{name}: {live} live object(s) at exit (exit {code}) {err}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Constant globals are computed by the compiler: their functions are gone
/// from the executable. A global with a side effect stays a function.
#[test]
fn constant_globals_are_folded() {
    let src = "count n = check n:\n    0 -> 0;\n    else -> 1 + count (n - 1)
foo = \"he\" + \"llo\"
counted = count 50
banner = echo \"hi\"
main =
    banner
    echo foo
    echo counted";
    let file = SourceFile::new("globals.luna", src);
    let opts = Options {
        want_asm: true,
        ..Options::default()
    };
    let asm = driver::compile(Input::Luna(&file), &opts)
        .unwrap_or_else(|e| panic!("{}", e.message))
        .asm
        .unwrap();
    let functions: Vec<&str> = asm
        .lines()
        .filter(|l| l.ends_with(':') && !l.starts_with('.'))
        .collect();
    for folded in ["foo:", "count:", "counted:"] {
        assert!(
            !functions.contains(&folded),
            "{folded} was not folded: {functions:?}"
        );
    }
    assert!(functions.contains(&"banner:"), "{functions:?}");
}

/// A definition that an earlier one always matches first is reported.
#[test]
fn unreachable_definition_warning() {
    let src = "head _ = echo \"nothing left\"\nhead a :: numeric -> void = echo \"winning\"\nmain = head 1";
    let file = SourceFile::new("head.luna", src);
    let artifacts = driver::compile(Input::Luna(&file), &Options::default())
        .unwrap_or_else(|e| panic!("{}", e.message));
    assert!(
        artifacts
            .warnings
            .iter()
            .any(|w| w.contains("this definition of `head` is never used")),
        "{:?}",
        artifacts.warnings
    );
}

/// A function that takes arrays apart but has nothing for an empty array.
#[test]
fn missing_empty_pattern_warning() {
    let file = SourceFile::new("first.luna", "first (x:xs) = x\nmain = echo (first [1])");
    let artifacts = driver::compile(Input::Luna(&file), &Options::default())
        .unwrap_or_else(|e| panic!("{}", e.message));
    assert!(
        artifacts
            .warnings
            .iter()
            .any(|w| w.contains("no definition of `first` accepts an empty array")),
        "{:?}",
        artifacts.warnings
    );
}

/// A function standing alone as a statement is not called: a warning, also
/// for `main`'s last line, whose value nothing uses. A function's result is
/// not one.
#[test]
fn uncalled_function_warning() {
    let warnings = |src: &str| {
        let file = SourceFile::new("uncalled.luna", src);
        driver::compile(Input::Luna(&file), &Options::default())
            .unwrap_or_else(|e| panic!("{}", e.message))
            .warnings
    };
    let uncalled = "is a function, which is not called here";
    let w = warnings("main =\n    f = \\_ -> echo \"hi\"\n    f\n    echo 1");
    assert!(w.iter().any(|w| w.contains(uncalled)), "{w:?}");
    let w = warnings("main =\n    f = \\_ -> echo \"hi\"\n    f");
    assert!(w.iter().any(|w| w.contains(uncalled)), "{w:?}");
    let w = warnings("make n = \\x -> x + n\nmain =\n    f = make 1\n    echo f 2");
    assert!(!w.iter().any(|w| w.contains(uncalled)), "{w:?}");
}
