//! Chapters 22 to 24: an executable that uses shared libraries. What it
//! takes from them is resolved when it runs, by the dynamic linker that
//! `.interp` names: it needs the names (`.dynsym`, `.dynstr`, and the hash
//! tables that look them up), the libraries (`DT_NEEDED`), and the places
//! to write their addresses (`.rela.dyn` and `.rela.plt`).

use crate::dynamic::*;
use crate::elf::*;
use crate::got::{Got, Target};
use crate::layout::is_kept;
use crate::layout::{Layout, OutputSection};
use crate::link::Link;
use crate::object::{Object, Symbol};
use crate::resolve::{Definition, Symbols};
use crate::shared::SharedLibrary;
use crate::symtab::{StringTable, hash_order};
use crate::x86_64::*;
use std::collections::{HashMap, HashSet};

/// A function whose code its library picks at load time.
const STT_GNU_IFUNC: u8 = 10;

// @listing made
/// A piece of an output section that the linker makes, which GNU ld makes
/// as a section of the first input file: the `.eh_frame` entries that
/// describe the PLT (Chapter 24), and the copy of a library's variable
/// (`Imports::copies`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Made {
    Copy(usize),
    // @hide
    PltEhFrame, // Chapter 24
    PltGotEhFrame,
    // @show
}
// @end

// @listing plt-eh-frame
/// The file number `EhFrames` knows the PLT's entries by (Chapter 24).
pub const MADE: usize = usize::MAX;

/// The `.eh_frame` entries GNU ld writes for a lazy PLT: a CIE, and an
/// FDE whose start (offset 0x20) and size (0x24) are filled in, with a
/// rule for where the return address is in any PLT entry
/// (`elf_x86_64_eh_frame_lazy_plt` in binutils).
pub const PLT_EH_FRAME: [u8; 64] = [
    0x14, 0, 0, 0, 0, 0, 0, 0, 1, b'z', b'R', 0, 1, 0x78, 16, 1, 0x1b, 0x0c, 7, 8,
    0x90, 1, 0, 0, // the CIE
    0x24, 0, 0, 0, 0x1c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0e, 16, 0x46, 0x0e,
    24, 0x4a, 0x0f, 11, 0x77, 8, 0x80, 0, 0x3f, 0x1a, 0x3b, 0x2a, 0x33, 0x24, 0x22,
    0, 0, 0, 0, // the FDE
];

/// GNU ld's `.eh_frame` entries for `.plt.got`: the same CIE as the
/// lazy PLT's, and an FDE with no instructions, as a jump through the GOT
/// leaves the stack as the call made it (`elf_x86_64_eh_frame_non_lazy_plt`).
pub const PLT_GOT_EH_FRAME: [u8; 48] = [
    0x14, 0, 0, 0, 0, 0, 0, 0, 1, b'z', b'R', 0, 1, 0x78, 16, 1, 0x1b, 0x0c, 7, 8,
    0x90, 1, 0, 0, // the CIE
    0x14, 0, 0, 0, 0x1c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, // the FDE
];
// @end

// @listing copy
/// A variable of a shared library that the executable's code refers to
/// directly, so that the executable needs its own copy, which the dynamic
/// linker fills from the library's (`R_X86_64_COPY`) and the library then
/// uses too. Every name the library has for the variable goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    /// The global the copy relocation names: the library's strong name
    /// for the variable, if it has one.
    pub owner: usize,
    pub aliases: Vec<usize>,
    pub size: u64,
    pub align: u64,
    /// Whether the library's variable is read-only once relocated (in its
    /// `PT_GNU_RELRO`), so that the copy goes in `.data.rel.ro`, not
    /// `.bss`.
    pub relro: bool,
}
// @end

// @listing imports
/// What a dynamically linked executable needs from its shared libraries.
#[derive(Debug, Default)]
pub struct Imports {
    /// The globals called through the PLT, in its order (Chapter 24).
    pub plt: Vec<usize>,
    /// The globals a library defines, and how many 64-bit words in the
    /// executable hold the address of one.
    shared: HashSet<usize>,
    words: usize,
    /// The globals with entries in `.plt.got` instead (Chapter 24).
    pub plt_got: Vec<usize>,
    /// The variables copied into `.bss`.
    pub copies: Vec<Copy>,
    copy_of: HashMap<usize, usize>,
    plt_of: HashMap<usize, usize>,
    /// The globals in `.dynsym`, after its null symbol, in order; the last
    /// `hashed` of them are the ones `.gnu.hash` finds.
    pub dynsyms: Vec<usize>,
    pub hashed: usize,
    /// The indices in `.dynsym` in the order of GNU ld's walk.
    pub walked: Vec<usize>,
    // @hide
    /// Each dynamic symbol's version index (`.gnu.version`), and the
    /// versions needed of each library, by library, with the index each
    /// was given (`.gnu.version_r`), in GNU ld's order (Chapter 25).
    pub versym: Vec<u16>,
    pub verneed: Vec<(usize, Vec<(String, u16)>)>,
    /// The library functions whose address a non-PIE executable takes,
    /// which then is their PLT entry's, in every module (Chapter 24).
    pub canonical: HashSet<usize>,
    // @show
    /// `.dynstr`, the offset in it of each name, and the `DT_NEEDED`
    /// names.
    pub dynstr: Vec<u8>,
    offsets: HashMap<String, u32>,
    pub needed: Vec<String>,
}
// @end

// @listing walk
impl Symbols {
    /// The globals in the order of GNU ld's walk over its hash table
    /// (`hash_order`), where a shared library's names are added when the
    /// library is loaded, all of them, though only those a file mentions
    /// or a copy brings along are globals here.
    pub fn walk(&self) -> Vec<usize> {
        let mut names: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        // @hide
        let mut versioned = HashSet::new();
        // @show
        for file in 0..=self.bindings.len() {
            for library in self.libraries.iter().filter(|l| l.position == file) {
                // @hide
                if library.versions.iter().any(Option::is_some) {
                    // glibc's names (Chapter 25)
                    versioned_names(library, &mut seen, &mut names, &mut versioned);
                    continue;
                }
                // @show
                for s in &library.symbols[library.first_global..] {
                    if seen.insert(s.name.clone()) {
                        names.push(s.name.clone());
                    }
                }
            }
            for g in self.bindings.get(file).into_iter().flatten().flatten() {
                let name = &self.globals[*g].name;
                if seen.insert(name.clone()) {
                    names.push(name.clone());
                }
            }
        }
        for g in &self.globals {
            if seen.insert(g.name.clone()) {
                names.push(g.name.clone()); // the linker's own, added last
            }
        }
        let stands_for = |name: &str| {
            // @hide
            // A versioned name (`puts@@GLIBC_2.2.5`) stands for its global;
            // the plain name ld adds after it points to it, so stands for
            // none (Chapter 25).
            let name = match name.split_once("@@") {
                Some((plain, _)) => plain,
                None if versioned.contains(name) || name.contains('@') => {
                    return None;
                }
                None => name,
            };
            // @show
            self.index(name)
        };
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let order = hash_order(&refs).into_iter();
        order.filter_map(|i| stands_for(&names[i])).collect()
    }
}
// @end

