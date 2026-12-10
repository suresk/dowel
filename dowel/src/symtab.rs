//! The executable's own symbol table, `.symtab`, and its string table,
//! `.strtab`, written as GNU ld writes them: the same symbols, in the same
//! order, with the same names shared between them.

use crate::archive::member_of;
use crate::elf::*;
use crate::layout::Piece;
use crate::link::Link;
use crate::object::Symbol;
use crate::resolve::{Definition, LinkerSymbol, SymbolRef};
use crate::startup::script_visibility;
use std::collections::HashMap;

// @listing string-table
/// A string table under construction: the strings in the order they were
/// added, each once.
#[derive(Debug, Default)]
pub struct StringTable {
    strings: Vec<String>,
    ids: HashMap<String, usize>,
}

impl StringTable {
    /// Adds `s` if it isn't there yet, and returns its id, which `finish`
    /// turns into an offset.
    pub fn add(&mut self, s: &str) -> usize {
        if let Some(&id) = self.ids.get(s) {
            return id;
        }
        self.strings.push(s.to_string());
        self.ids.insert(s.to_string(), self.strings.len() - 1);
        self.strings.len() - 1
    }
    // @end

    // @listing string-table-finish
    /// The table's bytes, and the offset of each string by id. As in GNU ld
    /// (`_bfd_elf_strtab_finalize`), a string that is the tail of another,
    /// such as "_start" of "__bss_start", is not stored again: its offset
    /// points into the longer string. The rest are stored in the order they
    /// were added, after the empty string at offset 0.
    pub fn finish(&self) -> (Vec<u8>, Vec<u32>) {
        // Sorting by the reversed strings puts each tail just before the
        // strings it ends: "_start" < "__bss_start" read from the end.
        let mut sorted: Vec<usize> = (0..self.strings.len()).collect();
        let reversed = |i: usize| self.strings[i].bytes().rev().collect::<Vec<u8>>();
        sorted.sort_by_key(|&i| reversed(i));
        let mut tail_of = vec![None; self.strings.len()];
        let mut longer = sorted.last().copied();
        for &i in sorted.iter().rev().skip(1) {
            let e = longer.expect("set before the loop");
            let (long, short) = (&self.strings[e], &self.strings[i]);
            if long.len() > short.len() && long.ends_with(short.as_str()) {
                tail_of[i] = Some(e);
            } else {
                longer = Some(i);
            }
        }
        let mut bytes = vec![0u8];
        let mut offsets = vec![0u32; self.strings.len()];
        for (i, s) in self.strings.iter().enumerate() {
            if tail_of[i].is_none() && !s.is_empty() {
                offsets[i] = bytes.len() as u32;
                bytes.extend_from_slice(s.as_bytes());
                bytes.push(0);
            }
        }
        for (i, s) in self.strings.iter().enumerate() {
            if let Some(e) = tail_of[i] {
                let skip = self.strings[e].len() - s.len();
                offsets[i] = offsets[e] + skip as u32;
            }
        }
        (bytes, offsets)
    }
    // @end
}

// @listing bfd-hash
/// The hash GNU ld's symbol table uses for a name (`bfd_hash_hash` in
/// binutils' `bfd/hash.c`).
pub fn bfd_hash(name: &str) -> u64 {
    let mut hash: u64 = 0;
    for c in name.bytes().map(u64::from) {
        hash = hash.wrapping_add(c + (c << 17));
        hash ^= hash >> 2;
    }
    let len = name.len() as u64;
    hash = hash.wrapping_add(len + (len << 17));
    hash ^ (hash >> 2)
}
// @end

// @listing hash-order
/// The order in which GNU ld writes global symbols: the order of a walk
/// over its hash table, bucket by bucket, where each bucket lists the
/// names put in it last first. `names` are in the order they were added
/// to the table, the order the link line mentions them.
pub fn hash_order(names: &[&str]) -> Vec<usize> {
    let hashes: Vec<u64> = names.iter().map(|n| bfd_hash(n)).collect();
    // binutils' table starts with 4051 buckets (`bfd_hash_table_init`).
    let mut size = 4051;
    let mut table: Vec<Vec<usize>> = vec![Vec::new(); size as usize];
    // ld adds one name more than the globals, after them all; it is never
    // written, but it counts towards growing the table.
    let extra = names.len();
    let hash = |i: usize| hashes.get(i).copied().unwrap_or(0);
    for (count, i) in (0..=names.len()).enumerate() {
        table[(hash(i) % size) as usize].insert(0, i); // at the head
        if count as u64 + 1 > size * 3 / 4 {
            (table, size) = grow(table, size, &hash);
        }
    }
    table.into_iter().flatten().filter(|&i| i != extra).collect()
}

