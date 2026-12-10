//! The symbols a linker defines for a program's startup code: the bounds of
//! the constructor and destructor arrays, the ends of the text, data and
//! bss, the ELF header's address, and `__start_` and `__stop_` for sections
//! named like C identifiers. GNU ld's default script and bfd define them;
//! dowel gives each the address and section ld would.

use crate::elf::*;
use crate::layout::{BASE, Class, Layout, OutputSection, PAGE, Piece};
use crate::object::Object;
use crate::resolve::{LinkerSymbol, Symbols};
use crate::write::align_up;

// @listing script-symbol
/// A symbol from GNU ld's default script, or one bfd defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptSymbol {
    /// `__ehdr_start`: the ELF header, mapped at the start of the first
    /// segment.
    EhdrStart,
    /// `__executable_start`: the lowest address of the program.
    ExecutableStart,
    /// `etext`, `_etext` and `__etext`: the end of the code.
    Etext,
    /// `_edata` and `edata`: the end of the data that is in the file.
    Edata,
    /// `__bss_start`: where `.bss` starts.
    BssStart,
    /// `_end` and `end`: the end of everything, `.bss` included.
    End,
    /// `__preinit_array_start`, `__init_array_end` and the like: the bounds
    /// of an output section the startup code walks.
    ArrayStart(&'static str),
    ArrayEnd(&'static str),
    /// `__start_items` and `__stop_items`, for output section `items`.
    SectionStart,
    SectionStop,
}

/// When the script defines a symbol: always (`_end = .`), only if an input
/// refers to it (`PROVIDE (end = .)`), or then, hidden, so that it is
/// local to the executable (`PROVIDE_HIDDEN`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provide {
    Always,
    IfReferenced,
    Hidden,
}

/// The symbols, by name, in the order GNU ld creates them.
pub const SCRIPT_SYMBOLS: [(&str, ScriptSymbol, Provide); 18] = {
    use Provide::*;
    use ScriptSymbol::*;
    [
        ("__ehdr_start", EhdrStart, Hidden),
        ("__executable_start", ExecutableStart, IfReferenced),
        ("__etext", Etext, IfReferenced),
        ("_etext", Etext, IfReferenced),
        ("etext", Etext, IfReferenced),
        ("__preinit_array_start", ArrayStart(".preinit_array"), Hidden),
        ("__preinit_array_end", ArrayEnd(".preinit_array"), Hidden),
        ("__init_array_start", ArrayStart(".init_array"), Hidden),
        ("__init_array_end", ArrayEnd(".init_array"), Hidden),
        ("__fini_array_start", ArrayStart(".fini_array"), Hidden),
        ("__fini_array_end", ArrayEnd(".fini_array"), Hidden),
        ("_edata", Edata, Always),
        ("edata", Edata, IfReferenced),
        ("__bss_start", BssStart, Always),
        ("_end", End, Always),
        ("end", End, IfReferenced),
        ("__rela_iplt_start", ArrayStart(".rela.iplt"), Hidden),
        ("__rela_iplt_end", ArrayEnd(".rela.iplt"), Hidden),
    ]
};
// @end

// @listing define-script-symbols
/// Defines the script's symbols that the link needs, and `__start_SEC` and
/// `__stop_SEC` for each kept section SEC whose name is a C identifier, if
/// an input refers to them. A definition in an input wins over the
/// script's.
pub fn define_script_symbols(symbols: &mut Symbols, objects: &[Object]) {
    for (name, symbol, provide) in SCRIPT_SYMBOLS {
        let symbol = LinkerSymbol::Script(symbol);
        match provide {
            Provide::Always => symbols.define_always(name, symbol),
            _ => symbols.define(name, symbol),
        }
    }
    for object in objects {
        for s in object.sections.iter().filter(|s| s.flags & SHF_ALLOC != 0) {
            if is_c_identifier(&s.name) {
                let start = LinkerSymbol::Script(ScriptSymbol::SectionStart);
                symbols.define(&format!("__start_{}", s.name), start);
                let stop = LinkerSymbol::Script(ScriptSymbol::SectionStop);
                symbols.define(&format!("__stop_{}", s.name), stop);
            }
        }
    }
}

/// Whether `name` could be a C identifier, so that C code can name the
/// `__start_` and `__stop_` symbols of a section called that.
pub fn is_c_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// How a script symbol is written in `.symtab`: hidden ones are local, and
/// `__start_` and `__stop_` symbols are protected.
pub fn script_visibility(symbol: ScriptSymbol) -> u8 {
    match symbol {
        ScriptSymbol::SectionStart | ScriptSymbol::SectionStop => STV_PROTECTED,
        _ if is_hidden(symbol) => STV_HIDDEN,
        _ => STV_DEFAULT,
    }
}

