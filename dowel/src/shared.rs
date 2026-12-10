//! Chapter 22: reading a shared library. A link against `libc.so` doesn't
//! copy anything out of it; it needs only what the library offers, its
//! dynamic symbol table (`.dynsym`, names in `.dynstr`), and what it calls
//! itself, `DT_SONAME`, the name an executable records in `DT_NEEDED`.

use crate::elf::*;
use crate::error::{Error, Result};
use crate::object::{Object, Symbol, string_at};
use crate::reader::Reader;

// @listing shared-library
/// What a link needs from a shared library.
#[derive(Clone, Debug)]
pub struct SharedLibrary {
    /// The name the link line gave it, such as `libc.so`.
    pub name: String,
    /// `DT_SONAME`: the name it asks to be loaded by, if it has one.
    pub soname: Option<String>,
    /// Its dynamic symbols. Those from `first_global` on are global.
    pub symbols: Vec<Symbol>,
    pub first_global: usize,
    /// The alignment of each of its sections, which a copy of one of its
    /// variables keeps (`R_X86_64_COPY`).
    pub section_align: Vec<u64>,
    /// How many objects were loaded before it on the link line.
    pub position: usize,
    /// Whether each section is in the library's `PT_GNU_RELRO`.
    pub section_relro: Vec<bool>,
    // @hide
    /// Each dynamic symbol's version, such as `GLIBC_2.2.5`, if it has
    /// one, and whether it is hidden: an old version, which only a
    /// reference to that version binds to (Chapter 25).
    pub versions: Vec<Option<(String, bool)>>,
    /// `--as-needed`, or `AS_NEEDED` in a script: the library is needed
    /// only if it defines a name nothing before it did (Chapter 25).
    pub as_needed: bool,
    // @show
}

/// `DT_SONAME`, the dynamic entry that names a library's own name.
pub const DT_SONAME: u64 = 14;

impl SharedLibrary {
    /// Parses the shared library `bytes`, called `name`.
    pub fn parse(name: &str, bytes: Vec<u8>) -> Result<SharedLibrary> {
        let file = Object::parse(name, bytes)?;
        if file.header.kind != ET_DYN {
            return Err(Error::Malformed(format!("{name}: not a shared library")));
        }
        let Some(dynsym) = file.sections.iter().position(|s| s.kind == SHT_DYNSYM)
        else {
            return Err(Error::Malformed(format!("{name}: no .dynsym")));
        };
        let names = file.data(file.sections[dynsym].link as usize);
        let mut symbols = Vec::new();
        for entry in file.data(dynsym).as_chunks::<{ SYM_SIZE as usize }>().0 {
            let mut r = Reader::new(entry);
            let name = r.u32()?;
            let (info, other, shndx) = (r.u8()?, r.u8()?, u32::from(r.u16()?));
            symbols.push(Symbol {
                name: string_at(names, name)?,
                bind: info >> 4,
                kind: info & 0xf,
                visibility: other & 3,
                shndx,
                value: r.u64()?,
                size: r.u64()?,
                extended: 0,
            });
        }
        let first_global = (file.sections[dynsym].info as usize).min(symbols.len());
        // @hide
        let versions = versions(&file, symbols.len())?; // Chapter 25
        // @show
        Ok(SharedLibrary {
            name: name.to_string(),
            soname: soname(&file)?,
            symbols,
            first_global,
            section_align: file.sections.iter().map(|s| s.align).collect(),
            position: 0,
            section_relro: file
                .sections
                .iter()
                .map(|s| {
                    file.segments.iter().any(|p| {
                        p.kind == PT_GNU_RELRO
                            && p.vaddr <= s.addr
                            && s.addr < p.vaddr + p.memsz
                    })
                })
                .collect(),
            // @hide
            versions,
            as_needed: false,
            // @show
        })
    }

    /// The global symbols the library defines: what it offers a link.
    pub fn definitions(&self) -> impl Iterator<Item = &Symbol> {
        let symbols = self.symbols[self.first_global..].iter().enumerate();
        // @hide
        // Not a hidden version: a name means its default one (Chapter 25).
        let hidden = |i: usize| {
            matches!(self.versions.get(self.first_global + i), Some(Some((_, true))))
        };
        let symbols = symbols.filter(move |&(i, _)| !hidden(i));
        // @show
        symbols.map(|(_, s)| s).filter(|s| !s.is_undefined())
    }

    // @hide
    /// Whether dynamic symbol `index` is a hidden, old, version.
    pub fn is_hidden(&self, index: usize) -> bool {
        matches!(self.versions.get(index), Some(Some((_, true))))
    }

    /// The version of dynamic symbol `index`, if it has one.
    pub fn version(&self, index: usize) -> Option<&str> {
        self.versions.get(index)?.as_ref().map(|(v, _)| v.as_str())
    }

