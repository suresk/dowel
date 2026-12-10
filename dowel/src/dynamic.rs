//! Part V: what a position-independent executable needs to be loaded at any
//! address. Its own startup code (musl's `rcrt1.o`) or a dynamic linker
//! reads `.dynamic` to find `.rela.dyn`, and adds the load address to each
//! word that holds an address (`R_X86_64_RELATIVE`).

use crate::elf::*;
use crate::got::{Got, Target, has_address};
use crate::layout::{Layout, OutputSection, is_kept};
use crate::link::Link;
use crate::object::{Object, Rela, Segment};
use crate::resolve::{Definition, Symbols};
use crate::x86_64::*;

// @listing dynamic-constants
// @unprinted <elf.h> constants, as in elf.rs
pub const SHT_GNU_HASH: u32 = 0x6fff_fff6;
pub const DT_NULL: u64 = 0;
pub const DT_NEEDED: u64 = 1;
pub const DT_PLTRELSZ: u64 = 2;
pub const DT_PLTGOT: u64 = 3;
pub const DT_HASH: u64 = 4;
pub const DT_STRTAB: u64 = 5;
pub const DT_SYMTAB: u64 = 6;
pub const DT_RELA: u64 = 7;
pub const DT_RELASZ: u64 = 8;
pub const DT_RELAENT: u64 = 9;
pub const DT_STRSZ: u64 = 10;
pub const DT_SYMENT: u64 = 11;
pub const DT_INIT: u64 = 12;
pub const DT_FINI: u64 = 13;
pub const DT_DEBUG: u64 = 21;
pub const DT_JMPREL: u64 = 23;
pub const DT_PLTREL: u64 = 20;
pub const DT_INIT_ARRAY: u64 = 25;
pub const DT_FINI_ARRAY: u64 = 26;
pub const DT_INIT_ARRAYSZ: u64 = 27;
pub const DT_FINI_ARRAYSZ: u64 = 28;
pub const DT_PREINIT_ARRAY: u64 = 32;
pub const DT_PREINIT_ARRAYSZ: u64 = 33;
pub const DT_GNU_HASH: u64 = 0x6fff_fef5;
pub const DT_RELACOUNT: u64 = 0x6fff_fff9;
pub const DT_FLAGS_1: u64 = 0x6fff_fffb;
pub const DT_VERSYM: u64 = 0x6fff_fff0;
pub const DT_VERNEED: u64 = 0x6fff_fffe;
pub const DT_VERNEEDNUM: u64 = 0x6fff_ffff;
pub const SHT_GNU_VERSYM: u32 = 0x6fff_ffff;
pub const SHT_GNU_VERNEED: u32 = 0x6fff_fffe;
pub const DF_1_PIE: u64 = 0x0800_0000;
// @end

// @listing dynamic-headers
/// The sections a dynamic linker reads, in the order GNU ld's script puts
/// them, after the notes in the first, read-only, segment.
pub const DYNAMIC_HEADERS: [&str; 9] = [
    ".hash",
    ".gnu.hash",
    ".dynsym",
    ".dynstr",
    ".gnu.version",
    ".gnu.version_d",
    ".gnu.version_r",
    ".rela.dyn",
    ".rela.plt",
];
// @end

// @listing needs-relative
/// Whether relocation `r` of input `file` writes an address that moves
/// with the executable, so that the loader must add the load address to it
/// (`R_X86_64_RELATIVE`): a 64-bit absolute address of anything defined in
/// a section. An absolute symbol's value doesn't move, and an undefined
/// weak symbol stays 0.
pub fn needs_relative(
    objects: &[Object],
    symbols: &Symbols,
    file: usize,
    r: &Rela,
) -> bool {
    r.kind == R_X86_64_64
        && has_address(objects, symbols, Target::of(symbols, file, r.symbol as usize))
}

