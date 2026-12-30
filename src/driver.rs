//! The compilation pipeline:
//!
//! ```text
//! .luna --lex--> tokens --parse--> AST --resolve--> HIR --typeck--> TIR
//!       --ownership check--> TIR --fold constant globals--> TIR
//!       --lower--> LIR (+ runtime LIR) --codegen--> machine code --link--> executable
//! ```
//!
//! The machine code and executable format depend on the `Target`:
//! x86-64 + PE for Windows, x86-64 + ELF for Linux, AArch64 + Mach-O for macOS.
//!
//! The pipeline splits into a *frontend* (source → LIR, knows Luna but no
//! machine) and a *backend* (LIR → executable, knows the machine but not
//! Luna). LIR is the contract between them, which is why a `.lir` file can
//! skip the frontend entirely and go straight to the backend.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;

use crate::codegen;
use crate::diag::{Diagnostic, ErrorKind, SourceFile, Sources, Span};
use crate::link::{Image, macho, pe};
use crate::lir::{self, Module};
use crate::target::{LibraryTarget, Target};
use crate::{ast, consteval, hir, lexer, lower, ownership, parser, typeck};

/// The OS-independent part of the runtime library, compiled into every
/// program together with the target's OS layer.
pub const RUNTIME_CORE_LIR: &str = include_str!("runtime/core.lir");
/// Windows on the desktop: drawing and events, the same on every system
/// (the OS layer gives the rest, see the file).
pub const RUNTIME_GUI_LIR: &str = include_str!("runtime/gui.lir");
pub const RUNTIME_ENTRY: &str = "rt.start";
/// The OS layer's function that opens a window: a program that can reach
/// it is a GUI program (see `Options::console`).
pub const RUNTIME_WINDOW_OPEN: &str = "rt.sys_window_open";

pub struct Options<'a> {
    pub target: Target,
    pub cpu: codegen::Cpu,
    pub profile: bool,
    pub threads: usize,
    /// Produce an assembly listing.
    pub want_asm: bool,
    /// Name of the program, recorded in the executable where the format
    /// has a place for it (the macOS code signature).
    pub name: &'a str,
    /// Reads the files the program links (see `frontend_files`); without
    /// it, a program cannot link files.
    pub files: Option<Loader<'a>>,
    /// Keep the console of a program that opens windows. Such a program is
    /// otherwise built for Windows' GUI subsystem, so that no console
    /// window appears next to its own windows (it still prints to the
    /// terminal that starts it).
    pub console: bool,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Options {
            target: Target::default(),
            cpu: codegen::Cpu::default(),
            profile: false,
            threads: 4,
            want_asm: false,
            name: "luna",
            files: None,
            console: false,
        }
    }
}

#[derive(Default)]
pub struct Artifacts {
    pub ast: Option<String>,
    pub ir: Option<String>,
    pub asm: Option<String>,
    pub exe: Option<Vec<u8>>,
    pub warnings: Vec<String>,
}

pub struct CompileError {
    pub message: String,
}

