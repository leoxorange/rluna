//! Linux x86-64 ELF shared objects and position-independent executables.
//! All local references are relative. Only executable imports need relocations.
use super::Image;
use crate::codegen::{CodeFunc, RelocKind};
use std::collections::HashMap;

fn pad(out: &mut Vec<u8>, align: usize) -> u64 {
    out.resize(out.len().next_multiple_of(align), 0);
    out.len() as u64
}
fn words(out: &mut Vec<u8>, values: &[u64]) {
    for &v in values {
        out.extend(v.to_le_bytes());
    }
}

pub fn library(code: &[CodeFunc], exports: &[String]) -> Result<Image, String> {
    let mut out = vec![0; 64 + 4 * 56]; // ELF header and four program headers
    let mut addrs = HashMap::new();
    let text = pad(&mut out, 16);
    for f in code {
        let offset = pad(&mut out, 16);
        addrs.insert(f.name.clone(), offset);
        out.extend(&f.code);
    }
    relocate(&mut out, code, &addrs)?;
    let text_size = out.len() as u64 - text;
    let strings = out.len() as u64;
    out.push(0);
    let mut symbols = vec![0; 24]; // STN_UNDEF
    for name in exports {
        let offset = out.len() as u64 - strings;
        out.extend(name.bytes());
        out.push(0);
        let size = code
            .iter()
            .find(|f| f.name == *name)
            .ok_or("missing export")?
            .code
            .len();
        // st_name, STB_GLOBAL | STT_FUNC, STV_DEFAULT, section #1
        words(
            &mut symbols,
            &[offset | 0x0001_0012_0000_0000, addrs[name], size as u64],
        );
    }
    let string_size = out.len() as u64 - strings;
    let sym = pad(&mut out, 8);
    out.extend(&symbols);
    // A single SysV bucket chains every exported symbol in name order.
    let hash = out.len() as u64;
    let count = exports.len() as u32 + 1;
    for word in [1, count, 1, 0].into_iter().chain(2..count).chain([0]) {
        out.extend(word.to_le_bytes());
    }
    let hash_size = out.len() as u64 - hash;
    let dynamic = pad(&mut out, 4096);
    words(
        &mut out,
        &[4, hash, 5, strings, 6, sym, 10, string_size, 11, 24, 0, 0],
    );
    let dyn_size = out.len() as u64 - dynamic;
    let shstr = out.len() as u64;
    let names = b"\0.text\0.dynstr\0.dynsym\0.hash\0.dynamic\0.shstrtab\0";
    out.extend(names);
    let sections = pad(&mut out, 8);
    words(&mut out, &[0; 8]);
    for (name, ty, flags, off, size, link, info, align, entsize) in [
        (1, 1, 6, text, text_size, 0, 0, 16, 0),
        (7, 3, 2, strings, string_size, 0, 0, 1, 0),
        (15, 11, 2, sym, symbols.len() as u64, 2, 1, 8, 24),
        (23, 5, 2, hash, hash_size, 3, 0, 4, 4),
        (29, 6, 3, dynamic, dyn_size, 2, 0, 8, 16),
        (38, 3, 0, shstr, names.len() as u64, 0, 0, 1, 0),
    ] {
        words(
            &mut out,
            &[
                name | ty << 32,
                flags,
                if flags != 0 { off } else { 0 },
                off,
                size,
                link | info << 32,
                align,
                entsize,
            ],
        );
    }
    let mut header = Vec::from(*b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    words(
        &mut header,
        &[
            0x0000_0001_003e_0003,
            0,
            64,
            sections,
            0x0038_0040_0000_0000,
            0x0006_0007_0040_0004,
        ],
    );
    // RX code, RW dynamic section, PT_DYNAMIC, non-executable GNU stack.
    for (typ, flags, off, size, align) in [
        (1, 5, 0, dynamic, 4096),
        (1, 6, dynamic, dyn_size, 4096),
        (2, 6, dynamic, dyn_size, 8),
        (0x6474e551, 6, 0, 0, 16),
    ] {
        words(
            &mut header,
            &[typ | flags << 32, off, off, off, size, size, align],
        );
    }
    out[..header.len()].copy_from_slice(&header);
    Ok(Image {
        bytes: out,
        func_addrs: addrs,
    })
}

fn relocate(out: &mut [u8], code: &[CodeFunc], addrs: &HashMap<String, u64>) -> Result<(), String> {
    for f in code {
        for r in &f.relocs {
            if r.kind != RelocKind::Rel32 {
                return Err("expected x64 relative code".into());
            }
            let at = addrs[&f.name] as usize + r.offset;
            let target = addrs
                .get(&r.symbol)
                .ok_or_else(|| format!("unresolved reference {}", r.symbol))?;
            let delta = i32::try_from(*target as i64 - at as i64 - 4)
                .map_err(|_| "relative call is out of range")?;
            out[at..at + 4].copy_from_slice(&delta.to_le_bytes());
        }
    }
    Ok(())
}

/// Build a PIE with eagerly relocated imports. The loader protects the GOT
/// and dynamic table after relocation. Mutable Luna data starts on a new page.
pub fn executable(
    module: &crate::lir::Module,
    code: &[CodeFunc],
    entry: &str,
) -> Result<Image, String> {
    use crate::codegen::import_symbol;
    const PAGE: usize = 4096;
    const PHNUM: u64 = 7;
    let mut out = vec![0; (64 + PHNUM * 56) as usize];
    let interp = out.len() as u64;
    let loader = b"/lib64/ld-linux-x86-64.so.2\0";
    out.extend(loader);

    // Linux enters with an aligned stack containing argc, argv..., envp...
    // and the loader finalizer in rdx. Pass these to __libc_start_main.
    let start = pad(&mut out, 16);
    out.extend([
        0x31, 0xed, // xor ebp,ebp
        0x49, 0x89, 0xd1, // mov r9,rdx
        0x5e, // pop rsi (argc)
        0x48, 0x89, 0xe2, // mov rdx,rsp (argv)
        0x48, 0x83, 0xe4, 0xf0, // and rsp,-16
        0x50, 0x54, // padding, stack_end
        0x45, 0x31, 0xc0, 0x31, 0xc9, // clear fini, init
        0x48, 0x8d, 0x3d, // lea rdi,[rip+main]
    ]);
    let main_fix = out.len();
    out.extend([0, 0, 0, 0, 0xff, 0x15]); // call [rip+__libc_start_main]
    let libc_fix = out.len();
    out.extend([0, 0, 0, 0, 0xf4]);
    let mut addrs = HashMap::new();
    for f in code {
        addrs.insert(f.name.clone(), pad(&mut out, 16));
        out.extend(&f.code);
    }

    let strings = out.len() as u64;
    out.extend(b"\0libc.so.6\0");
    let mut symbols = vec![0; 24];
    let mut imports = vec![(import_symbol("libc.__libc_start_main"), "__libc_start_main")];
    for e in &module.externs {
        let name = e
            .imported()
            .strip_prefix("libc.")
            .ok_or_else(|| format!("unsupported Linux import {}", e.imported()))?;
        imports.push((import_symbol(&e.name), name));
    }
    for (_, name) in &imports {
        words(
            &mut symbols,
            &[(out.len() as u64 - strings) | (0x12 << 32), 0, 0],
        );
        out.extend(name.bytes());
        out.push(0);
    }
    let strsize = out.len() as u64 - strings;
    let sym = pad(&mut out, 8);
    out.extend(symbols);
    let hash = out.len() as u64;
    // All symbols are undefined, so lookup in this image always misses.
    for word in [1, imports.len() as u32 + 1, 0] {
        out.extend(word.to_le_bytes());
    }
    out.resize(out.len() + 4 * (imports.len() + 1), 0);
    let rela = pad(&mut out, 8);
    let relsize = 24 * imports.len() as u64;
    let got = (rela + relsize).next_multiple_of(PAGE as u64);
    for (i, (slot, _)) in imports.iter().enumerate() {
        let addr = got + 8 * i as u64;
        addrs.insert(slot.clone(), addr);
        // Elf64_Rela, R_X86_64_GLOB_DAT
        words(&mut out, &[addr, ((i as u64 + 1) << 32) | 6, 0]);
    }
    out.resize(got as usize + imports.len() * 8, 0);
    let dynamic = out.len() as u64;
    // NEEDED, HASH, STRTAB, SYMTAB, STRSZ, SYMENT, RELA, RELASZ, RELAENT, FLAGS_1 (PIE).
    words(
        &mut out,
        &[
            1, 1, 4, hash, 5, strings, 6, sym, 10, strsize, 11, 24, 7, rela, 8, relsize, 9, 24,
            0x6ffffffb, 0x08000000, 0, 0,
        ],
    );
    let dynsize = out.len() as u64 - dynamic;
    let data = pad(&mut out, PAGE);
    for d in &module.data {
        addrs.insert(d.name.clone(), pad(&mut out, 8));
        out.extend(d.bytes());
    }
    relocate(&mut out, code, &addrs)?;
    for (at, dest) in [
        (main_fix, *addrs.get(entry).ok_or("missing entry point")?),
        (libc_fix, got),
    ] {
        let delta = i32::try_from(dest as i64 - at as i64 - 4).map_err(|_| "entry out of range")?;
        out[at..at + 4].copy_from_slice(&delta.to_le_bytes());
    }
    let mut header = Vec::from(*b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    words(
        &mut header,
        &[
            0x0000_0001_003e_0003,
            start,
            64,
            0,
            0x0038_0040_0000_0000,
            PHNUM,
        ],
    );
    for (typ, flags, off, size, align) in [
        (6, 4, 64, 56 * PHNUM, 8),
        (3, 4, interp, loader.len() as u64, 1),
        (1, 5, 0, got, PAGE as u64),
        (1, 6, got, out.len() as u64 - got, PAGE as u64),
        (2, 6, dynamic, dynsize, 8),
        (0x6474e552, 4, got, data - got, 1),
        (0x6474e551, 6, 0, 0, 16),
    ] {
        words(
            &mut header,
            &[typ | flags << 32, off, off, off, size, size, align],
        );
    }
    out[..header.len()].copy_from_slice(&header);
    Ok(Image {
        bytes: out,
        func_addrs: addrs,
    })
}
