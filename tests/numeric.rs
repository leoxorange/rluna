//! Cross-compile the same program for all instruction sets. Execute only
//! portable or detected host features.
use rluna::codegen::{Cpu, Simd};
use rluna::diag::SourceFile;
use rluna::driver::{self, Input, Options};
use rluna::target::{LibraryTarget, Target};
use std::path::Path;
use std::process::Command;

const PROGRAM: &str = r#"
step x a b = x * a + b
transform @xs a b = [x * a + b | x in @xs]
main =
    xs = [1.0000000000000002 | i in [0..9]]
    a = 0.9999999999999998
    b = -1.0
    ys = transform xs a b
    echo (step (at xs 0) a b == 0.0)
    echo (at ys 0 == 0.0)
    echo (at ys 8 == 0.0)
    echo (floor (-2.25) == -3 && sqrt 9.0 == 3.0)
"#;

fn compile(target: Target, cpu: Cpu, program: &str) -> driver::Artifacts {
    let src = SourceFile::new("numeric.luna", program);
    let opts = Options {
        target,
        cpu,
        want_asm: true,
        ..Options::default()
    };
    driver::compile(Input::Luna(&src), &opts).unwrap_or_else(|e| panic!("{}", e.message))
}

// A project can still supply either of the usual spellings of a math module.
#[test]
fn local_math_takes_precedence() {
    let main = SourceFile::new("main.luna", "| math\nmain = echo math.local 3");
    for path in ["math.luna", "math/math.luna"] {
        let load = |name: &str| (name == path).then(|| "local x = x + 1".to_owned());
        driver::frontend_files(&main, &load, &mut driver::Artifacts::default())
            .unwrap_or_else(|e| panic!("{}", e.message));
    }
}

// Scalar math should also work in a standalone shared library, with no
// runtime heap or platform math imports, even for large-angle reduction.
#[test]
fn scalar_math_is_self_contained() {
    let src = SourceFile::new(
        "wave.luna",
        "| math\nwave x :: Float -> Float = math.sin x * math.exp (-math.pow x 2)",
    );
    for target in [
        LibraryTarget::Native(Target::WindowsX64),
        LibraryTarget::Native(Target::MacosArm64),
        LibraryTarget::LinuxX64,
    ] {
        driver::compile_library(&src, &Options::default(), &[], target)
            .unwrap_or_else(|e| panic!("{target:?}: {}", e.message));
    }
}

#[test]
fn selected_instructions() {
    for (target, simd, needle) in [
        (Target::WindowsX64, Simd::Baseline, "mulpd xmm0"),
        (Target::WindowsX64, Simd::Avx2, "vmulpd ymm0"),
        (Target::WindowsX64, Simd::Avx512, "vmulpd zmm0"),
        (Target::MacosArm64, Simd::Baseline, "fmul v0.2d"),
    ] {
        let program = compile(
            target,
            Cpu {
                simd,
                contract: false,
            },
            PROGRAM,
        );
        let asm = program.asm.unwrap();
        assert!(asm.contains(needle), "{needle}");
        assert!(!asm.contains("vfmadd") && !asm.contains("fmla "));
        assert!(!asm.contains("call step") && !asm.contains("bl step"));
        assert!(program.ir.unwrap().contains("fmap madd"));
    }
}

#[test]
fn scalar_and_vector_rounding() {
    let Some(target) = Target::host() else { return };
    for (i, cpu) in [
        Cpu {
            simd: Simd::Scalar,
            contract: false,
        },
        Cpu::default(),
        Cpu::native(false),
        Cpu::native(true),
    ]
    .into_iter()
    .enumerate()
    {
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("numeric-{i}"))
            .with_extension(target.exe_extension());
        let prog = compile(target, cpu, PROGRAM);
        driver::write_executable(&exe, &prog.exe.unwrap()).unwrap();
        let out = Command::new(&exe).output().unwrap();
        assert!(out.status.success());
        let expected = if cpu.contract {
            "false\nfalse\nfalse\ntrue\n"
        } else {
            "true\ntrue\ntrue\ntrue\n"
        };
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
            expected,
            "{cpu:?}"
        );
    }
}