fn render_all(sources: &Sources, diags: &[Diagnostic]) -> String {
    diags
        .iter()
        .map(|d| sources.render(d))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The standard library, written in Luna, in the files of `src/std` (by
/// the names messages show). It is compiled together with every program,
/// like the runtime; only the functions a program uses are compiled to
/// machine code. Its files are one library: each sees the others' names.
pub const STD: &[(&str, &str)] = &[
    ("std.luna", include_str!("std/std.luna")),
    ("stdd.luna", include_str!("std/stdd.luna")),
    ("gui.luna", include_str!("std/gui.luna")),
    ("gui_flex.luna", include_str!("std/gui_flex.luna")),
    ("gui_style.luna", include_str!("std/gui_style.luna")),
    ("gui_views.luna", include_str!("std/gui_views.luna")),
    ("tasks.luna", include_str!("std/tasks.luna")),
];

/// Reads the files a program links: given a path below the main file's
/// folder (`entity/try.luna`), its text, or `None` if there is no such file.
pub type Loader<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Compile Luna source to an LIR module (without the runtime). The program
/// cannot link other files.
pub fn frontend(src: &SourceFile, artifacts: &mut Artifacts) -> Result<Module, CompileError> {
    frontend_files(src, &|_| None, artifacts)
}

/// One file of a program.
struct File {
    /// Its path below the main file's folder: `main.luna`, `entity/try.luna`.
    path: String,
    source: SourceFile,
    base: usize,
    program: ast::Program,
    /// For each link, the file it links (an index into the files).
    targets: Vec<usize>,
    /// Existing prelude functions also available through this module.
    reexports: &'static [&'static str],
}

impl File {
    /// What its definitions are called globally: the main file's by their
    /// own names, the others' after their file (`entity/try.pred`).
    fn global(&self, index: usize, name: &str) -> String {
        if index == 0 || name.starts_with(crate::generics::SHARED_RESULT) {
            name.to_string()
        } else {
            format!("{}.{name}", self.path.trim_end_matches(".luna"))
        }
    }
}

/// Compile a Luna program to an LIR module (without the runtime). The main
/// file `src` can link other files (`| entity`), which `load` reads.
///
/// All files are read first, following the links from the main file (each
/// file once, so files may link each other in any way). Their definitions
/// then become one program: those of linked files get global names after
/// their file (`entity/try.pred`), so two files can define the same name,
/// and each file gets a table of what its names mean (`hir::FileNames`).
/// From there on, the compiler sees one program.
pub fn frontend_files(
    src: &SourceFile,
    load: Loader,
    artifacts: &mut Artifacts,
) -> Result<Module, CompileError> {
    frontend_project(src, load, artifacts, None)
}

fn frontend_project(
    src: &SourceFile,
    load: Loader,
    artifacts: &mut Artifacts,
    exports: Option<&mut Vec<String>>,
) -> Result<Module, CompileError> {
    let shared = exports.is_some();
    let main_path = std::path::Path::new(&src.name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "main.luna".into());
    let folder = std::path::Path::new(&src.name)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let mut files: Vec<File> = Vec::new();
    // Every file gets its own range of byte offsets (see `diag::Sources`).
    let mut next_base = 0;
    let mut add = |files: &mut Vec<File>, path: String, source: SourceFile| {
        let base = next_base;
        next_base += source.text.len() + 1;
        let fail = |files: &[File], source: &SourceFile, d: Diagnostic| {
            let mut all: Vec<(usize, &SourceFile)> =
                files.iter().map(|f| (f.base, &f.source)).collect();
            all.push((base, source));
            CompileError {
                message: Sources::new(all).render(&d),
            }
        };
        let tokens = lexer::lex_at(&source.text, base).map_err(|d| fail(files, &source, d))?;
        let program = parser::parse(tokens).map_err(|d| fail(files, &source, d))?;
        // Only the runtime can give a native function its body, and it
        // gives those of the standard library.
        let natives = program
            .defs
            .iter()
            .filter(|d| d.native)
            .map(|d| (&d.name, d.span));
        let in_trails = program
            .trails
            .iter()
            .flat_map(|t| &t.methods)
            .filter(|m| m.native)
            .map(|m| (&m.name, m.span));
        if let Some((name, span)) = natives.chain(in_trails).next() {
            return Err(fail(
                files,
                &source,
                Diagnostic::error(
                    ErrorKind::DefinitionError,
                    span,
                    format!(
                        "`{name}` is declared `native`, but only the standard library can declare native functions: the runtime or the compiler gives their bodies",
                    ),
                ),
            ));
        }
        files.push(File {
            path,
            source,
            base,
            program,
            targets: Vec::new(),
            reexports: &[],
        });
        Ok::<usize, CompileError>(files.len() - 1)
    };
    add(
        &mut files,
        main_path,
        SourceFile::new(src.name.clone(), src.text.clone()),
    )?;
    artifacts.ast = Some(ast::dump(&files[0].program));

    // Follow the links. A link `| entity` means `entity.luna` or, for a
    // folder of the same name, `entity/entity.luna`.
    let mut i = 0;
    while i < files.len() {
        for k in 0..files[i].program.links.len() {
            let link = &files[i].program.links[k];
            let span = link.path_span;
            let joined = link.path.join("/");
            let candidates = [
                format!("{joined}.luna"),
                format!("{joined}/{}.luna", link.path.last().unwrap()),
            ];
            let mut found: Vec<usize> = Vec::new();
            for path in &candidates {
                if let Some(j) = files.iter().position(|f| &f.path == path) {
                    found.push(j);
                } else if let Some(text) = load(path) {
                    let shown = folder.join(path).display().to_string();
                    found.push(add(&mut files, path.clone(), SourceFile::new(shown, text))?);
                }
            }
            // Keep both project spellings (e.g. math.luna and math/math.luna)
            // ahead of the built-in module. Reuse the ordinary file entry
            // so every importer sees the same types, aliases and overloads.
            if found.is_empty() {
                let bundled: Option<(&str, &'static [&str])> = match joined.as_str() {
                    "math" => Some((
                        include_str!("std/math.luna"),
                        &["sqrt", "abs", "min", "max", "floor", "round"],
                    )),
                    "http" => Some((include_str!("std/http.luna"), &[])),
                    "json" => Some((include_str!("std/json.luna"), &[])),
                    "fs" => Some((include_str!("std/fs.luna"), &[])),
                    "path" => Some((include_str!("std/path.luna"), &[])),
                    _ => None,
                };
                if let Some((text, reexports)) = bundled {
                    let source = SourceFile::new(format!("std/{joined}.luna"), text);
                    let j = add(&mut files, candidates[0].clone(), source)?;
                    files[j].reexports = reexports;
                    found.push(j);
                }
            }
            let error = |files: &[File], msg: String| {
                let all = files.iter().map(|f| (f.base, &f.source)).collect();
                CompileError {
                    message: Sources::new(all).render(&Diagnostic::error(
                        ErrorKind::SymbolNotFoundError,
                        span,
                        msg,
                    )),
                }
            };
            match found[..] {
                [j] => files[i].targets.push(j),
                [] => {
                    return Err(error(
                        &files,
                        format!(
                            "cannot find the file `{}` or `{}` to link (paths start at the folder of the main file)",
                            candidates[0], candidates[1]
                        ),
                    ));
                }
                _ => {
                    return Err(error(
                        &files,
                        format!(
                            "both `{}` and `{}` exist; move or rename one of them so that `{joined}` names one file",
                            candidates[0], candidates[1]
                        ),
                    ));
                }
            }
        }
        i += 1;
    }

    let std: Vec<(usize, SourceFile)> = STD
        .iter()
        .map(|(name, text)| {
            let base = next_base;
            next_base += text.len() + 1;
            (base, SourceFile::new(*name, *text))
        })
        .collect();
    let mut all: Vec<(usize, &SourceFile)> = files.iter().map(|f| (f.base, &f.source)).collect();
    all.extend(std.iter().map(|(base, f)| (*base, f)));
    let sources = Sources::new(all);
    let fail = |diags: &[Diagnostic]| CompileError {
        message: render_all(&sources, diags),
    };
    // The library's files, as one program.
    let mut library = ast::Program {
        links: Vec::new(),
        trails: Vec::new(),
        defs: Vec::new(),
    };
    for (i, (base, file)) in std.iter().enumerate() {
        let tokens = lexer::lex_at(&file.text, *base).map_err(|d| fail(&[d]))?;
        let mut part = parser::parse(tokens).map_err(|d| fail(&[d]))?;
        for d in &mut part.defs {
            d.file = files.len() + i;
        }
        for t in &mut part.trails {
            t.file = files.len() + i;
        }
        library.trails.extend(part.trails);
        library.defs.extend(part.defs);
    }
    intrinsics(&mut library);
    let in_library = |span: Span| std.iter().any(|(base, _)| sources.in_file(span, *base));
    // A main file's own definition of a name replaces the library's (all
    // of its definitions of that name) for the main file. The library
    // keeps using its own: those definitions get a name no program can
    // write (`std.sum`), and the library's calls are pointed at it.
    let own: HashSet<&str> = files[0]
        .program
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    let library_names: HashSet<String> = library
        .defs
        .iter()
        .filter(|d| !d.private)
        .map(|d| d.name.clone())
        .collect();
    let renames: HashMap<String, String> = library_names
        .iter()
        .filter(|n| own.contains(n.as_str()))
        .map(|n| (n.clone(), format!("std.{n}")))
        .collect();
    // The same for a trail: the library's own `Entry` becomes `std.Entry`
    // when the main file defines an `Entry`.
    let own_trails: HashSet<&str> = files[0]
        .program
        .trails
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    let mut global_renames = renames.clone();
    for trail in &mut library.trails {
        if !hir::embedded_trail(&trail.name) && own_trails.contains(trail.name.as_str()) {
            let new = format!("std.{}", trail.name);
            global_renames.insert(trail.name.clone(), new.clone());
            trail.name = new;
        }
    }
    let mut names = file_names(&files, &library_names, &renames).map_err(|d| fail(&[d]))?;
    // Prelude files share public functions, but each has its own private scope.
    // Resolve shadowed names here too, after local variables have been bound.
    names.extend(std.iter().map(|(_, file)| hir::FileNames {
        file: file.name.clone(),
        names: global_renames.clone(),
        hidden: own.iter().map(|&n| (n.to_owned(), None)).collect(),
        ..Default::default()
    }));
    for def in &mut library.defs {
        if def.private {
            // Keep the file in the symbol, independent of the order in STD.
            // '$' cannot be written in a Luna identifier.
            let file = names[def.file].file.trim_end_matches(".luna");
            let symbol = format!("std${file}.{}", def.name);
            names[def.file]
                .names
                .insert(def.name.clone(), symbol.clone());
            def.name = symbol;
        } else if let Some(new) = renames.get(&def.name) {
            def.name = new.clone();
        }
    }
    let mut program = ast::Program {
        links: Vec::new(),
        trails: Vec::new(),
        defs: Vec::new(),
    };
    let mut shared_results = HashSet::new();
    for (index, file) in files.iter().enumerate() {
        for def in &file.program.defs {
            let mut def = def.clone();
            def.name = file.global(index, &def.name);
            def.file = index;
            program.defs.push(def);
        }
        for trail in &file.program.trails {
            if trail.name.starts_with(crate::generics::SHARED_RESULT)
                && !shared_results.insert(&trail.name)
            {
                continue;
            }
            let mut trail = trail.clone();
            trail.name = file.global(index, &trail.name);
            trail.file = index;
            program.trails.push(trail);
        }
    }
    program.defs.extend(library.defs);
    for mut trail in library.trails {
        // An embedded trail (`Show`, `Int`, ...) has no values of its own;
        // any other trail of the library (`Entry`) is a trail like the
        // program's.
        trail.library = hir::embedded_trail(&trail.name);
        program.trails.push(trail);
    }
    let (hir, warnings) = hir::resolve_project(&program, &names, shared).map_err(|ds| fail(&ds))?;
    // Warnings about the library are not the program's business.
    artifacts.warnings.extend(
        warnings
            .iter()
            .filter(|w| w.span.is_none_or(|s| !in_library(s)))
            .map(|w| sources.render(w)),
    );
    // Each stage stops the pipeline on error: there is no point type
    // checking a program whose names do not resolve, and the later errors
    // would mostly be noise caused by the first one.
    let checked = if let Some(exports) = exports {
        use crate::types::Ty;
        let defs = &files[0].program.defs;
        if exports.is_empty() {
            let typed = defs
                .iter()
                .filter(|d| !d.private && d.sig.is_some() && d.name != "main");
            exports.extend(typed.map(|d| d.name.clone()));
        }
        if exports.is_empty() {
            return Err(CompileError {
                message: "--shared requires at least one explicitly typed export".into(),
            });
        }
        exports.sort();
        let mut roots = Vec::new();
        for name in exports.iter() {
            let invalid = || CompileError {
                message: format!(
                    "invalid export `{name}`: use a unique, explicitly typed top-level function with Int or Float arguments and Int, Float or Void result"
                ),
            };
            if defs
                .iter()
                .any(|d| d.private && (&d.name == name || name.strip_prefix('_') == Some(&d.name)))
            {
                return Err(CompileError {
                    message: format!("cannot export private function `{name}`"),
                });
            }
            let explicit = defs
                .iter()
                .any(|d| &d.name == name && !d.private && d.sig.is_some());
            let portable = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if !explicit || !portable {
                return Err(invalid());
            }
            let [id] = hir.groups.get(name).ok_or_else(invalid)?.as_slice() else {
                return Err(invalid());
            };
            let f = &hir.funcs[*id];
            let numeric = |t: Ty| t == Ty::INT || t == Ty::FLOAT;
            if !f.param_tys.iter().copied().all(numeric)
                || !f.ret.is_some_and(|t| numeric(t) || t == Ty::VOID)
                || roots.last().is_some_and(|(last, _)| last == id)
            {
                return Err(invalid());
            }
            roots.push((*id, f.param_tys.clone()));
        }
        typeck::check_roots(&hir, &roots)
    } else {
        typeck::check(&hir)
    };
    let mut tir = checked.map_err(|ds| fail(&ds))?;
    artifacts.warnings.extend(
        tir.warnings
            .iter()
            .filter(|w| w.span.is_none_or(|s| !in_library(s)))
            .map(|w| sources.render(w)),
    );
    ownership::check(&tir).map_err(|ds| fail(&ds))?;
    consteval::fold_globals(&mut tir);
    let mut module = lower::lower_project(&tir, !shared);
    lir::opt::optimize_module(&mut module);
    Ok(module)
}

/// What the names in each file mean (see `hir::FileNames`): the file's own
/// definitions, the files it links whole (`et.pred`), and the definitions
/// it links by name. A linked file does not see the main file's
/// definitions; where it uses one of their names, it means the standard
/// library's or a built-in function, if there is one.
fn file_names(
    files: &[File],
    library: &HashSet<String>,
    renames: &HashMap<String, String>,
) -> Result<Vec<hir::FileNames>, Diagnostic> {
    // A file's definitions and trails share one set of names.
    let defined = |j: usize, public_only: bool| -> HashMap<String, String> {
        let program = &files[j].program;
        program
            .defs
            .iter()
            .filter(|d| !public_only || !d.private)
            .map(|d| &d.name)
            .chain(program.trails.iter().map(|t| &t.name))
            .map(|n| (n.clone(), files[j].global(j, n)))
            .chain(files[j].reexports.iter().map(|&n| {
                (
                    n.to_owned(),
                    renames.get(n).cloned().unwrap_or_else(|| n.to_owned()),
                )
            }))
            .collect()
    };
    let mut tables = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let mut table = hir::FileNames {
            file: file.path.clone(),
            names: defined(i, false),
            ..Default::default()
        };
        // Where each name came from, for the error when two links clash.
        let mut linked_at: HashMap<String, Span> = HashMap::new();
        for (link, &j) in file.program.links.iter().zip(&file.targets) {
            let theirs = hir::FileExports {
                file: files[j].path.clone(),
                names: defined(j, true),
                private: files[j]
                    .program
                    .defs
                    .iter()
                    .filter(|d| d.private)
                    .map(|d| d.name.clone())
                    .collect(),
            };
            match &link.names {
                None => {
                    let (alias, span) = link
                        .aliases
                        .first()
                        .cloned()
                        .unwrap_or_else(|| (link.path.last().unwrap().clone(), link.path_span));
                    if table.files.contains_key(&alias) {
                        return Err(Diagnostic::error(
                            ErrorKind::DefinitionError,
                            span,
                            format!(
                                "two files are linked as `{alias}`; give one of them another name with `>`"
                            ),
                        ));
                    }
                    table.files.insert(alias, theirs);
                }
                Some(picked) => {
                    for (k, (name, span)) in picked.iter().enumerate() {
                        let global = theirs.lookup(name).map_err(|reason| {
                            Diagnostic::error(ErrorKind::SymbolNotFoundError, *span, reason)
                        })?;
                        let (local, local_span) = link.aliases.get(k).unwrap_or(&picked[k]);
                        if let Some(&before) = linked_at.get(local) {
                            if table.names[local] != *global {
                                return Err(Diagnostic::error(
                                    ErrorKind::DefinitionError,
                                    *local_span,
                                    format!("`{local}` is linked twice, from different files"),
                                )
                                .with_note(before, "linked here first"));
                            }
                        } else if table.names.contains_key(local) {
                            return Err(Diagnostic::error(
                                ErrorKind::DefinitionError,
                                *local_span,
                                format!(
                                    "`{local}` is defined in this file and linked from `{}`; give the linked one another name with `>`",
                                    files[j].path
                                ),
                            ));
                        }
                        table.names.insert(local.clone(), global.clone());
                        linked_at.insert(local.clone(), *local_span);
                    }
                }
            }
        }
        if i > 0 {
            let main = &files[0].program;
            let main_names = main
                .defs
                .iter()
                .map(|d| &d.name)
                .chain(main.trails.iter().map(|t| &t.name));
            for n in main_names {
                if table.names.contains_key(n) {
                    continue;
                }
                let instead = library
                    .contains(n)
                    .then(|| renames.get(n).cloned().unwrap_or_else(|| n.clone()));
                table.hidden.insert(n.clone(), instead);
            }
        }
        tables.push(table);
    }
    Ok(tables)
}