/// How many `R_X86_64_RELATIVE` relocations the executable needs: one per
/// moving 64-bit address in a kept section, and one per GOT entry of
/// something with an address.
pub fn count_relatives(objects: &[Object], symbols: &Symbols, got: &Got) -> usize {
    let mut count = 0;
    for (file, object) in objects.iter().enumerate() {
        for (index, s) in object.sections.iter().enumerate() {
            if !is_kept(s) || symbols.is_discarded(file, index) {
                continue;
            }
            let moving =
                s.relocs.iter().filter(|r| needs_relative(objects, symbols, file, r));
            count += moving.count();
        }
    }
    count + got.entries.iter().filter(|&&t| has_address(objects, symbols, t)).count()
}

/// How many empty (`R_X86_64_NONE`) relocations GNU ld leaves in
/// `.rela.dyn`: one per GOT entry of a name nothing defines but something
/// refers to strongly, which can only be `__tls_get_addr` after a TLS
/// relaxation. ld reserves a relocation for each such entry before it
/// relaxes the code that used it, and never takes it back.
pub fn count_nones(symbols: &Symbols, got: &Got) -> usize {
    let unused = |t: &&Target| match **t {
        Target::Global(g) => {
            let global = &symbols.globals[g];
            global.definition == Definition::Undefined && global.strong_reference
        }
        Target::Local(_) => false,
    };
    got.entries.iter().filter(unused).count()
}
// @end

// @listing dynamic-sections
/// The entries of `.dynamic`, by tag, that GNU ld writes for a static PIE
/// with `relatives` relocations and the sections and symbols of `layout`
/// and `symbols`.
pub fn dynamic_tags(
    layout: &Layout,
    symbols: &Symbols,
    relatives: usize,
    nones: usize,
) -> Vec<u64> {
    let defined = |name: &str| {
        symbols.get(name).is_some_and(|g| {
            matches!(g.definition, Definition::Strong(_) | Definition::Weak(_))
        })
    };
    let has = |name: &str| layout.output_section(name).is_some_and(|s| s.size > 0);
    let mut tags = Vec::new();
    for (name, tag) in [("_init", DT_INIT), ("_fini", DT_FINI)] {
        if defined(name) {
            tags.push(tag);
        }
    }
    for (name, tag, size) in [
        (".preinit_array", DT_PREINIT_ARRAY, DT_PREINIT_ARRAYSZ),
        (".init_array", DT_INIT_ARRAY, DT_INIT_ARRAYSZ),
        (".fini_array", DT_FINI_ARRAY, DT_FINI_ARRAYSZ),
    ] {
        if has(name) {
            tags.extend([tag, size]);
        }
    }
    tags.extend([DT_HASH, DT_GNU_HASH, DT_STRTAB, DT_SYMTAB, DT_STRSZ, DT_SYMENT]);
    tags.push(DT_DEBUG);
    // @hide
    if has(".plt") {
        tags.push(DT_PLTGOT); // Chapter 24
    }
    if has(".rela.plt") {
        tags.extend([DT_PLTRELSZ, DT_PLTREL, DT_JMPREL]);
    }
    // @show
    if relatives + nones > 0 {
        tags.extend([DT_RELA, DT_RELASZ, DT_RELAENT]);
    }
    tags.push(DT_FLAGS_1);
    if relatives > 0 {
        tags.push(DT_RELACOUNT);
    }
    tags.push(DT_NULL);
    tags
}

/// Adds the sections of a static PIE's dynamic linking information:
/// `.hash` and `.gnu.hash`, which look names up in `.dynsym`, which has
/// only the null symbol, `.dynstr`, `.rela.dyn` and `.dynamic`.
pub fn add_dynamic_sections(
    layout: &mut Layout,
    symbols: &Symbols,
    relatives: usize,
    nones: usize,
) {
    let tags = dynamic_tags(layout, symbols, relatives, nones);
    let section = |name: &str, kind, size, align, entsize, link| {
        let mut s = OutputSection::new(name, kind, SHF_ALLOC);
        (s.size, s.align, s.entsize, s.link) = (size, align, entsize, link);
        s
    };
    let mut sections = vec![
        section(".hash", SHT_HASH, 16, 8, 4, Some(".dynsym")),
        section(".gnu.hash", SHT_GNU_HASH, 28, 8, 0, Some(".dynsym")),
        section(".dynsym", SHT_DYNSYM, SYM_SIZE, 8, SYM_SIZE, Some(".dynstr")),
        section(".dynstr", SHT_STRTAB, 1, 1, 0, None),
    ];
    sections[2].info = 1; // one local symbol: the null symbol
    if relatives + nones > 0 {
        let size = RELA_SIZE * (relatives + nones) as u64;
        sections.push(section(
            ".rela.dyn",
            SHT_RELA,
            size,
            8,
            RELA_SIZE,
            Some(".dynsym"),
        ));
    }
    // ld leaves room for five more entries, less one if it added
    // DT_RELACOUNT, which it does after sizing the section.
    let spare = if relatives > 0 { 4 } else { 5 };
    let size = 16 * (tags.len() + spare) as u64;
    let mut dynamic = section(".dynamic", SHT_DYNAMIC, size, 8, 16, Some(".dynstr"));
    dynamic.flags |= SHF_WRITE;
    sections.push(dynamic);
    for s in sections {
        layout.add_section(s);
    }
}
// @end