/// The names GNU ld's hash table gets from a library with symbol versions
/// (Chapter 25): for a default version's definition, `puts@@GLIBC_2.2.5`,
/// then plain `puts`, which points to it, then `puts@GLIBC_2.2.5`; for a
/// hidden version or a reference to another library's version, only
/// `name@VERSION`. `versioned` collects the plain names that only point.
fn versioned_names(
    library: &SharedLibrary,
    seen: &mut HashSet<String>,
    names: &mut Vec<String>,
    versioned: &mut HashSet<String>,
) {
    let mut add = |name: String| {
        if seen.insert(name.clone()) {
            names.push(name);
        }
    };
    for (i, s) in library.symbols.iter().enumerate().skip(library.first_global) {
        let table_name = library.table_name(i);
        let default = table_name.contains("@@");
        if table_name != s.name {
            add(table_name.clone());
            if default {
                versioned.insert(s.name.clone());
            }
        }
        let plain = !library.is_hidden(i)
            && !(s.is_undefined() && library.version(i).is_some());
        if plain {
            add(s.name.clone());
        }
        if default {
            add(table_name.replacen("@@", "@", 1));
        }
    }
}

// @listing reference-kinds
/// How the executable's code refers to a global a shared library defines:
/// by calling it (`R_X86_64_PLT32`), which a PLT entry serves, or by its
/// address, which for a function is its PLT entry's too, and for a
/// variable means a copy. A GOT load (`GOTPCREL`) needs neither: the
/// dynamic linker fills in the GOT entry (`R_X86_64_GLOB_DAT`).
fn references(
    objects: &[Object],
    symbols: &Symbols,
    pie: bool,
) -> (Vec<bool>, Vec<bool>) {
    let mut plt = vec![false; symbols.globals.len()];
    let mut copy = vec![false; symbols.globals.len()];
    for (file, object) in objects.iter().enumerate() {
        for (index, s) in object.sections.iter().enumerate() {
            if !is_kept(s) || symbols.is_discarded(file, index) {
                continue;
            }
            for r in &s.relocs {
                let Some(g) = symbols.bindings[file][r.symbol as usize] else {
                    continue;
                };
                let at = match symbols.globals[g].definition {
                    Definition::Shared(at) => at,
                    // A call to nothing, in a PIE: GNU ld gives it a PLT
                    // entry all the same (Chapter 24).
                    Definition::Undefined if pie && r.kind == R_X86_64_PLT32 => {
                        plt[g] = true;
                        continue;
                    }
                    _ => continue,
                };
                let function = symbols.shared_symbol(at).kind == STT_FUNC;
                match r.kind {
                    R_X86_64_PLT32 => plt[g] = true,
                    R_X86_64_PC32 | R_X86_64_32 | R_X86_64_32S => {
                        if function {
                            plt[g] = true
                        } else {
                            copy[g] = true
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    (plt, copy)
}
// @end

/// The library functions whose address the kept sections take, with an
/// absolute or PC-relative relocation that isn't a call: in a non-PIE
/// executable, GNU ld makes each one's PLT entry its address for every
/// module, by giving the function that value in `.dynsym` (Chapter 24).
fn addresses_taken(objects: &[Object], symbols: &Symbols) -> HashSet<usize> {
    let mut taken = HashSet::new();
    for (file, object) in objects.iter().enumerate() {
        for (index, s) in object.sections.iter().enumerate() {
            if !is_kept(s) || symbols.is_discarded(file, index) {
                continue;
            }
            for r in &s.relocs {
                let address =
                    matches!(r.kind, R_X86_64_PC32 | R_X86_64_32 | R_X86_64_32S);
                let Some(g) = symbols.bindings[file][r.symbol as usize] else {
                    continue;
                };
                if let Definition::Shared(at) = symbols.globals[g].definition
                    && address
                    && symbols.shared_symbol(at).kind == STT_FUNC
                {
                    taken.insert(g);
                }
            }
        }
    }
    taken
}

// @listing words
/// How many 64-bit words of the kept sections hold the address of a name
/// a library defines (and the executable has no copy of): each needs an
/// `R_X86_64_64` relocation in `.rela.dyn`.
fn words(
    objects: &[Object],
    symbols: &Symbols,
    copy_of: &HashMap<usize, usize>,
) -> usize {
    let mut count = 0;
    for (file, object) in objects.iter().enumerate() {
        for (index, s) in object.sections.iter().enumerate() {
            if !is_kept(s) || symbols.is_discarded(file, index) {
                continue;
            }
            for r in s.relocs.iter().filter(|r| r.kind == R_X86_64_64) {
                if let Some(g) = symbols.bindings[file][r.symbol as usize]
                    && matches!(symbols.globals[g].definition, Definition::Shared(_))
                    && !copy_of.contains_key(&g)
                {
                    count += 1;
                }
            }
        }
    }
    count
}
// @end

// @listing copies
/// The copies the variables in `wanted` need, in the order of `walk`: one
/// per variable, under the library's strong name for it, with all of the
/// library's names for it. It keeps the alignment of the library's
/// section, as far as the variable's address there shows it.
fn copies(symbols: &Symbols, wanted: &[bool], walk: &[usize]) -> Vec<Copy> {
    let mut copies: Vec<Copy> = Vec::new();
    for &g in walk.iter().filter(|&&g| wanted[g]) {
        let Definition::Shared(at) = symbols.globals[g].definition else { continue };
        let s = symbols.shared_symbol(at);
        let library = &symbols.libraries[at.file];
        let same = |t: &Symbol| {
            !t.is_undefined() && t.shndx == s.shndx && t.value == s.value
        };
        let names = library.definitions().filter(|t| same(t));
        let aliases: Vec<usize> = names
            .filter_map(|t| symbols.index(&t.name))
            .filter(|&a| library_of(symbols, a) == Some(at.file))
            .collect();
        if copies.iter().any(|c| c.aliases.contains(&g)) {
            continue;
        }
        let strong = aliases.iter().copied().find(|&a| {
            let Definition::Shared(b) = symbols.globals[a].definition else {
                return false;
            };
            symbols.shared_symbol(b).bind == STB_GLOBAL
        });
        let section =
            library.section_align.get(s.shndx as usize).copied().unwrap_or(1);
        let by_address =
            if s.value == 0 { section } else { 1 << s.value.trailing_zeros() };
        copies.push(Copy {
            owner: strong.unwrap_or(g),
            aliases,
            size: s.size,
            align: section.min(by_address).max(1),
            relro: library
                .section_relro
                .get(s.shndx as usize)
                .copied()
                .unwrap_or(false),
        });
    }
    copies
}

/// The library that defines `globals[g]`, if one does.
fn library_of(symbols: &Symbols, g: usize) -> Option<usize> {
    match symbols.globals[g].definition {
        Definition::Shared(at) => Some(at.file),
        _ => None,
    }
}
// @end

// @listing is-dynamic-symbol
/// Which globals go into `.dynsym`: each that a file refers to and a
/// library defines; each that a file defines and a library defines or
/// refers to, so that the library uses the executable's; the names of the
/// copied variables; and, as GNU ld does, a weak reference to nothing that
/// the GOT holds, for the dynamic linker to fill in if it can.
fn dynamic_globals(symbols: &Symbols, copies: &[Copy], got: &Got) -> Vec<bool> {
    let library_names: HashSet<&str> = symbols
        .libraries
        .iter()
        .flat_map(|l| l.symbols[l.first_global..].iter().map(|s| s.name.as_str()))
        .collect();
    let mut dynamic = vec![false; symbols.globals.len()];
    for (g, global) in symbols.globals.iter().enumerate().take(symbols.regular) {
        dynamic[g] = match global.definition {
            Definition::Shared(_) => true,
            Definition::Strong(_)
            | Definition::Weak(_)
            | Definition::Common { .. } => {
                library_names.contains(global.name.as_str())
            }
            Definition::Undefined => {
                got.offset(Target::Global(g)).is_some()
                    && !symbols.libraries.is_empty()
            }
            Definition::Linker(_) => false,
        };
    }
    for copy in copies {
        for &a in &copy.aliases {
            dynamic[a] = true;
        }
    }
    dynamic
}
// @end

// @listing bucket-count
/// The number of hash buckets GNU ld gives `n` names: the largest of its
/// list of sizes that isn't more than `n` (`compute_bucket_count`, without
/// `-O`).
pub fn bucket_count(n: usize) -> usize {
    const SIZES: [usize; 16] = [
        1, 3, 17, 37, 67, 97, 131, 197, 263, 521, 1031, 2053, 4099, 8209, 16411,
        32771,
    ];
    let mut best = SIZES[0];
    for pair in SIZES.windows(2) {
        best = pair[0];
        if n < pair[1] {
            return best;
        }
    }
    SIZES[SIZES.len() - 1].max(best)
}

/// The number of buckets in `.gnu.hash` for `n` names: as for `.hash`,
/// but at least two.
pub fn gnu_bucket_count(n: usize) -> usize {
    bucket_count(n).max(2)
}

/// The hash of `name` in `.hash` (the System V ABI's).
pub fn elf_hash(name: &str) -> u32 {
    let mut h: u32 = 0;
    for c in name.bytes() {
        h = (h << 4).wrapping_add(u32::from(c));
        let g = h & 0xf000_0000;
        if g != 0 {
            h ^= g >> 24;
        }
        h &= !g;
    }
    h
}

/// The hash of `name` in `.gnu.hash` (Bernstein's, h * 33 + c).
pub fn gnu_hash(name: &str) -> u32 {
    name.bytes().fold(5381u32, |h, c| h.wrapping_mul(33).wrapping_add(u32::from(c)))
}
// @end

impl Imports {
    // @listing imports-new
    /// What `objects` need from the libraries `symbols` resolved names to,
    /// with the GOT entries `got` has, laid out as GNU ld lays them out.
    pub fn new(
        objects: &[Object],
        symbols: &Symbols,
        got: &Got,
        pie: bool,
    ) -> Imports {
        let walk = symbols.walk();
        let (wants_plt, wants_copy) = references(objects, symbols, pie);
        // A name with a GOT entry too gets a PLT entry that jumps through
        // that, in `.plt.got`, which needs no lazy binding (Chapter 24).
        let in_got = |g: usize| got.offset(Target::Global(g)).is_some();
        let wanted = walk.iter().copied().filter(|&g| wants_plt[g]);
        let (plt_got, plt): (Vec<usize>, Vec<usize>) =
            wanted.partition(|&g| in_got(g));
        let copies = copies(symbols, &wants_copy, &walk);
        let mut copy_of = HashMap::new();
        for (i, c) in copies.iter().enumerate() {
            for &a in &c.aliases {
                copy_of.insert(a, i);
            }
            copy_of.insert(c.owner, i);
        }
        let dynamic = dynamic_globals(symbols, &copies, got);
        // Names the executable doesn't define come first; then those it
        // does, which .gnu.hash finds, by bucket.
        // @hide
        // Functions whose address is their PLT entry's (Chapter 24).
        let canonical =
            if pie { HashSet::new() } else { addresses_taken(objects, symbols) };
        // @show
        let defined = |g: usize| {
            // @hide
            if canonical.contains(&g) {
                return true; // its address is here (Chapter 24)
            }
            // @show
            // @hide
            if plt_got.contains(&g) && !symbols.libraries.is_empty() {
                return true; // served by .plt.got, so GNU ld finds (Chapter 25)
            }
            // @show
            !matches!(
                symbols.globals[g].definition,
                Definition::Shared(_) | Definition::Undefined
            ) || copy_of.contains_key(&g)
        };
        let all: Vec<usize> = walk.iter().copied().filter(|&g| dynamic[g]).collect();
        let mut dynsyms: Vec<usize> =
            all.iter().copied().filter(|&g| !defined(g)).collect();
        let mut hashed: Vec<usize> =
            all.iter().copied().filter(|&g| defined(g)).collect();
        let buckets = gnu_bucket_count(hashed.len()) as u32;
        hashed.sort_by_key(|&g| gnu_hash(&symbols.globals[g].name) % buckets);
        let count = hashed.len();
        dynsyms.extend(hashed);
        let index = |g: usize| 1 + dynsyms.iter().position(|&d| d == g).expect("in");
        let walked = all.iter().map(|&g| index(g)).collect();
        let (dynstr, offsets, needed) =
            dynamic_strings(symbols, &dynamic, &copies, &walk);
        // @hide
        let verneed = version_needs(symbols, &all); // Chapter 25
        let mut versym = vec![0u16; 1 + dynsyms.len()];
        for (i, &g) in dynsyms.iter().enumerate() {
            versym[i + 1] = version_of(symbols, g)
                .and_then(|(l, v)| {
                    let (_, list) = verneed.iter().find(|(lib, _)| *lib == l)?;
                    list.iter().find(|(n, _)| n == v).map(|&(_, index)| index)
                })
                .unwrap_or(1);
        }
        // @show
        Imports {
            plt_of: plt.iter().enumerate().map(|(i, &g)| (g, i)).collect(),
            plt,
            plt_got,
            shared: (0..symbols.globals.len())
                .filter(|&g| {
                    matches!(symbols.globals[g].definition, Definition::Shared(_))
                })
                .collect(),
            words: words(objects, symbols, &copy_of),
            copies,
            copy_of,
            dynsyms,
            hashed: count,
            walked,
            // @hide
            versym,
            verneed,
            canonical,
            // @show
            dynstr,
            offsets,
            needed,
        }
    }
    // @end

    // @listing imports-accessors
    /// The PLT entry of `globals[g]`, if it has one.
    pub fn plt_entry(&self, g: usize) -> Option<usize> {
        self.plt_of.get(&g).copied()
    }

    /// The copy `globals[g]` is a name of, if it is one.
    pub fn copy(&self, g: usize) -> Option<usize> {
        self.copy_of.get(&g).copied()
    }

    /// The offset of `name` in `.dynstr`.
    pub fn name_offset(&self, name: &str) -> u32 {
        self.offsets.get(name).copied().unwrap_or(0)
    }

    /// How many relocations `.rela.dyn` has for what the libraries
    /// define: one per GOT entry of a dynamic symbol, and one per copy.
    pub fn relocation_count(&self, got: &Got) -> usize {
        let dynamic = |t: &&Target| match **t {
            Target::Global(g) => self.dynsyms.contains(&g) && self.copy(g).is_none(),
            Target::Local(_) => false,
        };
        got.entries.iter().filter(dynamic).count() + self.copies.len() + self.words
    }

    /// For a 64-bit word that holds the address of `globals[g]`, the index
    /// in `.dynsym` that its `R_X86_64_64` relocation names, if the
    /// dynamic linker must fill it in: if a library defines `g`, and the
    /// executable has no copy of it.
    pub fn word_symbol(&self, g: usize) -> Option<usize> {
        if self.copy(g).is_some() {
            return None;
        }
        self.dynsym_index(g).filter(|_| self.shared.contains(&g))
    }

    /// The index in `.dynsym` of `globals[g]`.
    pub fn dynsym_index(&self, g: usize) -> Option<usize> {
        self.dynsyms.iter().position(|&d| d == g).map(|i| i + 1)
    }
    // @end
}

// @listing version-needs
/// The library and version that `globals[g]` binds to, if it is versioned.
fn version_of(symbols: &Symbols, g: usize) -> Option<(usize, &str)> {
    let Definition::Shared(at) = symbols.globals[g].definition else { return None };
    Some((at.file, symbols.libraries[at.file].version(at.index)?))
}

/// The versions the dynamic symbols `dynamic` (in walk order) need, by
/// library: GNU ld numbers each version from 2 as its walk first meets it,
/// and puts each new library, and each new version of a library, at the
/// front of its list (`elf_link_find_version_dependencies`).
fn version_needs(
    symbols: &Symbols,
    dynamic: &[usize],
) -> Vec<(usize, Vec<(String, u16)>)> {
    let mut needs: Vec<(usize, Vec<(String, u16)>)> = Vec::new();
    let mut next = 2;
    for &g in dynamic {
        let Some((library, version)) = version_of(symbols, g) else { continue };
        let at = match needs.iter().position(|(l, _)| *l == library) {
            Some(at) => at,
            None => {
                needs.insert(0, (library, Vec::new()));
                0
            }
        };
        if !needs[at].1.iter().any(|(v, _)| v == version) {
            needs[at].1.insert(0, (version.to_string(), next));
            next += 1;
        }
    }
    needs
}
// @end

// @listing dynamic-strings
/// `.dynstr`: the names of the dynamic symbols and the `DT_NEEDED` names,
/// in the order GNU ld adds them, which is the order of the link line. A
/// library's names that the files before it mention are added when it is
/// loaded, in the library's order, with the names its copied variables
/// bring, and then its own name; a later file's names are added as it is
/// loaded. A name that ends another is stored only once (`StringTable`).
fn dynamic_strings<'a>(
    symbols: &'a Symbols,
    dynamic: &[bool],
    copies: &[Copy],
    walk: &[usize],
) -> (Vec<u8>, HashMap<String, u32>, Vec<String>) {
    let mut first_file = vec![usize::MAX; symbols.globals.len()];
    for (file, bindings) in symbols.bindings.iter().enumerate() {
        for &g in bindings.iter().flatten() {
            first_file[g] = first_file[g].min(file);
        }
    }
    let plain = |l: &'a SharedLibrary| l.symbols[l.first_global..].iter();
    // @hide
    // Not a hidden version, nor a reference to another library's version
    // (`fputs@GLIBC_2.2.5`): other names in ld's table (Chapter 25).
    let plain = |l: &'a SharedLibrary| {
        let versions = l.versions.iter().skip(l.first_global);
        plain(l)
            .zip(versions)
            .filter(|(s, v)| {
                !matches!(v, Some((_, true))) && !(s.is_undefined() && v.is_some())
            })
            .map(|(s, _)| s)
    };
    let all: Vec<usize> = walk.iter().copied().filter(|&g| dynamic[g]).collect();
    let versions: Vec<String> = version_needs(symbols, &all)
        .into_iter()
        .flat_map(|(_, v)| v.into_iter().map(|(n, _)| n))
        .collect();
    // @show
    let mut library_at: HashMap<&str, usize> = HashMap::new();
    for l in &symbols.libraries {
        for s in plain(l) {
            library_at.entry(s.name.as_str()).or_insert(l.position);
        }
    }
    let mut table = StringTable::default();
    let mut needed = Vec::new();
    let mut added = vec![false; symbols.globals.len()];
    let mut add = |g: usize, table: &mut StringTable| {
        if dynamic[g] && !added[g] {
            added[g] = true;
            table.add(&symbols.globals[g].name);
        }
    };
    for file in 0..=symbols.bindings.len() {
        for l in symbols.libraries.iter().filter(|l| l.position == file) {
            for s in plain(l) {
                if let Some(g) = symbols.index(&s.name)
                    && first_file[g] < file
                {
                    add(g, &mut table);
                }
            }
        }
        for g in symbols.bindings.get(file).into_iter().flatten().flatten() {
            let name = symbols.globals[*g].name.as_str();
            if library_at.get(name).is_some_and(|&p| p <= file) {
                add(*g, &mut table);
            }
        }
    }
    // Then what ld adds as it sizes the dynamic sections: the names that
    // come with the copies, the libraries needed, and their versions.
    for &a in copies.iter().flat_map(|c| &c.aliases) {
        add(a, &mut table);
    }
    for (li, l) in symbols.libraries.iter().enumerate() {
        // @hide
        if !symbols.needs(li) {
            continue; // as-needed, and not needed (Chapter 25)
        }
        // @show
        needed.push((li, table.add(l.needed_name())));
    }
    // @hide
    for version in &versions {
        table.add(version); // the versions the executable needs (Chapter 25)
    }
    // @show
    for &g in walk {
        add(g, &mut table); // the rest, such as weak references to nothing
    }
    let (bytes, offsets) = table.finish();
    let mut by_name = HashMap::new();
    for (g, global) in symbols.globals.iter().enumerate() {
        if added[g] {
            let id = table.add(&global.name); // already there: its id
            by_name.insert(global.name.clone(), offsets[id]);
        }
    }
    // @hide
    for version in &versions {
        let id = table.add(version);
        by_name.insert(version.clone(), offsets[id]);
    }
    // @show
    let mut names = Vec::new();
    for (l, id) in needed.into_iter().map(|(l, id)| (&symbols.libraries[l], id)) {
        by_name.insert(l.needed_name().to_string(), offsets[id]);
        names.push(l.needed_name().to_string());
    }
    (bytes, by_name, names)
}
// @end

// @listing import-tags
/// The entries of a dynamically linked executable's `.dynamic`, by tag:
/// first the libraries it needs, and then, as for a static PIE
/// (`dynamic_tags`), what the dynamic linker must find, with the PLT's
/// relocations (Chapter 24) before the others.
pub fn import_tags(
    layout: &Layout,
    symbols: &Symbols,
    relocations: usize,
    relatives: usize,
    pie: bool,
) -> Vec<u64> {
    let mut tags = vec![DT_NEEDED; symbols.libraries.len()];
    // @hide
    let needed = (0..symbols.libraries.len()).filter(|&l| symbols.needs(l));
    tags.truncate(needed.count()); // only the libraries needed (Chapter 25)
    // @show
    let has = |name: &str| layout.output_section(name).is_some_and(|s| s.size > 0);
    for (name, tag) in [("_init", DT_INIT), ("_fini", DT_FINI)] {
        let defined = symbols.get(name).is_some_and(|g| {
            matches!(g.definition, Definition::Strong(_) | Definition::Weak(_))
        });
        if defined {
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
    if relocations > 0 {
        tags.extend([DT_RELA, DT_RELASZ, DT_RELAENT]);
    }
    if pie {
        tags.push(DT_FLAGS_1);
    }
    // @hide
    if has(".gnu.version_r") {
        tags.extend([DT_VERNEED, DT_VERNEEDNUM, DT_VERSYM]); // Chapter 25
    }
    // @show
    if relatives > 0 {
        tags.push(DT_RELACOUNT);
    }
    tags.push(DT_NULL);
    tags
}
// @end

// @listing import-sections
/// Gives the dynamic linking sections their sizes for `imports`, adding
/// those a static PIE doesn't have: `.interp`, naming the dynamic linker,
/// and the PLT and its relocations (Chapter 24). `relocations` is the
/// number of entries in `.rela.dyn`, `relatives` of them relative.
pub fn add_import_sections(
    layout: &mut Layout,
    symbols: &Symbols,
    imports: &Imports,
    interpreter: &str,
    (relocations, relatives): (usize, usize),
    pie: bool,
) {
    let count = 1 + imports.dynsyms.len();
    let buckets = bucket_count(count - 1);
    let (gnu_buckets, words) = gnu_hash_shape(imports.hashed);
    let sizes = [
        (".hash", 4 * (2 + buckets + count) as u64),
        (
            ".gnu.hash",
            16 + 8 * words as u64 + 4 * (gnu_buckets + imports.hashed) as u64,
        ),
        (".dynsym", SYM_SIZE * count as u64),
        (".dynstr", imports.dynstr.len() as u64),
    ];
    for (name, size) in sizes {
        let o = layout.index_of(name).expect("add_dynamic_sections made it");
        layout.sections[o].size = size;
    }
    let interp = interpreter.len() as u64 + 1;
    add(layout, (".interp", SHT_PROGBITS, SHF_ALLOC), (interp, 1, 0));
    let size = RELA_SIZE * relocations as u64;
    let o = add(layout, (".rela.dyn", SHT_RELA, SHF_ALLOC), (size, 8, RELA_SIZE));
    layout.sections[o].link = Some(".dynsym");
    // @hide
    add_plt_sections(layout, imports); // Chapter 24
    if !imports.verneed.is_empty() {
        // Chapter 25
        let size = 2 * count as u64;
        let kind = (".gnu.version", SHT_GNU_VERSYM, SHF_ALLOC);
        let o = add(layout, kind, (size, 2, 2));
        layout.sections[o].link = Some(".dynsym");
        let size: usize =
            imports.verneed.iter().map(|(_, v)| 16 + 16 * v.len()).sum();
        let kind = (".gnu.version_r", SHT_GNU_VERNEED, SHF_ALLOC);
        let o = add(layout, kind, (size as u64, 8, 0));
        layout.sections[o].link = Some(".dynstr");
        layout.sections[o].info = imports.verneed.len() as u32;
    }
    // @show
    // ld leaves room for five more entries, less one for DT_RELACOUNT.
    let tags = import_tags(layout, symbols, relocations, relatives, pie);
    let spare = if relatives > 0 { 4 } else { 5 };
    let o = layout.index_of(".dynamic").expect("add_dynamic_sections made it");
    layout.sections[o].size = 16 * (tags.len() + spare) as u64;
}
// @end

// @listing plt-sections
/// Adds the PLT's sections for `imports` (Chapter 24): `.got.plt`, with
/// its three reserved words and one per lazy entry; the PLT, its first
/// entry and one per lazy entry; `.plt.got`, one entry per name the GOT
/// has; and the lazy entries' relocations.
pub fn add_plt_sections(layout: &mut Layout, imports: &Imports) {
    let entries = imports.plt.len() as u64;
    let data = SHF_ALLOC | SHF_WRITE;
    add(layout, (".got.plt", SHT_PROGBITS, data), (24 + 8 * entries, 8, 8));
    let code = SHF_ALLOC | SHF_EXECINSTR;
    if entries > 0 || !imports.plt_got.is_empty() {
        add(layout, (".plt", SHT_PROGBITS, code), (16 * (entries + 1), 16, 16));
    }
    if !imports.plt_got.is_empty() {
        let size = 8 * imports.plt_got.len() as u64;
        add(layout, (".plt.got", SHT_PROGBITS, code), (size, 8, 8));
    }
    if entries > 0 {
        let flags = SHF_ALLOC | SHF_INFO_LINK;
        let size = RELA_SIZE * entries;
        let o = add(layout, (".rela.plt", SHT_RELA, flags), (size, 8, RELA_SIZE));
        layout.sections[o].link = Some(".dynsym");
        layout.sections[o].info_link = Some(".got.plt");
    }
}
// @end

// @listing section-shapes
/// Sets the size, alignment and entry size of output section `name`,
/// made with `kind` and `flags` if there is none yet.
fn add(
    layout: &mut Layout,
    (name, kind, flags): (&str, u32, u64),
    (size, align, entsize): (u64, u64, u64),
) -> usize {
    let o = match layout.index_of(name) {
        Some(o) => o,
        None => layout.add_section(OutputSection::new(name, kind, flags)),
    };
    let s = &mut layout.sections[o];
    (s.size, s.align, s.entsize) = (size, align, entsize);
    o
}

/// The shape of `.gnu.hash` for `n` names: its buckets, and the 64-bit
/// words of its Bloom filter.
fn gnu_hash_shape(n: usize) -> (usize, usize) {
    if n == 0 {
        return (1, 1);
    }
    (gnu_bucket_count(n), 1 << (bloom_shift(n) - 6))
}

/// The Bloom filter's second shift for `n` names, which is also the
/// log2 of its size in bits (`_bfd_elf_size_dynsym_hash_dynstr`).
fn bloom_shift(n: usize) -> u32 {
    let log2 = usize::BITS - (n - 1).leading_zeros(); // rounded up
    let shift = if log2 < 3 {
        5
    } else if (1 << (log2 - 2)) & n != 0 {
        log2 + 3
    } else {
        log2 + 2
    };
    shift.max(6)
}
// @end

impl Link<'_> {
    // @listing shared-address
    /// The address a global that a library defines has in the executable:
    /// its copy's, if it has one; else its PLT entry's, which the code
    /// calls (Chapter 24); else 0, as the dynamic linker fills it in.
    pub(crate) fn shared_address(&self, g: usize) -> Option<u64> {
        if let Some(c) = self.imports.copy(g) {
            return self.layout.made_address(Made::Copy(c));
        }
        // @hide
        if let Some(plt) = self.plt_address(g) {
            return Some(plt); // Chapter 24
        }
        // @show
        Some(0)
    }
    // @end

    // @listing plt-address
    /// The address of the PLT entry of `globals[g]`, if it has one: in
    /// `.plt.got` or in `.plt` (Chapter 24).
    pub(crate) fn plt_address(&self, g: usize) -> Option<u64> {
        if let Some(i) = self.imports.plt_got.iter().position(|&p| p == g) {
            let plt_got = self.layout.output_section(".plt.got")?;
            return Some(plt_got.addr + 8 * i as u64);
        }
        let i = self.imports.plt_entry(g)?;
        let plt = self.layout.output_section(".plt")?;
        Some(plt.addr + 16 * (i as u64 + 1))
    }
    // @end

    // @listing shared-symtab
    /// The `.symtab` entry of `globals[g]`, which a library defines: as in
    /// `.dynsym`, for a name a file mentions, or a copy's own name.
    pub(crate) fn shared_symtab_entry(
        &self,
        g: usize,
        header_of: &[Option<u32>],
    ) -> Option<Symbol> {
        let mentioned = g < self.symbols.regular;
        let owner =
            self.imports.copy(g).is_some_and(|c| self.imports.copies[c].owner == g);
        let mut symbol =
            (mentioned || owner).then(|| self.dynamic_symbol(g, header_of))?;
        // @hide
        if let Some((_, version)) = version_of(&self.symbols, g) {
            symbol.name = format!("{}@{version}", symbol.name); // Chapter 25
        }
        // @show
        Some(symbol)
    }

    /// A definition in a file of a name a library defines too takes the
    /// library's size and type if it has none of its own, as `_init`
    /// does from musl's `libc.so`.
    pub(crate) fn library_size(&self, g: usize, symbol: &mut Symbol) {
        let name = &self.symbols.globals[g].name;
        for l in &self.symbols.libraries {
            if let Some(s) = l.definitions().find(|s| &s.name == name) {
                if symbol.size == 0 {
                    symbol.size = s.size;
                }
                if symbol.kind == STT_NOTYPE {
                    symbol.kind = s.kind;
                }
                return;
            }
        }
    }
    // @end

    /// The hidden globals that GNU ld makes local in a dynamic link: those
    /// defined here and called through `R_X86_64_PLT32`, which it makes
    /// dynamic before it finds it must hide them (Chapter 25). The scan
    /// runs once; later calls return its answer.
    pub(crate) fn forced_local(&self) -> &HashSet<usize> {
        self.forced.get_or_init(|| self.find_forced_local())
    }

    fn find_forced_local(&self) -> HashSet<usize> {
        let mut out = HashSet::new();
        if self.symbols.libraries.is_empty() {
            return out;
        }
        let visibility = self.visibility_of_globals();
        for (file, object) in self.objects.iter().enumerate() {
            for s in &object.sections {
                for r in s.relocs.iter().filter(|r| r.kind == R_X86_64_PLT32) {
                    let Some(g) = self.symbols.bindings[file][r.symbol as usize]
                    else {
                        continue;
                    };
                    let defined = matches!(
                        self.symbols.globals[g].definition,
                        Definition::Strong(_) | Definition::Weak(_)
                    );
                    if defined && matches!(visibility[g], STV_HIDDEN | STV_INTERNAL) {
                        out.insert(g);
                    }
                }
            }
        }
        out
    }

    /// The `.symtab` entry of a name nothing defines but that `.dynsym`
    /// has, such as `__gmon_start__`: as the first file to refer to it
    /// does, weak if every reference is.
    pub(crate) fn undefined_symtab_entry(&self, g: usize) -> Option<Symbol> {
        let global = &self.symbols.globals[g];
        let (file, index) =
            self.symbols.bindings.iter().enumerate().find_map(|(f, b)| {
                b.iter().position(|&x| x == Some(g)).map(|i| (f, i))
            })?;
        let s = &self.objects[file].symbols[index];
        let bind = if global.strong_reference { STB_GLOBAL } else { STB_WEAK };
        Some(Symbol { value: 0, size: 0, shndx: SHN_UNDEF, bind, ..s.clone() })
    }

    // @listing header-indices
    /// The section header index each output section will have: the
    /// numbering `write_section_headers` gives them.
    pub(crate) fn header_indices(&self) -> Vec<Option<u32>> {
        let mut next = 1;
        let mut header_of = Vec::new();
        for out in &self.layout.sections {
            if out.size == 0 && !out.keep {
                header_of.push(None);
            } else {
                header_of.push(Some(next));
                next += 1;
            }
        }
        header_of
    }
    // @end

    // @listing dynamic-symbol
    /// The `.dynsym` entry of `globals[g]`: as in `.symtab`, except that
    /// what a library defines is undefined here, unless it was copied.
    pub(crate) fn dynamic_symbol(
        &self,
        g: usize,
        header_of: &[Option<u32>],
    ) -> Symbol {
        let global = &self.symbols.globals[g];
        if let Definition::Shared(at) = global.definition {
            let s = self.symbols.shared_symbol(at);
            let mut symbol =
                Symbol { value: 0, size: 0, shndx: SHN_UNDEF, ..s.clone() };
            // @hide
            if symbol.kind == STT_GNU_IFUNC {
                // glibc's strlen picks its code when it is loaded; to the
                // executable it is a function like any other (Chapter 25).
                symbol.kind = STT_FUNC;
            }
            // @show
            if let Some(c) = self.imports.copy(g) {
                let o = self.layout.made_output(Made::Copy(c));
                symbol.value = self.layout.made_address(Made::Copy(c)).unwrap_or(0);
                symbol.size = s.size;
                symbol.shndx = o.and_then(|o| header_of[o]).unwrap_or(SHN_ABS);
            } else {
                // Bound as the executable refers to it, whatever the
                // library's binding (musl's lseek is weak).
                let weak = !global.strong_reference;
                symbol.bind = if weak { STB_WEAK } else { STB_GLOBAL };
            }
            // @hide
            if self.imports.canonical.contains(&g) {
                // Its address, everywhere: its PLT entry (Chapter 24).
                symbol.value = self.plt_address(g).unwrap_or(0);
            }
            // @show
            symbol.visibility = STV_DEFAULT;
            return symbol;
        }
        let symbol = self.global_entry(g, header_of);
        symbol.unwrap_or_else(|| Symbol {
            name: global.name.clone(),
            value: 0,
            size: 0,
            bind: STB_WEAK,
            kind: STT_NOTYPE,
            visibility: STV_DEFAULT,
            shndx: SHN_UNDEF,
            extended: 0,
        })
    }
    // @end

    // @listing write-version-needs
    /// `.gnu.version_r`: for each library, the versions of it the
    /// executable needs, each with the index `.gnu.version` gives it.
    fn version_r_contents(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let needs = &self.imports.verneed;
        for (n, (library, versions)) in needs.iter().enumerate() {
            let file = self.symbols.libraries[*library].needed_name();
            let next =
                if n + 1 == needs.len() { 0 } else { 16 + 16 * versions.len() };
            out.extend(1u16.to_le_bytes()); // vn_version
            out.extend((versions.len() as u16).to_le_bytes());
            out.extend(self.imports.name_offset(file).to_le_bytes());
            out.extend(16u32.to_le_bytes()); // vn_aux: right after
            out.extend((next as u32).to_le_bytes());
            for (a, (name, index)) in versions.iter().enumerate() {
                let next: u32 = if a + 1 == versions.len() { 0 } else { 16 };
                out.extend(elf_hash(name).to_le_bytes());
                out.extend(0u16.to_le_bytes()); // vna_flags
                out.extend(index.to_le_bytes());
                out.extend(self.imports.name_offset(name).to_le_bytes());
                out.extend(next.to_le_bytes());
            }
        }
        out
    }
    // @end

    // @listing import-relocations
    /// The relocations in `.rela.dyn` for what the libraries define, as
    /// (offset, type, symbol, addend): a word to fill in
    /// (`R_X86_64_64`), a GOT entry (`R_X86_64_GLOB_DAT`), and each copy
    /// (`R_X86_64_COPY`).
    pub fn import_relocations(&self) -> Vec<(u64, u32, u32, i64)> {
        let mut relocations = Vec::new();
        for (file, object) in self.objects.iter().enumerate() {
            for (index, s) in object.sections.iter().enumerate() {
                let Some(addr) = self.layout.input_address(file, index) else {
                    continue;
                };
                for r in s.relocs.iter().filter(|r| r.kind == R_X86_64_64) {
                    let g = self.symbols.bindings[file][r.symbol as usize];
                    if let Some(index) = g.and_then(|g| self.imports.word_symbol(g)) {
                        let at = addr + r.offset;
                        relocations.push((at, R_X86_64_64, index as u32, r.addend));
                    }
                }
            }
        }
        let got = self.layout.output_section(".got");
        for (i, &target) in self.got.entries.iter().enumerate() {
            let Target::Global(g) = target else { continue };
            if let Some(index) = self.imports.dynsym_index(g)
                && self.imports.copy(g).is_none()
                && let Some(got) = got
            {
                let at = got.addr + 8 * i as u64;
                relocations.push((at, R_X86_64_GLOB_DAT, index as u32, 0));
            }
        }
        // GNU ld sorts them by symbol, then place, the copies apart: they
        // come last, in the order of the copies.
        relocations.sort_by_key(|&(at, _, symbol, _)| (symbol, at));
        for (c, copy) in self.imports.copies.iter().enumerate() {
            let at = self.layout.made_address(Made::Copy(c)).unwrap_or(0);
            let index = self.imports.dynsym_index(copy.owner).unwrap_or(0);
            relocations.push((at, R_X86_64_COPY, index as u32, 0));
        }
        relocations
    }
    // @end

    // @listing write-imports
    /// Writes the dynamic linking information of an executable that uses
    /// shared libraries.
    pub(crate) fn write_imports(&self, image: &mut [u8]) {
        let header_of = self.header_indices();
        let at = |name: &str| self.layout.output_section(name);
        let mut put = |name: &str, bytes: &[u8]| {
            if let Some(s) = at(name) {
                let start = s.offset as usize;
                image[start..start + bytes.len()].copy_from_slice(bytes);
            }
        };
        let names: Vec<&str> = std::iter::once("")
            .chain(
                self.imports
                    .dynsyms
                    .iter()
                    .map(|&g| self.symbols.globals[g].name.as_str()),
            )
            .collect();
        put(".interp", &[self.options.interpreter_name().as_bytes(), &[0]].concat());
        put(".dynstr", &self.imports.dynstr);
        let mut dynsym = vec![0; SYM_SIZE as usize];
        for &g in &self.imports.dynsyms {
            let symbol = self.dynamic_symbol(g, &header_of);
            dynsym.extend(symbol.to_bytes(self.imports.name_offset(&symbol.name)));
        }
        put(".dynsym", &dynsym);
        put(".hash", &sysv_hash_table(&names, &self.imports.walked));
        // @hide
        let versym: Vec<u8> =
            self.imports.versym.iter().flat_map(|v| v.to_le_bytes()).collect();
        put(".gnu.version", &versym); // Chapter 25
        put(".gnu.version_r", &self.version_r_contents());
        // @show
        put(".gnu.hash", &gnu_hash_table(&names, self.imports.hashed));
        // .rela.dyn: the relative relocations by address, then the others
        // by symbol, as GNU ld sorts them.
        let relatives = if self.options.pie { self.relatives() } else { Vec::new() };
        let mut rela = Vec::new();
        for &(offset, value) in &relatives {
            rela.extend(offset.to_le_bytes());
            rela.extend((R_X86_64_RELATIVE as u64).to_le_bytes());
            rela.extend(value.to_le_bytes());
        }
        let nones = crate::dynamic::count_nones(&self.symbols, &self.got);
        rela.resize(rela.len() + RELA_SIZE as usize * nones, 0);
        for (offset, kind, symbol, addend) in self.import_relocations() {
            rela.extend(offset.to_le_bytes());
            rela.extend((u64::from(symbol) << 32 | u64::from(kind)).to_le_bytes());
            rela.extend(addend.to_le_bytes());
        }
        let relocations = rela.len() / RELA_SIZE as usize;
        put(".rela.dyn", &rela);
        let dynamic = at(".dynamic").expect("made by add_dynamic_sections");
        let tags = import_tags(
            &self.layout,
            &self.symbols,
            relocations,
            relatives.len(),
            self.options.pie,
        );
        let mut entries = Vec::new();
        let mut needed = self.imports.needed.iter();
        for tag in tags {
            let value = match tag {
                DT_NEEDED => {
                    let name = needed.next().expect("one per library");
                    u64::from(self.imports.name_offset(name))
                }
                tag => self.dynamic_entry(tag, relatives.len()),
            };
            entries.extend(tag.to_le_bytes());
            entries.extend(value.to_le_bytes());
        }
        put(".dynamic", &entries);
        // @hide
        self.write_plt(image, dynamic.addr); // Chapter 24
        // @show
    }
    // @end
}

// @listing hash-tables
/// `.hash` for the dynamic symbols called `names` (the first being the
/// null symbol): the buckets, each the last symbol added whose hash falls
/// in it, and the chains, each symbol's link to the one added before it
/// there.
/// GNU ld adds the symbols in the order `walked` gives, its walk over its
/// hash table, not in `.dynsym`'s order.
fn sysv_hash_table(names: &[&str], walked: &[usize]) -> Vec<u8> {
    let buckets = bucket_count(names.len() - 1);
    let mut bucket = vec![0u32; buckets];
    let mut chain = vec![0u32; names.len()];
    for &i in walked {
        let name = names[i];
        let b = elf_hash(name) as usize % buckets;
        chain[i] = bucket[b];
        bucket[b] = i as u32;
    }
    let mut words = vec![buckets as u32, names.len() as u32];
    words.extend(bucket);
    words.extend(chain);
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// `.gnu.hash` for the dynamic symbols `names`, of which the last
/// `hashed` are sorted by bucket: a Bloom filter that rules most names
/// out at once, the first symbol of each bucket, and each hashed symbol's
/// hash, with bit 0 set on the last of a bucket.
fn gnu_hash_table(names: &[&str], hashed: usize) -> Vec<u8> {
    let first = (names.len() - hashed) as u32;
    let mut out = Vec::new();
    let word = |out: &mut Vec<u8>, w: u32| out.extend(w.to_le_bytes());
    if hashed == 0 {
        for w in [1, first, 1, 0] {
            word(&mut out, w);
        }
        out.extend([0; 12]); // an empty filter word and bucket
        return out;
    }
    let (buckets, words) = gnu_hash_shape(hashed);
    let shift = bloom_shift(hashed);
    let hashes: Vec<u32> =
        names[first as usize..].iter().map(|n| gnu_hash(n)).collect();
    let mut bloom = vec![0u64; words];
    for &h in &hashes {
        let w = (h as usize >> 6) & (words - 1);
        bloom[w] |= 1 << (h % 64) | 1 << ((h >> shift) % 64);
    }
    let mut bucket = vec![0u32; buckets];
    let mut chain = Vec::new();
    for (i, &h) in hashes.iter().enumerate() {
        let b = h as usize % buckets;
        if bucket[b] == 0 {
            bucket[b] = first + i as u32;
        }
        let last = hashes.get(i + 1).is_none_or(|&n| n as usize % buckets != b);
        chain.push(h & !1 | u32::from(last));
    }
    for w in [buckets as u32, first, words as u32, shift] {
        word(&mut out, w);
    }
    for b in bloom {
        out.extend(b.to_le_bytes());
    }
    for w in bucket.into_iter().chain(chain) {
        word(&mut out, w);
    }
    out
}
// @end
