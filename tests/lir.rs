use rluna::{
    diag::SourceFile,
    driver::{self, Input, Options},
    lir::{
        self, Type, dom::Dominators, parse::parse_module, print::print_module,
        verify::verify_module,
    },
    target::Target,
};

fn optimized(src: &str) -> lir::Module {
    let mut m = parse_module(src).unwrap();
    verify_module(&m).unwrap();
    lir::opt::optimize_linked(&mut m, &["main"]).unwrap();
    lir::opt::remove_unreachable(&mut m, "main");
    verify_module(&m).unwrap();
    m
}

#[test]
fn dominance_and_ssa_uses() {
    let source = r#"func @main(%flag: i1) -> i64 {
entry:
  br %flag, a, b
a:
  %x = iconst 3
  jmp join
b:
  jmp join
join:
  ret %x
}"#;
    let m = parse_module(source).unwrap();
    let dom = Dominators::compute(&m.funcs[0]).unwrap();
    assert_eq!(dom.idom, [None, Some(0), Some(0), Some(0)]);
    assert!(verify_module(&m).unwrap_err().contains("does not dominate"));
    let before =
        parse_module("func @main() -> i64 { entry: %x = iadd %y, %y %y = iconst 1 ret %x }")
            .unwrap();
    assert!(
        verify_module(&before)
            .unwrap_err()
            .contains("before its definition")
    );
    let mut bad = before.clone();
    bad.funcs[0].blocks[0].insts[0].result = Some(lir::Value(300));
    assert!(verify_module(&bad).unwrap_err().contains("unknown value"));
}

#[test]
fn interprocedural_constants_preserve_effects() {
    let m = optimized(
        r#"extern @lib.effect(i64)
func @predicate(%x: i16) -> i1 {
entry:
  %z = iconst i16 0
  %neg = icmp slt %x, %z
  br %neg, yes, no
yes:
  %v = iconst 42
  call void @lib.effect(%v)
  %one = iconst i1 1
  ret %one
no:
  %zero = iconst i1 0
  ret %zero
}
func @main() -> i64 {
entry:
  %n = iconst i16 -2
  %flag = call i1 @predicate(%n)
  br %flag, good, bad
bad:
  %lost = iconst 666
  ret %lost
good:
  %val = iconst 3
  jmp join(%val)
join(%p: i64):
  %k = iadd %p, %p
  ret %k
}"#,
    );
    let ir = print_module(&m);
    assert!(
        ir.contains("iconst 6\n") && !ir.contains("666") && !ir.contains("  br "),
        "{ir}"
    );
    assert!(ir.contains("call void @lib.effect") && ir.contains("call i1 @predicate"));
}

#[test]
fn gvn_respects_dominance_and_licm_preserves_loads() {
    let m = optimized(
        r#"func @main(%x: i64, %y: i64, %ptr: ptr) -> i64 {
entry:
  %zero = iconst 0
  jmp head(%zero)
head(%i: i64):
  %go = icmp slt %i, %y
  br %go, body, done
body:
  %c = imul %x, %y
  %d = imul %y, %x
  %e = iadd %c, %d
  %v = load i64 %ptr, 0
  %w = iadd %e, %v
  %next = iadd %i, %w
  jmp head(%next)
done:
  ret %i
}"#,
    );
    let ir = print_module(&m);
    assert_eq!(ir.matches("imul").count(), 1, "{ir}");
    assert!(ir.find("imul").unwrap() < ir.find("head(").unwrap());
    assert!(ir.find("load i64").unwrap() > ir.find("body:").unwrap());
    let m = optimized(
        r#"func @main(%flag:i1, %x:i64) -> i64 {
entry:
  br %flag, left, right
left:
  %a = iadd %x, %x
  ret %a
right:
  %b = iadd %x, %x
  ret %b
}"#,
    );
    assert_eq!(print_module(&m).matches("iadd").count(), 2);
}

#[test]
fn machine_types_and_strict_predicates() {
    for name in [
        "ptr", "i1", "i8", "i16", "i32", "i64", "f32", "f64", "v2i1", "v4i32", "v4f32", "v8f32",
        "v2f64", "v4f64", "v64i8",
    ] {
        assert_eq!(Type::parse(name).unwrap().to_string(), name)
    }
    for bad in ["v1i8", "v3f32", "v4ptr", "v16f64", "i7"] {
        assert!(Type::parse(bad).is_none())
    }
    let bad_branch = "func @main(%x:i64){entry: br %x, a, b a: ret b: ret}";
    assert!(verify_module(&parse_module(bad_branch).unwrap()).is_err());
    for src in [
        "extern @lib.vector(v2i32)",
        "func @f(%fn:ptr, %x:v4f32) { entry: callptr void %fn(%x) ret }",
    ] {
        assert!(verify_module(&parse_module(src).unwrap()).is_err());
    }
    for code in [
        "%x = iconst i1 2",
        "%x = iconst i8 1 %y = zext %x to i1",
        "%x = iconst i8 1 %v = pack v2i8 (%x)",
        "%x = iconst i8 1 %v = pack v2i8 (%x,%x) %y = extract i8 %v, 2",
        "%x = iconst i8 2 %y = iconst 2 %z = iadd i8 %x, %y",
    ] {
        let m = parse_module(&format!("func @main(){{entry: {code} ret}}")).unwrap();
        assert!(verify_module(&m).is_err(), "{code}");
    }
}

