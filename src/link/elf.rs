//! Freestanding ELF64 shared objects for x86-64 Linux. All local references
//! are relative. No dynamic relocations, startup objects, libc or linker.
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
    for f in code {
        for r in &f.relocs {
            if r.kind != RelocKind::Rel32 {
                return Err("expected x64 relative code".into());
            }
            let at = addrs[&f.name] as usize + r.offset;
            let target = addrs
                .get(&r.symbol)
                .ok_or_else(|| format!("unsupported shared object reference {}", r.symbol))?;
            let delta = i32::try_from(*target as i64 - at as i64 - 4)
                .map_err(|_| "relative call is out of range")?;
            out[at..at + 4].copy_from_slice(&delta.to_le_bytes());
        }
    }
    let text_size = out.len() as u64 - text;
    let strings = out.len() as u64;
    out.push(0);
    let mut symbols = vec![0; 24]; // STN_UNDEF
    for name in exports {
        let offset = out.len() as u64 - strings;
        out.extend(name.bytes());
        out.push(0);
        let wrapper = format!("abi.{name}");
        let size = code
            .iter()
            .find(|f| f.name == wrapper)
            .ok_or("missing ABI wrapper")?
            .code
            .len();
        // st_name, STB_GLOBAL | STT_FUNC, STV_DEFAULT, section #1
        words(
            &mut symbols,
            &[offset | 0x0001_0012_0000_0000, addrs[&wrapper], size as u64],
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
