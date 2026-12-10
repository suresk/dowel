//! The global offset table (GOT): a table of addresses that code reads a
//! symbol's address from, and the relaxations that let a static link skip
//! it.

use crate::layout::is_kept;
use crate::object::{Object, Rela};
use crate::resolve::{Definition, LinkerSymbol, SymbolRef, Symbols};
use crate::x86_64::*;
use std::collections::HashMap;

// @listing target
/// What a GOT entry holds the address of: a global, or a local symbol of one
/// file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Global(usize),
    Local(SymbolRef),
}

impl Target {
    /// The target of symbol `index` of input `file`.
    pub fn of(symbols: &Symbols, file: usize, index: usize) -> Target {
        match symbols.bindings[file][index] {
            Some(g) => Target::Global(g),
            None => Target::Local(SymbolRef { file, index }),
        }
    }
}
// @end

// @listing relaxation
/// An instruction that reads an address from the GOT, which the linker may
/// rewrite to use the address directly, as the x86-64 psABI allows for
/// `GOTPCRELX` and `REX_GOTPCRELX` ("Optimize GOTPCRELX Relocations").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relaxation {
    /// `mov foo@GOTPCREL(%rip), %reg` becomes `mov $foo, %reg`, or
    /// `lea foo(%rip), %reg` if the address doesn't fit in 32 bits.
    Mov,
    /// `call *foo@GOTPCREL(%rip)` becomes `addr32 call foo`.
    Call,
    /// `jmp *foo@GOTPCREL(%rip)` becomes `jmp foo; nop`.
    Jump,
}
// @end

// @listing relaxation-of
/// The relaxation the instruction around relocation `r` in `code` allows,
/// judged from its opcode and ModRM bytes, which sit just before the field,
/// and for `REX_GOTPCRELX`, the REX prefix before them. Only a load of the
/// entry itself, with the addend -4 that makes the field RIP-relative to
/// the next instruction, can be relaxed: `foo@GOTPCREL+4(%rip)` reads the
/// word after foo's entry, which isn't foo's address.
pub fn relaxation_of(r: &Rela, code: &[u8]) -> Option<Relaxation> {
    if r.addend != -4 {
        return None;
    }
    let at = usize::try_from(r.offset).ok()?;
    let [opcode, modrm] = *code.get(at.checked_sub(2)?..at)? else { return None };
    match r.kind {
        R_X86_64_GOTPCRELX => match (opcode, modrm) {
            (0x8b, m) if m & 0xc7 == 0x05 => Some(Relaxation::Mov), // RIP-relative
            (0xff, 0x15) => Some(Relaxation::Call),
            (0xff, 0x25) => Some(Relaxation::Jump),
            _ => None,
        },
        R_X86_64_REX_GOTPCRELX => {
            let rex = *code.get(at.checked_sub(3)?)?;
            let is_mov = opcode == 0x8b && modrm & 0xc7 == 0x05;
            (is_mov && rex & 0xf0 == 0x40).then_some(Relaxation::Mov)
        }
        _ => None, // plain GOTPCREL promises nothing about the instruction
    }
}
// @end

// @listing has-address
/// Whether `target` will have an address in the executable that a PC-
/// relative instruction can reach: anything defined in a section or
/// COMMON. Not an absolute symbol, whose value may be anywhere, and not an
/// undefined weak one, whose address is 0.
pub fn has_address(objects: &[Object], symbols: &Symbols, target: Target) -> bool {
    let in_section =
        |s: SymbolRef| objects[s.file].symbols[s.index].section().is_some();
    match target {
        Target::Local(s) => in_section(s),
        Target::Global(g) => match symbols.globals[g].definition {
            Definition::Strong(s) | Definition::Weak(s) => in_section(s),
            Definition::Common { .. } => true,
            // @hide
            Definition::Linker(LinkerSymbol::Script(_)) => true, // Chapter 15
            Definition::Linker(LinkerSymbol::Dynamic) => true,   // Chapter 21
            Definition::Shared(_) => false, // found when it runs (Chapter 22)
            // @show
            Definition::Undefined | Definition::Linker(_) => false,
        },
    }
}
// @end