fn is_hidden(symbol: ScriptSymbol) -> bool {
    let hidden = SCRIPT_SYMBOLS.iter().filter(|(_, _, p)| *p == Provide::Hidden);
    hidden.map(|&(_, s, _)| s).any(|s| s == symbol)
}
// @end

impl Layout {
    // @listing script-address
    /// The address of script symbol `symbol`, called `name`, and the output
    /// section ld counts it in. ld's rule (`section_for_dot`): an assignment
    /// outside any output section belongs to the section before it in the
    /// script, but after an assignment to `.`, to the one after it. Only
    /// sections ld has made by then count: not `.bss` if it holds nothing
    /// but COMMON symbols, which ld allocates later.
    pub fn script_symbol(
        &self,
        symbol: ScriptSymbol,
        name: &str,
    ) -> (u64, Option<usize>) {
        let counted = |s: &&OutputSection| {
            let commons =
                s.pieces.iter().all(|(p, _)| matches!(p, Piece::Common { .. }));
            s.size > 0
                && s.flags & SHF_ALLOC != 0
                && !(commons && !s.pieces.is_empty())
        };
        let of =
            |class: Class| move |s: &&OutputSection| counted(s) && s.class() == class;
        let index = |s: &OutputSection| self.index_of(&s.name);
        let last_counted = self.sections.iter().rfind(counted).and_then(index);
        let bss = |s: &&OutputSection| {
            of(Class::Writable)(s) && s.kind == SHT_NOBITS && s.flags & SHF_TLS == 0
        };
        let first_bss = self.sections.iter().find(bss).and_then(index);
        let writable =
            |s: &&OutputSection| s.size > 0 && s.class() == Class::Writable;
        let in_file = |s: &&OutputSection| writable(s) && s.kind != SHT_NOBITS;
        // @hide
        // `.` after .tbss is where .tbss starts (Chapter 16).
        let in_file = |s: &&OutputSection| in_file(s) || writable(s) && is_tls_bss(s);
        // @show
        let edata = self.sections.iter().rfind(in_file);
        let edata_value = edata.map_or(self.data_base, |s| s.addr + memory_size(s));
        let base = BASE;
        // @hide
        let base = base - BASE + self.base; // 0 for a PIE (Chapter 21)
        // After RELRO sections, `.` is where RELRO ends, on a page boundary
        // (DATA_SEGMENT_RELRO_END; Chapter 21's .dynamic).
        let edata_value = match edata {
            Some(s) if Layout::is_relro(&s.name) => align_up(edata_value, PAGE),
            _ => edata_value,
        };
        // @show
        match symbol {
            ScriptSymbol::EhdrStart | ScriptSymbol::ExecutableStart => {
                (base, self.sections.iter().find(counted).and_then(index))
            }
            ScriptSymbol::Etext => {
                let last = self.sections.iter().rfind(of(Class::Code));
                (last.map_or(base, |s| s.addr + s.size), last.and_then(index))
            }
            ScriptSymbol::Edata => {
                // DATA_SEGMENT_RELRO_END, after .got, assigns to `.`: a
                // section after it, such as .data, or else the next one.
                let after_relro = |s: &&OutputSection| {
                    in_file(s) && counted(s) && !Layout::is_relro(&s.name)
                };
                let last = self.sections.iter().rfind(after_relro).and_then(index);
                (edata_value, last.or(first_bss).or(last_counted))
            }
            ScriptSymbol::BssStart => (edata_value, first_bss.or(last_counted)),
            ScriptSymbol::End => {
                let ends =
                    self.sections.iter().filter(writable).map(|s| s.addr + s.size);
                (align_up(ends.max().unwrap_or(edata_value), 8), last_counted)
            }
            ScriptSymbol::ArrayStart(".rela.iplt")
            | ScriptSymbol::ArrayEnd(".rela.iplt") => {
                // Where .rela.iplt would be: after the headers and notes.
                let headers = self.segments.first().expect("the headers' segment");
                let value = headers.vaddr + headers.memsz;
                let prev = self.sections.iter().rfind(of(Class::Headers));
                let next = self
                    .sections
                    .iter()
                    .find(|s| counted(s) && s.class() != Class::Headers);
                (value, nearby(prev, next, value).and_then(index).or(last_counted))
            }
            ScriptSymbol::ArrayStart(section) | ScriptSymbol::ArrayEnd(section) => {
                let end = matches!(symbol, ScriptSymbol::ArrayEnd(_));
                self.bound(section, end).unwrap_or_else(|| {
                    // No such section: where it would have been, counted in
                    // an array section before it, or else the next section.
                    let arrays = [".preinit_array", ".init_array", ".fini_array"];
                    let rank = |n: &str| arrays.iter().position(|&a| a == n);
                    let before = |s: &&OutputSection| {
                        counted(s)
                            && rank(&s.name) < rank(section)
                            && rank(&s.name).is_some()
                            // @hide
                            || counted(s) && s.flags & SHF_TLS != 0 // Chapter 16
                        // @show
                    };
                    let at = self.sections.iter().rfind(before);
                    // .tbss ends where it starts (Chapter 16).
                    let value =
                        at.map_or(self.data_base, |s| s.addr + memory_size(s));
                    // The symbol goes with a section next to it, as bfd's
                    // _bfd_nearby_section chooses one.
                    let prev = self.sections.iter().rfind(|s| {
                        counted(s) && (s.class() != Class::Writable || before(s))
                    });
                    let next = self
                        .sections
                        .iter()
                        .find(|s| of(Class::Writable)(s) && !before(s));
                    let near = nearby(prev, next, value);
                    (value, near.and_then(index).or(last_counted))
                })
            }
            ScriptSymbol::SectionStart | ScriptSymbol::SectionStop => {
                let section =
                    name.strip_prefix("__start_").or(name.strip_prefix("__stop_"));
                let end = symbol == ScriptSymbol::SectionStop;
                self.bound(section.unwrap_or(name), end).unwrap_or((0, None))
            }
        }
    }