/// The table, grown as `bfd_hash_insert` grows it when it is more than
/// three-quarters full: to the next prime in binutils' list, moving each
/// old bucket's entries in turn, a run of entries with the same hash at a
/// time, to the head of its new bucket.
fn grow(
    table: Vec<Vec<usize>>,
    size: u64,
    hash: &dyn Fn(usize) -> u64,
) -> (Vec<Vec<usize>>, u64) {
    const PRIMES: [u64; 12] = [
        4093, 8191, 16381, 32749, 65521, 131071, 262139, 524287, 1048573, 2097143,
        4194301, 8388593,
    ];
    let Some(&new_size) = PRIMES.iter().find(|&&p| p > size) else {
        return (table, size);
    };
    let mut grown: Vec<Vec<usize>> = vec![Vec::new(); new_size as usize];
    for bucket in table {
        let mut rest = &bucket[..];
        while let Some(&head) = rest.first() {
            let run = rest.iter().take_while(|&&i| hash(i) == hash(head)).count();
            let new = &mut grown[(hash(head) % new_size) as usize];
            new.splice(0..0, rest[..run].iter().copied());
            rest = &rest[run..];
        }
    }
    (grown, new_size)
}
// @end

// @listing local-label
/// Whether `name` is an assembler's local label, such as `.LC0`, which GNU
/// ld leaves out when it is in a mergeable section (Chapter 11).
fn is_local_label(name: &str) -> bool {
    name.starts_with(".L")
}
// @end