/// The functions the trails of the standard library declare `native`
/// (`native len :: Int` in `trail Array`) are given by the compiler, for
/// the values of that trail. Each becomes a function of its own, which
/// takes the value first, borrowed: `len @self :: Array -> Int`. A call
/// then chooses among them like among any definitions (`len` of a string
/// or of an array). `-> Self` gives a value of the type it was called on,
/// `-> Element` one of its elements.
/// The functions of embedded trails that take the value they are called on
/// instead of borrowing it.
const TAKES_THE_VALUE: &[&str] = &["arrange"];

fn intrinsics(library: &mut ast::Program) {
    for trail in &mut library.trails {
        let (natives, methods) = std::mem::take(&mut trail.methods)
            .into_iter()
            .partition(|m| m.native);
        trail.methods = methods;
        for m in natives {
            let named = |n: &str| ast::TypeAnn {
                kind: ast::TypeAnnKind::Name(n.to_string()),
                span: m.span,
            };
            let mut sig = m.sig.expect("the parser requires a signature");
            let (ret, written) = match sig.ret.as_ref().map(|r| &r.kind) {
                Some(ast::TypeAnnKind::Name(n)) if n == "Self" => {
                    (ast::IntrinsicRet::Receiver, Some(named(&trail.name)))
                }
                Some(ast::TypeAnnKind::Name(n)) if n == "Element" => {
                    (ast::IntrinsicRet::Element, Some(named("Any")))
                }
                _ => (ast::IntrinsicRet::Declared, sig.ret.clone()),
            };
            sig.ret = written;
            sig.params.insert(0, named(&trail.name));
            let mut params = m.params;
            params.insert(
                0,
                ast::Param {
                    name: "self".into(),
                    span: m.span,
                    pattern: None,
                    // `arrange` moves the elements into a new order, so it
                    // takes the array; every other one only reads it.
                    borrowed: !TAKES_THE_VALUE.contains(&m.name.as_str()),
                },
            );
            library.defs.push(ast::Def {
                private: m.private,
                variables: Vec::new(),
                name: m.name.clone(),
                name_span: m.span,
                params,
                sig: Some(sig),
                body: ast::Block { stmts: Vec::new() },
                span: m.span,
                native: true,
                file: trail.file,
                intrinsic: Some(ast::Intrinsic {
                    trail: trail.name.clone(),
                    name: m.name,
                    ret,
                }),
            });
        }
    }
}