    /// The start or the end of output section `name`, and its index, if it
    /// has anything in it.
    fn bound(&self, name: &str, end: bool) -> Option<(u64, Option<usize>)> {
        let s = self.output_section(name).filter(|s| s.size > 0)?;
        Some((if end { s.addr + s.size } else { s.addr }, self.index_of(name)))
    }
    // @end
}

// @listing memory-size
/// Whether `s` is `.tbss`: thread-local and with no file contents. It is
/// not memory of the program's own: it is the zeroed tail of the TLS
/// image that each thread's block is made from, so the sections after it
/// take the same addresses (psABI and gABI "Thread-Local Storage";
/// Chapter 16 lays it out).
pub fn is_tls_bss(s: &OutputSection) -> bool {
    s.flags & SHF_TLS != 0 && s.kind == SHT_NOBITS
}

/// The memory `s` takes from the address space: none for `.tbss`.
pub fn memory_size(s: &OutputSection) -> u64 {
    if is_tls_bss(s) { 0 } else { s.size }
}
// @end

// @listing nearby
/// The output section bfd gives a symbol whose own section was removed for
/// being empty, such as `__fini_array_start` with no `.fini_array`
/// (`_bfd_nearby_section`): of the sections just before and after, the one
/// whose kind (thread-local or loaded, read-only, code) matches an empty
/// section's, or, when they are alike, the nearer, the next on a tie.
fn nearby<'a>(
    prev: Option<&'a OutputSection>,
    next: Option<&'a OutputSection>,
    value: u64,
) -> Option<&'a OutputSection> {
    let (prev, next) = match (prev, next) {
        (None, next) => return next,
        (prev, None) => return prev,
        (Some(p), Some(n)) => (p, n),
    };
    let loaded = |s: &OutputSection| s.kind != SHT_NOBITS;
    let tls = |s: &OutputSection| s.flags & SHF_TLS != 0;
    let read_only = |s: &OutputSection| s.flags & SHF_WRITE == 0;
    let code = |s: &OutputSection| s.flags & SHF_EXECINSTR != 0;
    // An empty output section has none of these flags; `next` is loaded
    // into memory, as it is allocated, so it differs from it at once.
    if tls(prev) != tls(next) || loaded(prev) != loaded(next) {
        return Some(prev);
    }
    if read_only(prev) != read_only(next) {
        return Some(if read_only(next) { prev } else { next });
    }
    if code(prev) != code(next) {
        return Some(if code(next) { prev } else { next });
    }
    let after_prev = value.saturating_sub(prev.addr + prev.size);
    let before_next = next.addr.saturating_sub(value);
    Some(if after_prev < before_next { prev } else { next })
}
// @end