impl Link<'_> {
    // @listing symbol-table
    /// The executable's symbol table, as GNU ld writes it: the null symbol;
    /// then each input file's local symbols, behind a `STT_FILE` symbol
    /// naming the file; then the locals the linker defines, behind an
    /// unnamed `STT_FILE`; then the globals, in ld's hash-table order.
    /// `header_of[o]` is the section header index of output section `o`.
    pub fn symbol_table(&self, header_of: &[Option<u32>]) -> Vec<Symbol> {
        let mut table = vec![null_symbol()];
        for file in self.file_order() {
            self.file_locals(file, header_of, &mut table);
        }
        let linker_locals = self.linker_locals(header_of);
        if !linker_locals.is_empty() {
            // The unnamed STT_FILE ends the last file's locals, if any file
            // had a STT_FILE.
            if table.iter().any(|s| s.kind == STT_FILE) {
                table.push(file_symbol(""));
            }
            table.extend(linker_locals);
        }
        let names: Vec<&str> =
            self.symbols.globals.iter().map(|g| g.name.as_str()).collect();
        let visibility = self.visibilities();
        // @hide
        // A shared library's names are in ld's table too (Chapter 22).
        let walk = self.symbols.walk();
        let hash_order = |_: &[&str]| walk.clone();
        // @show
        // @hide
        let forced_local = self.forced_local(); // Chapter 25
        let hash_order = |names: &[&str]| {
            hash_order(names).into_iter().filter(|g| !forced_local.contains(g))
        };
        // @show
        for g in hash_order(&names) {
            if let Some(mut symbol) = self.global_symbol(g, header_of) {
                symbol.visibility = visibility[g];
                table.push(symbol);
            }
        }
        table
    }
    // @end

    // @listing file-order
    /// The input files in the order GNU ld writes their local symbols: the
    /// order in which their contents first appear in the output, section by
    /// section. A file that contributes nothing with contents to the output
    /// (only `.bss`, say, or nothing at all) has its locals left out.
    fn file_order(&self) -> Vec<usize> {
        let mut order = Vec::new();
        // @hide
        if self.layout.output_section(".dynamic").is_some()
            && !self.objects.is_empty()
        {
            // ld makes the dynamic linking sections, which come first, as
            // sections of the first input file (Chapter 21).
            order.push(0);
        }
        // @show
        let with_contents =
            self.layout.sections.iter().filter(|s| s.kind != SHT_NOBITS);
        for out in with_contents.filter(|s| s.size > 0) {
            for &(piece, _) in &out.pieces {
                if let Piece::Input { file, .. } = piece
                    && !order.contains(&file)
                {
                    order.push(file);
                }
            }
        }
        // @hide
        for (file, _) in self.comments() {
            if !order.contains(&file) {
                order.push(file); // .comment comes after the loaded sections
            }
        }
        // @show
        order
    }
    // @end

    // @listing file-locals
    /// Adds the local symbols of input `file` that ld keeps: not section
    /// symbols, not undefined ones, not those in sections that were
    /// dropped, and not local labels in mergeable sections. If the file
    /// has no `STT_FILE` symbol of its own, ld makes one from its name.
    fn file_locals(
        &self,
        file: usize,
        header_of: &[Option<u32>],
        out: &mut Vec<Symbol>,
    ) {
        let object = &self.objects[file];
        let mut named = false;
        for (index, s) in object.symbols.iter().enumerate().take(object.first_global)
        {
            if s.is_undefined() || s.kind == STT_SECTION {
                continue;
            }
            let mut symbol = s.clone();
            if let Some(i) = s.section() {
                let Some(o) = self.layout.output_of(file, i) else { continue };
                let merges = object.sections[i].flags & SHF_MERGE != 0;
                if merges && is_local_label(&s.name) {
                    continue;
                }
                symbol.shndx = header_of[o].unwrap_or(SHN_ABS);
                // @hide
                if header_of[o].is_none()
                    && self.layout.sections[o].flags & SHF_ALLOC != 0
                {
                    continue; // in a section dropped for being empty (Chapter 25)
                }
                // @show
                let at = SymbolRef { file, index };
                symbol.value = self.defined_address(at).expect("its section is kept");
                // @hide
                self.tls_relative(&mut symbol); // Chapter 16
                // @show
            }
            if s.kind == STT_FILE {
                named = true;
            } else if !named {
                let name = &object.name;
                // @hide
                let name = member_of(name); // an archive member's own name
                // @show
                out.push(file_symbol(name));
                named = true;
            }
            out.push(symbol);
        }
    }
    // @end

    // @listing linker-locals
    /// The local symbols the linker defines: `_GLOBAL_OFFSET_TABLE_`, if
    /// an input refers to it and there is a GOT, which GNU ld makes local
    /// to the executable.
    fn linker_locals(&self, header_of: &[Option<u32>]) -> Vec<Symbol> {
        let mut locals = Vec::new();
        for (g, global) in self.symbols.globals.iter().enumerate() {
            let got = self.layout.index_of(".got").expect("added by new");
            // @hide
            let got = self.layout.index_of(".got.plt").unwrap_or(got); // Chapter 12
            // @show
            if let Definition::Linker(LinkerSymbol::GlobalOffsetTable) =
                global.definition
                && self.layout.sections[got].size > 0
            {
                locals.push(Symbol {
                    name: global.name.clone(),
                    value: self.global_address(g).expect("the GOT has one"),
                    kind: STT_OBJECT,
                    shndx: header_of[got].unwrap_or(SHN_ABS),
                    ..null_symbol()
                });
            }
        }
        // @hide
        if let Some(o) = self.layout.index_of(".dynamic") {
            // _DYNAMIC, local too (Chapter 21).
            locals.push(Symbol {
                name: "_DYNAMIC".into(),
                value: self.layout.sections[o].addr,
                kind: STT_OBJECT,
                shndx: header_of[o].unwrap_or(SHN_ABS),
                ..null_symbol()
            });
        }
        locals.extend(self.script_symbols(header_of, true));
        for g in self.forced_local() {
            if let Some(mut symbol) = self.global_symbol(g, header_of) {
                symbol.bind = STB_LOCAL; // Chapter 25
                symbol.visibility = STV_DEFAULT;
                locals.push(symbol);
            }
        }
        let walk = self.hash_positions();
        locals.sort_by_key(|s| walk[s.name.as_str()]);
        // @show
        locals
    }
    // @end

    // @listing script-symbols
    /// The symbols from GNU ld's script that the link defines, as ld writes
    /// them: the hidden ones if `hidden`, as locals, or else the others.
    fn script_symbols(&self, header_of: &[Option<u32>], hidden: bool) -> Vec<Symbol> {
        let mut out = Vec::new();
        for global in &self.symbols.globals {
            let Definition::Linker(LinkerSymbol::Script(s)) = global.definition
            else {
                continue;
            };
            let visibility = script_visibility(s);
            if (visibility == STV_HIDDEN) != hidden {
                continue;
            }
            let (value, section) = self.layout.script_symbol(s, &global.name);
            out.push(Symbol {
                name: global.name.clone(),
                value,
                bind: if hidden { STB_LOCAL } else { STB_GLOBAL },
                visibility: if hidden { STV_DEFAULT } else { visibility },
                shndx: section.and_then(|o| header_of[o]).unwrap_or(SHN_ABS),
                ..null_symbol()
            });
        }
        out
    }

    /// Each global's position in GNU ld's walk of its hash table.
    fn hash_positions(&self) -> HashMap<&str, usize> {
        let names: Vec<&str> =
            self.symbols.globals.iter().map(|g| g.name.as_str()).collect();
        let order = hash_order(&names).into_iter().enumerate();
        // @hide
        // With a shared library's names in ld's table too (Chapter 22).
        let walk = self.symbols.walk();
        let order = order.filter_map(|(at, _)| walk.get(at).map(|&g| (at, g)));
        // @show
        order.map(|(position, g)| (names[g], position)).collect()
    }
    // @end

    /// `global_symbol`, for `.dynsym` (Chapter 23).
    pub(crate) fn global_entry(
        &self,
        g: usize,
        header_of: &[Option<u32>],
    ) -> Option<Symbol> {
        self.global_symbol(g, header_of)
    }

    // @listing global-symbol
    /// The symbol table entry for `globals[g]`, or `None` if ld leaves it
    /// out: an undefined weak symbol, or one the linker defines locally.
    fn global_symbol(&self, g: usize, header_of: &[Option<u32>]) -> Option<Symbol> {
        let global = &self.symbols.globals[g];
        let (first, output) = match global.definition {
            Definition::Strong(s) | Definition::Weak(s) => {
                let i = self.objects[s.file].symbols[s.index].section();
                (s, i.and_then(|i| self.layout.output_of(s.file, i)))
            }
            Definition::Common { first, .. } => (first, self.layout.common_output(g)),
            // @hide
            Definition::Linker(LinkerSymbol::Script(_)) => {
                let name = &global.name; // Chapter 15
                let mut ours = self.script_symbols(header_of, false).into_iter();
                return ours.find(|s| &s.name == name);
            }
            Definition::Shared(_) => return self.shared_symtab_entry(g, header_of),
            Definition::Undefined if self.imports.dynsym_index(g).is_some() => {
                return self.undefined_symtab_entry(g); // Chapter 25
            }
            // @show
            Definition::Undefined | Definition::Linker(_) => return None,
        };
        let defined = &self.objects[first.file].symbols[first.index];
        let mut symbol = defined.clone();
        symbol.value = self.global_address(g)?;
        // @hide
        self.tls_relative(&mut symbol); // Chapter 16
        // @show
        if let Definition::Common { size, .. } = global.definition {
            (symbol.size, symbol.kind, symbol.bind) = (size, STT_OBJECT, STB_GLOBAL);
        }
        if let Some(o) = output {
            symbol.shndx = header_of[o].unwrap_or(SHN_ABS);
            // @hide
            // In a section ld dropped for being empty: the one before it
            // (`_bfd_fix_excluded_sec_syms`), as for `__TMC_END__` (Chapter 25).
            let before = (0..o).rev().find_map(|o| header_of[o]);
            if header_of[o].is_none()
                && self.layout.sections[o].flags & SHF_ALLOC != 0
            {
                symbol.shndx = before.unwrap_or(SHN_ABS);
            }
            // @show
        }
        // @hide
        self.library_size(g, &mut symbol); // Chapter 23
        // @show
        Some(symbol)
    }

    /// The visibility of each global: the most restrictive any input gives
    /// it, where `STV_INTERNAL` (1) is more restrictive than `STV_HIDDEN`
    /// (2), which is more restrictive than `STV_PROTECTED` (3).
    fn visibilities(&self) -> Vec<u8> {
        let mut visibility = vec![STV_DEFAULT; self.symbols.globals.len()];
        // @hide
        for (g, global) in self.symbols.globals.iter().enumerate() {
            if let Definition::Linker(LinkerSymbol::Script(s)) = global.definition {
                visibility[g] = script_visibility(s); // Chapter 15
            }
        }
        // @show
        for (file, bindings) in self.symbols.bindings.iter().enumerate() {
            for (index, g) in bindings.iter().enumerate() {
                let Some(g) = *g else { continue };
                let v = self.objects[file].symbols[index].visibility;
                if v != STV_DEFAULT
                    && (visibility[g] == STV_DEFAULT || v < visibility[g])
                {
                    visibility[g] = v;
                }
            }
        }
        visibility
    }
    // @end

    /// `visibilities`, for Chapter 25's `forced_local`.
    pub(crate) fn visibility_of_globals(&self) -> Vec<u8> {
        self.visibilities()
    }
}

// @listing symbol-helpers
/// Symbol 0 of every symbol table, all zeros.
fn null_symbol() -> Symbol {
    Symbol {
        name: String::new(),
        value: 0,
        size: 0,
        bind: STB_LOCAL,
        kind: STT_NOTYPE,
        visibility: STV_DEFAULT,
        shndx: SHN_UNDEF,
        extended: 0,
    }
}

/// A `STT_FILE` symbol, which says which file the locals after it came from.
fn file_symbol(name: &str) -> Symbol {
    Symbol { name: name.to_string(), kind: STT_FILE, shndx: SHN_ABS, ..null_symbol() }
}
// @end
