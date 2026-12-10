//! Printing an object's tables in the format of `readelf -W`, so that dowel's
//! reading of a file can be checked line for line against binutils'.

use crate::elf::*;
use crate::object::{Object, Section, Segment, Symbol};
use crate::x86_64;
use std::fmt::Write;

// @listing section-table
// @unprinted readelf formatting: the reader copies dump.rs (Chapter 1)
/// `readelf`'s name for a section type.
fn section_type(kind: u32) -> String {
    let name = match kind {
        SHT_NULL => "NULL",
        SHT_PROGBITS => "PROGBITS",
        SHT_SYMTAB => "SYMTAB",
        SHT_STRTAB => "STRTAB",
        SHT_RELA => "RELA",
        SHT_HASH => "HASH",
        SHT_DYNAMIC => "DYNAMIC",
        SHT_NOTE => "NOTE",
        SHT_NOBITS => "NOBITS",
        SHT_REL => "REL",
        SHT_DYNSYM => "DYNSYM",
        SHT_INIT_ARRAY => "INIT_ARRAY",
        SHT_FINI_ARRAY => "FINI_ARRAY",
        SHT_PREINIT_ARRAY => "PREINIT_ARRAY",
        SHT_GROUP => "GROUP",
        SHT_SYMTAB_SHNDX => "SYMTAB SECTION INDICES",
        SHT_X86_64_UNWIND => "X86_64_UNWIND",
        0x6fff_fff6 => "GNU_HASH", // SHT_GNU_HASH (Part V)
        0x6000_0000..=0x6fff_ffff => {
            return format!("LOOS+{:#x}", kind - 0x6000_0000);
        }
        0x7000_0000..=0x7fff_ffff => {
            return format!("LOPROC+{:#x}", kind - 0x7000_0000);
        }
        _ => return format!("{kind:08x}: <unknown>"),
    };
    name.to_string()
}

/// `readelf -W`'s letters for section flags, lowest bit first.
fn section_flags(flags: u64) -> String {
    const LETTERS: [(u64, char); 12] = [
        (SHF_WRITE, 'W'),
        (SHF_ALLOC, 'A'),
        (SHF_EXECINSTR, 'X'),
        (SHF_MERGE, 'M'),
        (SHF_STRINGS, 'S'),
        (SHF_INFO_LINK, 'I'),
        (SHF_LINK_ORDER, 'L'),
        (0x100, 'O'), // SHF_OS_NONCONFORMING
        (SHF_GROUP, 'G'),
        (SHF_TLS, 'T'),
        (SHF_GNU_RETAIN, 'R'),
        (SHF_EXCLUDE, 'E'),
    ];
    LETTERS.iter().filter(|(bit, _)| flags & bit != 0).map(|&(_, c)| c).collect()
}

impl Object {
    /// The section header table, as `readelf -S -W` prints it.
    pub fn section_table(&self) -> String {
        let mut out = String::from("Section Headers:\n");
        out += "  [Nr] Name              Type            Address          Off    \
                Size   ES Flg Lk Inf Al\n";
        for (i, s) in self.sections.iter().enumerate() {
            let Section { name, kind, flags, addr, offset, size, .. } = s;
            writeln!(
                out,
                "  [{i:2}] {name:<17} {:<15} {addr:016x} {offset:06x} {size:06x} \
                 {:02x} {:>3} {:2} {:3} {:2}",
                section_type(*kind),
                s.entsize,
                section_flags(*flags),
                s.link,
                s.info,
                s.align
            )
            .unwrap();
        }
        out
    }
}
// @end

// @listing symbol-names
// @unprinted readelf formatting: the reader copies dump.rs (Chapter 1)
fn symbol_type(kind: u8) -> String {
    match kind {
        STT_NOTYPE => "NOTYPE".into(),
        STT_OBJECT => "OBJECT".into(),
        STT_FUNC => "FUNC".into(),
        STT_SECTION => "SECTION".into(),
        STT_FILE => "FILE".into(),
        STT_COMMON => "COMMON".into(),
        STT_TLS => "TLS".into(),
        10 => "IFUNC".into(), // STT_GNU_IFUNC
        _ => format!("<unknown>: {kind}"),
    }
}

fn symbol_bind(bind: u8) -> String {
    match bind {
        STB_LOCAL => "LOCAL".into(),
        STB_GLOBAL => "GLOBAL".into(),
        STB_WEAK => "WEAK".into(),
        10 => "UNIQUE".into(), // STB_GNU_UNIQUE
        _ => format!("<unknown>: {bind}"),
    }
}

fn symbol_visibility(visibility: u8) -> &'static str {
    ["DEFAULT", "INTERNAL", "HIDDEN", "PROTECTED"][visibility as usize & 3]
}

fn symbol_section(symbol: &Symbol) -> String {
    match symbol.shndx {
        SHN_UNDEF => "UND".into(),
        SHN_ABS => "ABS".into(),
        SHN_COMMON => "COM".into(),
        SHN_XINDEX => symbol.extended.to_string(),
        shndx => shndx.to_string(),
    }
}
// @end