// @listing dynamic-segment
impl Layout {
    /// Adds `PT_DYNAMIC`, which maps `.dynamic`, if there is one.
    pub(crate) fn add_dynamic_segment(&mut self) {
        let Some(s) = self.output_section(".dynamic") else { return };
        let segment = Segment {
            kind: PT_DYNAMIC,
            flags: PF_R | PF_W,
            offset: s.offset,
            vaddr: s.addr,
            filesz: s.size,
            memsz: s.size,
            align: 8,
        };
        self.segments.push(segment);
    }
    // @hide

    /// Puts `PT_PHDR`, which maps the program headers, and `PT_INTERP`,
    /// which maps `.interp`, first, if there is an `.interp` (Chapter 23).
    pub(crate) fn add_interp_segments(&mut self) {
        let Some(s) = self.output_section(".interp") else { return };
        let interp = Segment {
            kind: PT_INTERP,
            flags: PF_R,
            offset: s.offset,
            vaddr: s.addr,
            filesz: s.size,
            memsz: s.size,
            align: 1,
        };
        let size = PHDR_SIZE * (self.segments.len() as u64 + 2);
        let phdr = Segment {
            kind: PT_PHDR,
            flags: PF_R,
            offset: EHDR_SIZE,
            vaddr: self.base + EHDR_SIZE,
            filesz: size,
            memsz: size,
            align: 8,
        };
        self.segments.splice(0..0, [phdr, interp]);
    }
    // @show
}
// @end

