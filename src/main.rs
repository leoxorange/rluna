//! `lunac` — command-line driver for the Luna compiler.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
mod packages;

use rluna::codegen::{Cpu, Simd};
use rluna::diag::SourceFile;
use rluna::driver::{self, Input};
use rluna::target::{LibraryTarget, Target};

const USAGE: &str = "\
Usage: lunac <file.luna | file.lir> [options] [-- <program arguments>]
       lunac pkg init NAME [VERSION] | add DIRECTORY | remove NAME | list | pack NEW_DIRECTORY

Options:
  -o <path>         Write the executable to <path> (default: the input
                    file name, with `.exe` for Windows)
  --target=<name>   Compile for another system (default: this one):
                      macos-arm64   Apple silicon Mac (Mach-O)
                      windows-x64   64-bit Windows (PE .exe)
                      linux-x64     ELF shared libraries only
  --shared          Build a scalar C ABI library (.dll, .dylib, .so)
  --export=<names>  Comma-separated public functions (default all typed functions)
  --cpu=<mode>      generic (default SSE2/NEON), scalar, or native
  --features=<set>  x64 target avx2 or avx512f, optionally followed by ,fma
  --threads=<n>     Map and depth tasks (1..16, default 4, 1 runs serially)
  --profile         Report function calls and inclusive microseconds on stderr
  --fast-math       Allow fused multiply-add on supported targets
  --emit=<kinds>    Also write intermediate files next to the output,
                    comma-separated:
                      ast   parsed syntax tree      (<name>.ast)
                      ir    Luna IR (LIR)           (<name>.lir)
                      asm   machine code listing    (<name>.asm)
  -r, --run         Run the program after compiling it, with the
                    arguments after `--`
  --console         Keep the console of a program that opens windows
                    (on Windows such a program is otherwise built
                    without one, like other GUI programs)
  -h, --help        Show this help
  -V, --version     Show the compiler version
";

struct Options {
    input: PathBuf,
    output: Option<PathBuf>,
    target: Target,
    cpu: Cpu,
    shared: bool,
    library_target: LibraryTarget,
    exports: Vec<String>,
    profile: bool,
    threads: usize,
    emit_ast: bool,
    emit_ir: bool,
    emit_asm: bool,
    run: bool,
    console: bool,
    /// What `--run` gives the program: everything after `--`.
    program_args: Vec<String>,
}