    /// The name GNU ld's hash table knows dynamic symbol `index` by: with
    /// its version, `puts@@GLIBC_2.2.5` for the default one and
    /// `name@VERSION` for a hidden one (Chapter 25).
    pub fn table_name(&self, index: usize) -> String {
        let s = &self.symbols[index];
        // Except a version's own symbol, such as `GLIBC_2.2.5`: absolute.
        if s.shndx == SHN_ABS && s.kind != STT_FUNC && !self.is_hidden(index) {
            return s.name.clone();
        }
        match self.versions.get(index) {
            Some(Some((v, true))) => format!("{}@{v}", s.name),
            Some(Some((v, false))) if !s.is_undefined() => format!("{}@@{v}", s.name),
            Some(Some((v, false))) => format!("{}@{v}", s.name),
            _ => s.name.clone(),
        }
    }
    // @show

    /// The name an executable that uses the library records in
    /// `DT_NEEDED`: its `DT_SONAME`, or else the name it was given, which
    /// GNU ld records as given, path and all.
    pub fn needed_name(&self) -> &str {
        self.soname.as_deref().unwrap_or(&self.name)
    }
}

/// The `DT_SONAME` entry of `file`'s `.dynamic`, if it has one.
fn soname(file: &Object) -> Result<Option<String>> {
    let Some(dynamic) = file.sections.iter().position(|s| s.kind == SHT_DYNAMIC)
    else {
        return Ok(None);
    };
    let strings = file.data(file.sections[dynamic].link as usize);
    for entry in file.data(dynamic).as_chunks::<16>().0 {
        let mut r = Reader::new(entry);
        let (tag, value) = (r.u64()?, r.u64()?);
        if tag == DT_SONAME {
            let offset = u32::try_from(value)
                .map_err(|_| Error::Malformed("DT_SONAME out of range".into()))?;
            return Ok(Some(string_at(strings, offset)?));
        }
    }
    Ok(None)
}
// @end

// @listing versions
/// `.gnu.version`, which gives each dynamic symbol a version index, and
/// `.gnu.version_d`, which names the versions a library defines.
const SHT_GNU_VERSYM: u32 = 0x6fff_ffff;
const SHT_GNU_VERDEF: u32 = 0x6fff_fffd;
const SHT_GNU_VERNEED: u32 = 0x6fff_fffe;

/// The version of each of `file`'s `count` dynamic symbols: the name its
/// index in `.gnu.version` has in `.gnu.version_d`, and whether bit 15,
/// hidden, is set. Index 0 is local and 1 the library itself: no version.
fn versions(file: &Object, count: usize) -> Result<Vec<Option<(String, bool)>>> {
    let (Some(versym), Some(verdef)) = (
        file.sections.iter().position(|s| s.kind == SHT_GNU_VERSYM),
        file.sections.iter().position(|s| s.kind == SHT_GNU_VERDEF),
    ) else {
        return Ok(vec![None; count]);
    };
    let strings = file.data(file.sections[verdef].link as usize);
    let data = file.data(verdef);
    let mut names = std::collections::HashMap::new();
    let mut at = 0usize;
    for _ in 0..file.sections[verdef].info {
        let mut r = Reader::new(data.get(at..).unwrap_or_default());
        let (_version, _flags, index, _count) =
            (r.u16()?, r.u16()?, r.u16()?, r.u16()?);
        let (_hash, aux, next) = (r.u32()?, r.u32()?, r.u32()?);
        let mut a = Reader::new(data.get(at + aux as usize..).unwrap_or_default());
        names.insert(index, string_at(strings, a.u32()?)?);
        if next == 0 {
            break;
        }
        at += next as usize;
    }
    // The versions it needs of other libraries, for its undefined symbols.
    if let Some(verneed) =
        file.sections.iter().position(|s| s.kind == SHT_GNU_VERNEED)
    {
        let strings = file.data(file.sections[verneed].link as usize);
        let data = file.data(verneed);
        let mut at = 0usize;
        for _ in 0..file.sections[verneed].info {
            let mut r = Reader::new(data.get(at..).unwrap_or_default());
            let (_version, count) = (r.u16()?, r.u16()?);
            let (_file, aux, next) = (r.u32()?, r.u32()?, r.u32()?);
            let mut a_at = at + aux as usize;
            for _ in 0..count {
                let mut a = Reader::new(data.get(a_at..).unwrap_or_default());
                let (_hash, _flags, index) = (a.u32()?, a.u16()?, a.u16()?);
                let (name, a_next) = (a.u32()?, a.u32()?);
                names.insert(index, string_at(strings, name)?);
                a_at += a_next as usize;
            }
            if next == 0 {
                break;
            }
            at += next as usize;
        }
    }
    let mut versions = Vec::with_capacity(count);
    for entry in file.data(versym).as_chunks::<2>().0.iter().take(count) {
        let v = u16::from_le_bytes(*entry);
        let index = v & 0x7fff;
        let name = names.get(&index).filter(|_| index > 1);
        versions.push(name.map(|n| (n.clone(), v & 0x8000 != 0)));
    }
    versions.resize(count, None);
    Ok(versions)
}
// @end