impl Link<'_> {
    // @listing relatives
    /// Each `R_X86_64_RELATIVE` relocation, as (address, value), in address
    /// order, as GNU ld sorts them.
    pub fn relatives(&self) -> Vec<(u64, u64)> {
        let mut relatives = Vec::new();
        for (file, object) in self.objects.iter().enumerate() {
            for (index, s) in object.sections.iter().enumerate() {
                let Some(addr) = self.layout.input_address(file, index) else {
                    continue;
                };
                for r in &s.relocs {
                    if !needs_relative(self.objects, &self.symbols, file, r) {
                        continue;
                    }
                    let symbol = self.symbol_address(file, r.symbol as usize);
                    let value = symbol.unwrap_or(0).wrapping_add_signed(r.addend);
                    let merged = self.merged_addend(file, r).map(|v| v as u64);
                    let value = merged.unwrap_or(value);
                    relatives.push((addr + r.offset, value));
                }
            }
        }
        if let Some(got) = self.layout.output_section(".got") {
            for (i, &target) in self.got.entries.iter().enumerate() {
                if has_address(self.objects, &self.symbols, target) {
                    let value = match target {
                        Target::Global(g) => self.global_address(g),
                        Target::Local(s) => self.defined_address(s),
                    };
                    relatives.push((got.addr + 8 * i as u64, value.unwrap_or(0)));
                }
            }
        }
        relatives.sort();
        relatives
    }
    // @end

    // @listing write-dynamic
    /// Writes the dynamic linking information of a static PIE into `image`:
    /// the hash tables for its empty `.dynsym`, `.rela.dyn`, `.dynamic`,
    /// and the address of `.dynamic` in the GOT's first reserved entry.
    pub(crate) fn write_dynamic(&self, image: &mut [u8]) {
        let Some(dynamic) = self.layout.output_section(".dynamic") else { return };
        let at = |name: &str| self.layout.output_section(name);
        let mut put = |name: &str, bytes: &[u8]| {
            if let Some(s) = at(name) {
                let start = s.offset as usize;
                image[start..start + bytes.len()].copy_from_slice(bytes);
            }
        };
        // .hash: one bucket and one chain, both empty. .gnu.hash: one
        // bucket, symbols from 1, a one-word Bloom filter, shift 0.
        put(".hash", &words32(&[1, 1, 0, 0]));
        put(".gnu.hash", &words32(&[1, 1, 1, 0, 0, 0, 0]));
        let relatives = self.relatives();
        let mut rela = Vec::new();
        for &(offset, value) in &relatives {
            rela.extend(offset.to_le_bytes());
            rela.extend((R_X86_64_RELATIVE as u64).to_le_bytes());
            rela.extend(value.to_le_bytes());
        }
        let nones = count_nones(&self.symbols, &self.got);
        rela.resize(rela.len() + RELA_SIZE as usize * nones, 0); // after, as ld sorts
        put(".rela.dyn", &rela);
        let mut entries = Vec::new();
        for tag in dynamic_tags(&self.layout, &self.symbols, relatives.len(), nones) {
            entries.extend(tag.to_le_bytes());
            entries.extend(self.dynamic_value(tag, relatives.len()).to_le_bytes());
        }
        put(".dynamic", &entries);
        put(".got.plt", &dynamic.addr.to_le_bytes());
        // @hide
        self.write_plt(image, dynamic.addr); // Chapter 24
        // @show
    }

    /// The value of the `.dynamic` entry with `tag`.
    fn dynamic_value(&self, tag: u64, relatives: usize) -> u64 {
        let addr =
            |name: &str| self.layout.output_section(name).map_or(0, |s| s.addr);
        let size =
            |name: &str| self.layout.output_section(name).map_or(0, |s| s.size);
        match tag {
            DT_INIT => self.address("_init").unwrap_or(0),
            DT_FINI => self.address("_fini").unwrap_or(0),
            DT_PREINIT_ARRAY => addr(".preinit_array"),
            DT_PREINIT_ARRAYSZ => size(".preinit_array"),
            DT_INIT_ARRAY => addr(".init_array"),
            DT_INIT_ARRAYSZ => size(".init_array"),
            DT_FINI_ARRAY => addr(".fini_array"),
            DT_FINI_ARRAYSZ => size(".fini_array"),
            DT_HASH => addr(".hash"),
            DT_GNU_HASH => addr(".gnu.hash"),
            DT_STRTAB => addr(".dynstr"),
            DT_SYMTAB => addr(".dynsym"),
            DT_STRSZ => size(".dynstr"),
            DT_SYMENT => SYM_SIZE,
            DT_RELA => addr(".rela.dyn"),
            DT_RELASZ => size(".rela.dyn"),
            DT_RELAENT => RELA_SIZE,
            DT_FLAGS_1 => DF_1_PIE,
            DT_RELACOUNT => relatives as u64,
            // @hide
            DT_PLTGOT => addr(".got.plt"), // Chapter 24
            DT_PLTRELSZ => size(".rela.plt"),
            DT_PLTREL => DT_RELA,
            DT_JMPREL => addr(".rela.plt"),
            DT_NEEDED => 0, // written by `write_imports` (Chapter 23)
            DT_VERSYM => addr(".gnu.version"), // Chapter 25
            DT_VERNEED => addr(".gnu.version_r"),
            DT_VERNEEDNUM => self.imports.verneed.len() as u64,
            // @show
            _ => 0, // DT_DEBUG, which a debugger's dynamic linker fills in
        }
    }
    // @end
}

impl Link<'_> {
    /// `dynamic_value`, for a dynamically linked executable (Chapter 23).
    pub(crate) fn dynamic_entry(&self, tag: u64, relatives: usize) -> u64 {
        self.dynamic_value(tag, relatives)
    }
}

// @listing words32
/// `values` as 32-bit little-endian words.
fn words32(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
// @end