/// The runtime library for a target: the core plus the target's OS layer.
///
/// Every program needs support code it does not spell out: turning a float
/// into digits, allocating memory, writing to the terminal. Like C's libc,
/// that code is the "runtime library". Here it is LIR text compiled into the
/// executable alongside the program, so programs need no extra library
/// installed.
pub fn runtime_module(target: Target) -> Module {
    let parse = |file: &str, text: &str| {
        lir::parse::parse_module(text).unwrap_or_else(|e| panic!("runtime {file} is invalid: {e}"))
    };
    let mut module = parse("core.lir", RUNTIME_CORE_LIR);
    module.extend(parse("gui.lir", RUNTIME_GUI_LIR));
    module.extend(parse("tasks.lir", include_str!("runtime/tasks.lir")));
    module.extend(parse(target.name(), target.runtime_os_lir()));
    module
}

/// Compile a complete LIR module (program + runtime) to an executable.
pub fn backend(
    mut module: Module,
    opts: &Options,
    artifacts: &mut Artifacts,
) -> Result<(), CompileError> {
    // Check even unused runtime definitions before optimizing the combined IR.
    let verify = |module: &Module| {
        lir::verify::verify_module(module).map_err(|e| CompileError {
            message: format!("internal error: invalid IR: {e}"),
        })
    };
    verify(&module)?;
    // The task adapters can acquire additional callers during specialization.
    // Treat their incoming parameters as externally supplied.
    lir::opt::optimize_linked(
        &mut module,
        &[
            RUNTIME_ENTRY,
            "rt.task_alloc",
            "rt.task_free",
            "rt.task_stack_limit",
            "rt.task_outbuf",
            "rt.task_capture",
            "rt.task_filebuf",
        ],
    )
    .map_err(|message| CompileError { message })?;
    // Determine runtime features from live code only. Keep the full runtime
    // available here because specializing the allocator adds new references.
    let live = lir::opt::reachable_symbols(&module, &[RUNTIME_ENTRY]);
    let gui =
        opts.target == Target::WindowsX64 && !opts.console && live.contains(RUNTIME_WINDOW_OPEN);
    if opts.target == Target::WindowsX64
        && !gui
        && let Some(start) = module.funcs.iter_mut().find(|f| f.name == RUNTIME_ENTRY)
    {
        // Only GUI-subsystem programs need to attach to a parent console.
        for block in &mut start.blocks {
            block
                .insts
                .retain(|i| !matches!(&i.op, lir::Op::Call(name, _) if name == "rt.win_console"));
        }
    }
    if live.contains("rt.task_spawn") {
        // Leave single-threaded programs on the original allocator and
        // static buffers. A worker has its own formatting and file scratch.
        for f in &mut module.funcs {
            if f.name.starts_with("rt.task_") || matches!(f.name.as_str(), "rt.free" | "rt.alloc") {
                continue;
            }
            for inst in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
                match &mut inst.op {
                    lir::Op::Call(name, _) if name == "rt.alloc" || name == "rt.free" => {
                        *name = name.replacen("rt.", "rt.task_", 1);
                    }
                    lir::Op::Addr(name)
                        if matches!(
                            name.as_str(),
                            "rt.stack_limit" | "rt.outbuf" | "rt.capture" | "rt.filebuf"
                        ) =>
                    {
                        inst.op = lir::Op::Call(name.replacen("rt.", "rt.task_", 1), vec![]);
                    }
                    _ => {}
                }
            }
        }
    }
    // The textual IR, assembly listing and linker must see the same module.
    lir::opt::remove_unreachable(&mut module, RUNTIME_ENTRY);
    verify(&module)?;
    artifacts.ir = Some(format!(
        "; Luna IR generated by lunac {}\n\n{}",
        env!("CARGO_PKG_VERSION"),
        lir::print::print_module(&module)
    ));
    let module = &module;
    let (code, image) = match opts.target {
        Target::LinuxX64 => {
            let code = codegen::x86_64::compile_sysv(module, opts.cpu);
            let image = crate::link::elf::executable(module, &code, RUNTIME_ENTRY);
            (code, image)
        }
        Target::WindowsX64 => {
            let code = codegen::x86_64::compile_for(module, opts.cpu);
            let subsystem = if gui {
                pe::Subsystem::Gui
            } else {
                pe::Subsystem::Console
            };
            let image = pe::link(module, &code, RUNTIME_ENTRY, subsystem);
            (code, image)
        }
        Target::MacosArm64 => {
            if matches!(opts.cpu.simd, codegen::Simd::Avx2 | codegen::Simd::Avx512) {
                return Err(CompileError {
                    message: "AVX targets require windows-x64 or linux-x64".into(),
                });
            }
            let code = codegen::aarch64::compile_for(module, opts.cpu);
            let image = macho::link(module, &code, RUNTIME_ENTRY, opts.name);
            (code, image)
        }
    };
    let image: Image = image.map_err(|e| CompileError {
        message: format!("link error: {e}"),
    })?;
    if opts.want_asm {
        let mut listing = String::new();
        for f in &code {
            listing.push_str(&format!("{}:\n", f.name));
            listing.push_str(&f.render_listing(image.func_addrs[&f.name]));
            listing.push('\n');
        }
        artifacts.asm = Some(listing);
    }
    artifacts.exe = Some(image.bytes);
    Ok(())
}