// @listing is-dynamic
/// Whether `target` is `_DYNAMIC`, which GNU ld never relaxes a GOT load of
/// in a PIE, though it has an address: musl's `__init_tls` reads it from
/// the GOT, relocated by `R_X86_64_RELATIVE` (Chapter 21).
pub fn is_dynamic(symbols: &Symbols, target: Target) -> bool {
    let Target::Global(g) = target else { return false };
    symbols.globals[g].definition == Definition::Linker(LinkerSymbol::Dynamic)
}
// @end

// @listing undefined-weak
/// Whether `target` is a global nothing defines, which in a link that
/// succeeded means it is only weakly referred to, and its address is 0.
/// GNU ld relaxes a GOTPCRELX `mov` of one to `mov $0, %reg` (Chapter 17),
/// but leaves a call or a jump through the GOT alone.
pub fn is_undefined_weak(symbols: &Symbols, target: Target) -> bool {
    let Target::Global(g) = target else { return false };
    symbols.globals[g].definition == Definition::Undefined
}
// @end

// @listing got
/// The GOT's entries, in the order they were needed.
#[derive(Debug, Default)]
pub struct Got {
    pub entries: Vec<Target>,
    slots: HashMap<Target, usize>,
}

impl Got {
    /// The entries the kept sections of `objects` need: one per target of a
    /// GOT relocation that can't be relaxed away.
    pub fn scan(
        objects: &[Object],
        symbols: &Symbols,
        // @hide
        pie: bool,
        // @show
    ) -> Got {
        let mut got = Got::default();
        for (file, object) in objects.iter().enumerate() {
            for (index, s) in object.sections.iter().enumerate() {
                if !is_kept(s) {
                    continue;
                }
                // @hide
                if symbols.is_discarded(file, index) {
                    continue; // a duplicate COMDAT group's (Chapter 12)
                }
                // @show
                for r in &s.relocs {
                    if !matches!(
                        r.kind,
                        R_X86_64_GOTPCREL
                            | R_X86_64_GOTPCRELX
                            | R_X86_64_REX_GOTPCRELX
                    ) {
                        continue;
                    }
                    let target = Target::of(symbols, file, r.symbol as usize);
                    let relaxed = relaxation_of(r, object.data(index)).is_some()
                        && has_address(objects, symbols, target);
                    // @hide
                    let relaxed = relaxed && !is_dynamic(symbols, target);
                    // @show
                    // @hide
                    let mov =
                        relaxation_of(r, object.data(index)) == Some(Relaxation::Mov);
                    let relaxed =
                        relaxed || mov && is_undefined_weak(symbols, target) && !pie;
                    // Unless a library may define it when the program runs, as
                    // glibc's crti.o's __gmon_start__ (Chapter 25).
                    let dynamic = !symbols.libraries.is_empty();
                    let relaxed = relaxed
                        && !(mov && is_undefined_weak(symbols, target) && dynamic);
                    // @show
                    if !relaxed && !got.slots.contains_key(&target) {
                        got.slots.insert(target, got.entries.len());
                        got.entries.push(target);
                    }
                }
            }
        }
        // @hide
        got.in_walk_order(symbols); // Chapter 25
        // @show
        got
    }
    // @end

    // @hide
    /// Puts the entries in GNU ld's order: the locals' first, as the files
    /// need them, then the globals' in the order of its hash table walk,
    /// which is how `elf_x86_size_dynamic_sections` gives them out.
    fn in_walk_order(&mut self, symbols: &Symbols) {
        let walk = symbols.walk();
        let mut place = vec![usize::MAX; symbols.globals.len()];
        for (i, &g) in walk.iter().enumerate() {
            place[g] = place[g].min(i);
        }
        self.entries.sort_by_key(|t| match t {
            Target::Local(_) => (0, 0),
            Target::Global(g) => (1, place[*g]),
        });
        for (i, t) in self.entries.iter().enumerate() {
            self.slots.insert(*t, i);
        }
    }
    // @show

    // @listing slot
    /// The offset in the GOT of `target`'s entry.
    pub fn offset(&self, target: Target) -> Option<u64> {
        self.slots.get(&target).map(|&i| 8 * i as u64)
    }

    /// The size of the GOT in bytes.
    pub fn size(&self) -> u64 {
        8 * self.entries.len() as u64
    }
    // @end
}