fn parse_args() -> Result<Option<Options>, String> {
    let mut args = std::env::args().skip(1);
    let mut input = None;
    let mut cpu_mode = None;
    let mut fast = false;
    let mut opts = Options {
        input: PathBuf::new(),
        output: None,
        target: Target::default(),
        cpu: Cpu::default(),
        shared: false,
        library_target: LibraryTarget::Native(Target::default()),
        exports: Vec::new(),
        profile: false,
        threads: 4,
        emit_ast: false,
        emit_ir: false,
        emit_asm: false,
        run: false,
        console: false,
        program_args: Vec::new(),
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("lunac {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-o" => opts.output = Some(args.next().ok_or("`-o` needs a path")?.into()),
            "-r" | "--run" => opts.run = true,
            _ if arg.starts_with("--threads=") => {
                opts.threads = arg["--threads=".len()..]
                    .parse()
                    .ok()
                    .filter(|n| (1..=16).contains(n))
                    .ok_or("--threads requires 1..16")?
            }
            "--shared" => opts.shared = true,
            _ if arg.starts_with("--export=") => opts
                .exports
                .extend(arg["--export=".len()..].split(',').map(str::to_owned)),
            "--profile" => opts.profile = true,
            "--fast-math" => fast = true,
            _ if arg.starts_with("--cpu=") || arg.starts_with("--features=") => {
                if cpu_mode.replace(arg).is_some() {
                    return Err("select only one of --cpu and --features".into());
                }
            }
            "--console" => opts.console = true,
            "--" => {
                opts.program_args = args.by_ref().collect();
                if !opts.run {
                    return Err(
                        "arguments after `--` are for the program, which only `-r` runs".into(),
                    );
                }
            }
            _ if arg.starts_with("--target=") => {
                let name = &arg["--target=".len()..];
                opts.library_target = if name == "linux-x64" {
                    LibraryTarget::LinuxX64
                } else {
                    opts.target = Target::from_name(name)
                        .ok_or_else(|| format!("unknown target `{name}`"))?;
                    LibraryTarget::Native(opts.target)
                };
            }
            _ if arg.starts_with("--emit=") => {
                for kind in arg["--emit=".len()..].split(',') {
                    match kind {
                        "ast" => opts.emit_ast = true,
                        "ir" | "lir" => opts.emit_ir = true,
                        "asm" => opts.emit_asm = true,
                        "exe" | "" => {}
                        _ => return Err(format!("unknown --emit kind `{kind}`")),
                    }
                }
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option `{arg}`")),
            _ => {
                if input.replace(PathBuf::from(&arg)).is_some() {
                    return Err("only one input file is supported".into());
                }
            }
        }
    }
    opts.input = input.ok_or("no input file")?;
    if !opts.shared && (opts.library_target == LibraryTarget::LinuxX64 || !opts.exports.is_empty())
    {
        return Err("--target=linux-x64 and --export require --shared".into());
    }
    if opts.shared
        && (opts.run || opts.profile || opts.input.extension().is_some_and(|e| e == "lir"))
    {
        return Err(
            "--shared requires Luna source and cannot be combined with -r or --profile".into(),
        );
    }
    opts.cpu = match cpu_mode.as_deref() {
        None | Some("--cpu=generic") => Cpu {
            simd: Simd::Baseline,
            contract: fast && opts.library_target == LibraryTarget::Native(Target::MacosArm64),
        },
        Some("--cpu=scalar") => Cpu {
            simd: Simd::Scalar,
            contract: false,
        },
        Some("--cpu=native")
            if Target::host().map(LibraryTarget::Native) == Some(opts.library_target)
                || (opts.library_target == LibraryTarget::LinuxX64
                    && cfg!(all(target_os = "linux", target_arch = "x86_64"))) =>
        {
            Cpu::native(fast)
        }
        Some("--cpu=native") => return Err("--cpu=native requires the host target".into()),
        Some(mode) => {
            let features = mode
                .strip_prefix("--features=")
                .ok_or_else(|| format!("unknown CPU option {mode}"))?;
            let simd = match features.strip_suffix(",fma").unwrap_or(features) {
                "avx2" => Simd::Avx2,
                "avx512f" => Simd::Avx512,
                _ => return Err(format!("unsupported features {features}")),
            };
            let contract = fast && features.ends_with(",fma");
            if opts.run && opts.target == Target::WindowsX64 && Target::host() == Some(opts.target)
            {
                let host = Cpu::native(true);
                if (simd == Simd::Avx512 && host.simd != Simd::Avx512)
                    || host.simd == Simd::Baseline
                    || (contract && !host.contract)
                {
                    return Err("cannot run requested CPU features on this host".into());
                }
            }
            Cpu { simd, contract }
        }
    };
    Ok(Some(opts))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn write_executable(path: &Path, bytes: &[u8]) -> Result<(), String> {
    driver::write_executable(path, bytes)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn run() -> Result<ExitCode, String> {
    if std::env::args().nth(1).as_deref() == Some("pkg") {
        packages::command(&std::env::args().skip(2).collect::<Vec<_>>())?;
        return Ok(ExitCode::SUCCESS);
    }
    let Some(opts) = parse_args().map_err(|e| format!("{e}\n\n{USAGE}"))? else {
        return Ok(ExitCode::SUCCESS);
    };
    let text = std::fs::read_to_string(&opts.input)
        .map_err(|e| format!("cannot read {}: {e}", opts.input.display()))?;
    let extension = if opts.shared {
        opts.library_target.extension()
    } else {
        opts.target.exe_extension()
    };
    let output = opts
        .output
        .clone()
        .unwrap_or_else(|| opts.input.with_extension(extension));
    if output == opts.input {
        return Err(format!(
            "the executable would overwrite {}; choose another name with -o",
            opts.input.display()
        ));
    }
    let name = output
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "luna".into());
    let is_lir = opts.input.extension().is_some_and(|e| e == "lir");

    if is_lir && opts.profile {
        return Err("--profile requires a .luna input".into());
    }
    let source = SourceFile::new(opts.input.display().to_string(), text);
    let input = if is_lir {
        Input::Lir(&source.text)
    } else {
        Input::Luna(&source)
    };
    // Linked files are found below the main file's folder.
    let folder = opts.input.parent().unwrap_or(Path::new("")).to_path_buf();
    let deps = packages::dependencies(&folder)?;
    let load = move |path: &str| {
        let name = path.split('/').next()?.trim_end_matches(".luna");
        let local = folder.join(format!("{name}.luna")).exists()
            || folder.join(name).join(format!("{name}.luna")).exists();
        if !local && let Some(root) = deps.get(name) {
            return std::fs::read_to_string(root.join(path)).ok();
        }
        std::fs::read_to_string(folder.join(path)).ok()
    };
    let compile_opts = driver::Options {
        target: opts.target,
        cpu: opts.cpu,
        profile: opts.profile,
        threads: opts.threads,
        want_asm: opts.emit_asm,
        name: &name,
        files: Some(&load),
        console: opts.console || opts.profile,
    };
    let compiled = if opts.shared {
        driver::compile_library(&source, &compile_opts, &opts.exports, opts.library_target)
    } else {
        driver::compile(input, &compile_opts)
    };
    let artifacts = match compiled {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{}", e.message.trim_end());
            return Ok(ExitCode::FAILURE);
        }
    };
    for w in &artifacts.warnings {
        eprintln!("{}", w.trim_end());
    }

    if opts.emit_ast
        && let Some(ast) = &artifacts.ast
    {
        write(&output.with_extension("ast"), ast.as_bytes())?;
    }
    if opts.emit_ir
        && !is_lir
        && let Some(ir) = &artifacts.ir
    {
        write(&output.with_extension("lir"), ir.as_bytes())?;
    }
    if opts.emit_asm
        && let Some(asm) = &artifacts.asm
    {
        write(&output.with_extension("asm"), asm.as_bytes())?;
    }
    write_executable(&output, artifacts.exe.as_deref().unwrap_or_default())?;

    if opts.run {
        if Target::host() != Some(opts.target) {
            return Err(format!(
                "cannot run a {} program on this system",
                opts.target
            ));
        }
        let path = std::path::absolute(&output).map_err(|e| e.to_string())?;
        let status = std::process::Command::new(&path)
            .args(&opts.program_args)
            .status()
            .map_err(|e| format!("cannot run {}: {e}", path.display()))?;
        return Ok(ExitCode::from(status.code().unwrap_or(1) as u8));
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("lunac: {e}");
            ExitCode::FAILURE
        }
    }
}