// @listing symbol-table
// @unprinted readelf formatting: the reader copies dump.rs (Chapter 1)
impl Object {
    /// The name `readelf` shows for symbol `s`: a section symbol has none of
    /// its own, and is shown by the name of its section.
    pub fn display_name(&self, s: &Symbol) -> String {
        match (s.kind, s.section()) {
            (STT_SECTION, Some(i)) => self.sections[i].name.clone(),
            _ => s.name.clone(),
        }
    }

    /// The symbol table, as `readelf -s -W` prints it.
    pub fn symbol_table(&self) -> String {
        // @hide
        if self.symbols.is_empty() {
            return String::new(); // no .symtab (crtn.o): readelf prints nothing
        }
        // @show
        let n = self.symbols.len();
        let mut out = format!("Symbol table '.symtab' contains {n} entries:\n");
        out += "   Num:    Value          Size Type    Bind   Vis      Ndx Name\n";
        for (i, s) in self.symbols.iter().enumerate() {
            // readelf prints sizes above 99999 in hex.
            let size = match s.size {
                0..=99999 => format!("{:5}", s.size),
                _ => format!("{:#x}", s.size),
            };
            writeln!(
                out,
                "{i:6}: {:016x} {size} {:<7} {:<6} {:<7} {:>4} {}",
                s.value,
                symbol_type(s.kind),
                symbol_bind(s.bind),
                symbol_visibility(s.visibility),
                symbol_section(s),
                self.display_name(s)
            )
            .unwrap();
        }
        out
    }
}
// @end

// @listing relocation-tables
// @unprinted readelf formatting: the reader copies dump.rs (Chapter 1)
impl Object {
    /// Every relocation section, as `readelf -r -W` prints them.
    pub fn relocation_tables(&self) -> String {
        let mut out = String::new();
        for rela in self.sections.iter().filter(|s| s.kind == SHT_RELA) {
            let target = &self.sections[rela.info as usize];
            let n = target.relocs.len();
            let entries =
                if n == 1 { "1 entry".into() } else { format!("{n} entries") };
            writeln!(
                out,
                "\nRelocation section '{}' at offset {:#x} contains {entries}:",
                rela.name, rela.offset
            )
            .unwrap();
            out += "    Offset             Info             Type               \
                    Symbol's Value  Symbol's Name + Addend\n";
            for r in &target.relocs {
                let s = &self.symbols[r.symbol as usize];
                let info = u64::from(r.symbol) << 32 | u64::from(r.kind);
                let kind =
                    x86_64::name(r.kind).map_or(r.kind.to_string(), String::from);
                let sign = if r.addend < 0 { '-' } else { '+' };
                writeln!(
                    out,
                    "{:016x}  {info:016x} {kind:<22} {:016x} {} {sign} {:x}",
                    r.offset,
                    s.value,
                    self.display_name(s),
                    r.addend.unsigned_abs()
                )
                .unwrap();
            }
        }
        out
    }
}
// @end

// @listing segment-type
// @unprinted readelf formatting: the reader copies dump.rs (Chapter 1)
/// `readelf`'s name for a segment type.
fn segment_type(kind: u32) -> String {
    let name = match kind {
        PT_NULL => "NULL",
        PT_LOAD => "LOAD",
        PT_DYNAMIC => "DYNAMIC",
        PT_INTERP => "INTERP",
        PT_NOTE => "NOTE",
        PT_PHDR => "PHDR",
        PT_TLS => "TLS",
        PT_GNU_EH_FRAME => "GNU_EH_FRAME",
        PT_GNU_STACK => "GNU_STACK",
        PT_GNU_RELRO => "GNU_RELRO",
        PT_GNU_PROPERTY => "GNU_PROPERTY",
        _ => return format!("{kind:#x}"),
    };
    name.to_string()
}
// @end

// @listing program-headers
// @unprinted readelf formatting: the reader copies dump.rs (Chapter 1)
/// Program headers, as `readelf -l -W` prints them.
pub fn program_headers(segments: &[Segment]) -> String {
    let mut out = String::from("Program Headers:\n");
    out += "  Type           Offset   VirtAddr           PhysAddr           \
            FileSiz  MemSiz   Flg Align\n";
    for s in segments {
        let flag = |bit, c| if s.flags & bit != 0 { c } else { ' ' };
        let flags: String =
            [flag(PF_R, 'R'), flag(PF_W, 'W'), flag(PF_X, 'E')].iter().collect();
        writeln!(
            out,
            "  {:<14} {:#08x} {:#018x} {:#018x} {:#08x} {:#08x} {flags} {:#x}",
            segment_type(s.kind),
            s.offset,
            s.vaddr,
            s.vaddr,
            s.filesz,
            s.memsz,
            s.align
        )
        .unwrap();
    }
    out
}
// @end