/// Build a shared object exposing only scalar C ABI symbols. Do not pull
/// in process startup, stdio, thread pools or a second Luna heap.
pub fn compile_library(
    src: &SourceFile,
    opts: &Options,
    requested: &[String],
    target: LibraryTarget,
) -> Result<Artifacts, CompileError> {
    let mut artifacts = Artifacts::default();
    if target == LibraryTarget::Native(Target::MacosArm64)
        && matches!(opts.cpu.simd, codegen::Simd::Avx2 | codegen::Simd::Avx512)
    {
        return Err(CompileError {
            message: "x64 features require a Windows or Linux x64 library".into(),
        });
    }
    let mut exports = requested.to_vec();
    let mut module = frontend_project(
        src,
        opts.files.unwrap_or(&|_| None),
        &mut artifacts,
        Some(&mut exports),
    )?;
    let roots: Vec<_> = exports.iter().map(String::as_str).collect();
    lir::opt::retain_roots(&mut module, &roots);
    if opts.cpu.contract {
        lir::opt::contract_products(&mut module);
    }
    for name in &exports {
        if !module.funcs.iter().any(|f| &f.name == name) {
            return Err(CompileError {
                message: format!("ambiguous export {name}"),
            });
        }
    }
    lir::verify::verify_module(&module).map_err(|err| CompileError {
        message: format!(
            "shared libraries must be self-contained and use no process runtime: {err}"
        ),
    })?;
    lir::opt::optimize_linked(&mut module, &roots).map_err(|message| CompileError { message })?;
    lir::opt::retain_roots(&mut module, &roots);
    lir::verify::verify_module(&module).map_err(|message| CompileError { message })?;
    artifacts.ir = Some(lir::print::print_module(&module));
    let (code, image) = match target {
        LibraryTarget::Native(Target::LinuxX64) => {
            let code = codegen::x86_64::compile_sysv(&module, opts.cpu);
            let image = crate::link::elf::library(&code, &exports);
            (code, image)
        }
        LibraryTarget::Native(Target::WindowsX64) => {
            let code = codegen::x86_64::compile_for(&module, opts.cpu);
            let image = pe::library(&module, &code, opts.name, &exports);
            (code, image)
        }
        LibraryTarget::Native(Target::MacosArm64) => {
            let code = codegen::aarch64::compile_for(&module, opts.cpu);
            let image = macho::library(&module, &code, opts.name, &exports);
            (code, image)
        }
    };
    let image = image.map_err(|message| CompileError { message })?;
    if opts.want_asm {
        let mut listing = String::new();
        for f in &code {
            listing.push_str(&format!(
                "{}:\n{}\n",
                f.name,
                f.render_listing(image.func_addrs[&f.name])
            ));
        }
        artifacts.asm = Some(listing);
    }
    artifacts.exe = Some(image.bytes);
    Ok(artifacts)
}