#[test]
fn vector_roundtrip_and_targets() {
    for target in Target::ALL {
        let opts = Options {
            target,
            want_asm: true,
            ..Default::default()
        };
        let build = driver::compile(Input::Lir(include_str!("cases/machine.lir")), &opts)
            .unwrap_or_else(|e| panic!("{}", e.message));
        let ir = build.ir.unwrap();
        let m = parse_module(&ir).unwrap();
        verify_module(&m).unwrap();
        assert!(ir.contains("v4f32") && ir.contains("v2i1"));
        assert_eq!(
            print_module(&m),
            print_module(&parse_module(&print_module(&m)).unwrap())
        );
        let asm = build.asm.unwrap();
        assert!(asm.contains(if target == Target::WindowsX64 {
            "cvtsd2ss"
        } else {
            "fcvt s0, d0"
        }));
        let rebuilt =
            driver::compile(Input::Lir(&ir), &opts).unwrap_or_else(|e| panic!("{}", e.message));
        if Some(target) == Target::host() {
            let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join("machine-rebuilt")
                .with_extension(target.exe_extension());
            driver::write_executable(&path, &rebuilt.exe.unwrap()).unwrap();
            let output = std::process::Command::new(path).output().unwrap();
            assert!(output.status.success());
            assert_eq!(
                String::from_utf8(output.stdout)
                    .unwrap()
                    .replace("\r\n", "\n"),
                include_str!("cases/machine.out").replace("\r\n", "\n")
            );
        }
    }
}

#[test]
fn luna_boolean_signatures_and_memory() {
    let f = SourceFile::new(
        "flags.luna",
        r#"
check_flag flag :: Boolean -> Boolean =
    if flag:
        ret false
    true
main =
    xs = [true, false]
    echo check_flag (at xs 1)
"#,
    );
    let result = driver::compile(Input::Luna(&f), &Options::default())
        .unwrap_or_else(|e| panic!("{}", e.message));
    let ir = result.ir.unwrap();
    assert!(ir.contains("func @check_flag(%0: i1) -> i1"));
    assert!(ir.contains("load i1") && ir.contains("store i1"));
    assert!(ir.contains("func @rt.print_bool(%b: i1)"));
}

#[test]
fn builder_preserves_vector_shapes() {
    let mut b = lir::FunctionBuilder::new("test", &[], Some(Type::I1));
    let x = b.fconst_typed(Type::F32, 2.0);
    let y = b.fconst_typed(Type::F32, 3.0);
    let pair = b.pack(Type::F32.vector(2).unwrap(), vec![x, y]);
    let sq = b.fbin(lir::FBinOp::Mul, pair, pair);
    let roots = b.fsqrt(sq);
    let mask = b.fcmp(lir::FCond::Eq, roots, pair);
    let result = b.extract(mask, 1);
    b.ret(Some(result));
    let mut m = lir::Module::default();
    m.funcs.push(b.finish());
    verify_module(&m).unwrap();
    let ir = print_module(&m);
    assert!(ir.contains("fcmp v2i1 eq"), "{ir}");
    verify_module(&parse_module(&ir).unwrap()).unwrap();
}

#[test]
fn callbacks_and_recursive_calls_keep_unknown_inputs() {
    let m = optimized(
        r#"extern @lib.register(ptr)
func @callback(%x: i64) -> i64 {
entry:
  %n = iconst 1
  %y = iadd %x, %n
  ret %y
}
func @walk(%n: i64) -> i64 {
entry:
  %zero = iconst 0
  %done = icmp eq %n, %zero
  br %done, stop, next
next:
  %one = iconst 1
  %dec = isub %n, %one
  %r = call i64 @walk(%dec)
  ret %r
stop:
  ret %zero
}
func @main() -> i64 {
entry:
  %p = addr ptr @callback
  call void @lib.register(%p)
  %n = iconst 2
  %v = call i64 @callback(%n)
  %w = call i64 @walk(%n)
  %sum = iadd %v, %w
  ret %sum
}"#,
    );
    let ir = print_module(&m);
    assert!(
        ir.contains("iadd %x, %n") && ir.contains("br %done"),
        "{ir}"
    );
    assert_eq!(ir.matches("call i64 @walk").count(), 2);
}
