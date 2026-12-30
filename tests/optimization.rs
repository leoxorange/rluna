//! Inspect generated Luna IR and compare all lanes with scalar reference values.
use rluna::codegen::Cpu;
use rluna::diag::SourceFile;
use rluna::driver::{self, Input, Options};
use rluna::target::Target;
use std::path::Path;
use std::process::Command;

const MAPS: &str = include_str!("cases/parallel.luna");
const RECORDS: &str = r#"
trail V:
    x :: Float
    y :: Float
choose @v =
    if v.x < 0.0:
        ret v.x
    v.y
stack x =
    v = V {x = x, y = x + 1.0}
    choose v * v.x
local x =
    v = V {x = x, y = x + 1.0}
    v.y * v.x
escape x = V {x = x, y = x + 1.0}
unsafe_at @xs i = at xs i
main =
    echo stack 2.0
    # Two distinct inputs keep this storage test independent of constant propagation.
    echo local 2.0
    echo local 3.0
    echo escape 2.0
    echo unsafe_at [1.0, 2.0] 0
"#;

fn compile(src: &str, target: Target, threads: usize, profile: bool) -> driver::Artifacts {
    let src = SourceFile::new("opt.luna", src);
    let opts = Options {
        target,
        cpu: if Some(target) == Target::host() {
            Cpu::native(false)
        } else {
            Cpu::default()
        },
        threads,
        profile,
        want_asm: true,
        ..Options::default()
    };
    driver::compile(Input::Luna(&src), &opts).unwrap_or_else(|e| panic!("{}", e.message))
}

fn body<'a>(ir: &'a str, name: &str) -> &'a str {
    ir.split_once(&format!("func @{name}("))
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0
}

#[test]
fn local_storage_and_checks() {
    let ir = compile(RECORDS, Target::WindowsX64, 1, false).ir.unwrap();
    let local = body(&ir, "local");
    assert!(!local.contains("alloc") && !local.contains("load") && !local.contains("store"));
    assert!(body(&ir, "stack").contains("alloca 16"));
    // The escaping constructor is inlined into main. Its allocation must
    // remain on the heap even though the original function is now dead.
    assert!(body(&ir, "main").contains("call i64 @rt.alloc"));
    assert!(!ir.contains("func @escape("));
    assert!(body(&ir, "unsafe_at").contains("call f64 @at"));
    assert!(body(&ir, "at").contains("@rt.index_error"));
}

#[test]
fn map_selection_and_fusion() {
    for (target, api) in [
        (Target::WindowsX64, "CreateThreadpoolWork"),
        (Target::MacosArm64, "dispatch_apply_f"),
        (Target::LinuxX64, "pthread_create"),
    ] {
        let serial = compile(MAPS, target, 1, false);
        let ir = serial.ir.unwrap();
        for name in ["run", "nested", "indexed", "fused"] {
            let code = body(&ir, name);
            assert_eq!(code.matches("  kernel ").count(), 1, "{code}");
            assert_eq!(code.matches("call i64 @rt.array_new").count(), 1, "{code}");
            assert!(!code.contains("call f64 @at"));
        }
        assert!(!serial.asm.unwrap().contains(api));
        let parallel = compile(MAPS, target, 3, false);
        assert!(parallel.asm.unwrap().contains(api));
    }
}

#[test]
fn profile_keeps_stdout_and_parallel_results() {
    let Some(target) = Target::host() else { return };
    for threads in [1, 3] {
        let binary = compile(MAPS, target, threads, true);
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("profile-{threads}"))
            .with_extension(target.exe_extension());
        driver::write_executable(&path, &binary.exe.unwrap()).unwrap();
        let out = Command::new(&path).output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "ok");
        let report = String::from_utf8(out.stderr).unwrap();
        assert_eq!(report.lines().next(), Some("function\tcalls\tinclusive_us"));
        assert!(
            report
                .lines()
                .filter_map(|line| line.strip_prefix("verify\t19\t"))
                .any(|us| us.parse::<u64>().is_ok())
        );
    }
}

#[test]
fn columns_share_a_traversal_until_an_effect() {
    let ir = compile(
        include_str!("cases/columns.luna"),
        Target::WindowsX64,
        1,
        false,
    )
    .ir
    .unwrap();
    let projected = body(&ir, "project");
    assert_eq!(projected.matches("store f64").count(), 3);
    assert_eq!(projected.matches(", each_body").count(), 1);
    assert_eq!(body(&ir, "separate").matches(", each_body").count(), 2);
}

#[test]
fn adjacent_record_fields() {
    let source = r#"
trail Vec:
    x :: Float
    y :: Float

difference @a @b =
    x = a.x - b.x
    y = a.y - b.y
    if y == 0.0:
        ret x
    x / y

main =
    a = Vec {x = 3.0, y = 9.0}
    b = Vec {x = 7.0, y = 7.0}
    echo difference a b
"#;
    for (target, packed) in [
        (Target::WindowsX64, "subpd xmm0"),
        (Target::MacosArm64, "fsub v0.2d"),
    ] {
        let binary = compile(source, target, 1, false);
        assert!(binary.asm.unwrap().contains(packed));
        if Some(target) == Target::host() {
            let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join("field-pair")
                .with_extension(target.exe_extension());
            driver::write_executable(&path, &binary.exe.unwrap()).unwrap();
            let out = Command::new(&path).output().unwrap();
            assert!(out.status.success());
            assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "-2.0");
        }
    }
}

#[test]
fn reject_invalid_thread_limits() {
    let src = SourceFile::new("invalid.luna", "main = echo 1\n");
    for threads in [0, 17] {
        let options = Options {
            threads,
            ..Options::default()
        };
        let err = driver::compile(Input::Luna(&src), &options).err().unwrap();
        assert!(err.message.contains("--threads"));
    }
}

#[test]
fn mutual_tail_edges_become_jumps_and_non_tail_calls_stay_guarded() {
    let src = include_str!("cases/mutual_tail.luna");
    for target in Target::ALL {
        let ir = compile(src, target, 1, false).ir.unwrap();
        let groups: Vec<_> = ir
            .split("func @tail.group.")
            .skip(1)
            .map(|s| s.split_once("\n}").unwrap().0)
            .collect();
        assert_eq!(groups.len(), 2);
        for group in groups {
            assert!(
                !group.contains("call ") && !group.contains("stack_limit"),
                "{group}"
            );
            assert!(group.contains("jmp f"), "{group}");
        }
        assert!(body(&ir, "non_tail").contains("rt.stack_limit"));
    }
}

#[test]
fn lazy_producers_remain_lazy_across_function_boundaries() {
    let src = include_str!("cases/sequences.luna");
    for target in Target::ALL {
        let ir = compile(src, target, 1, false).ir.unwrap();
        assert!(ir.contains("doubles(Int) -> Sequence[Int]"));
        assert!(!body(&ir, "doubles").contains("rt.array_new"));
        assert!(ir.contains("callptr i1"));
    }
}