pub enum Input<'a> {
    Luna(&'a SourceFile),
    Lir(&'a str),
}

pub fn compile(input: Input, opts: &Options) -> Result<Artifacts, CompileError> {
    let mut artifacts = Artifacts::default();
    let module = match input {
        Input::Luna(src) => {
            let mut program = match opts.files {
                Some(load) => frontend_files(src, load, &mut artifacts)?,
                None => frontend(src, &mut artifacts)?,
            };
            if opts.cpu.contract {
                lir::opt::contract_products(&mut program);
            }
            if opts.profile {
                lir::profile::instrument(&mut program);
            }
            if !(1..=16).contains(&opts.threads) {
                return Err(CompileError {
                    message: "--threads must be between 1 and 16".into(),
                });
            }
            if opts.threads > 1 {
                lir::parallel::split(&mut program, opts.target, opts.threads);
            }
            let mut runtime = runtime_module(opts.target);
            // Bake the same task budget into the GUI depth pass and emitted LIR.
            let limit = runtime
                .data
                .iter_mut()
                .find(|d| d.name == "rt.gui_depth_tasks")
                .unwrap();
            limit.items = vec![lir::DataItem::I64(opts.threads as i64)];
            let mut module = program;
            module.extend(runtime);
            module
        }
        Input::Lir(text) => {
            let mut module = lir::parse::parse_module(text).map_err(|e| CompileError {
                message: format!("error: {e}"),
            })?;
            if !module.funcs.iter().any(|f| f.name == RUNTIME_ENTRY) {
                module.extend(runtime_module(opts.target));
            }
            // A hand-written program gets the plain `rt.out_hook`.
            if !module.funcs.iter().any(|f| f.name == "rt.out_hook") {
                module.funcs.push(lower::out_hook(false));
            }
            module
        }
    };
    backend(module, opts, &mut artifacts)?;
    Ok(artifacts)
}

/// Write an executable file and make it executable.
///
/// An existing file is removed first rather than overwritten: macOS caches
/// the code signature of a file, and a program rewritten in place is killed
/// when it starts.
pub fn write_executable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}
