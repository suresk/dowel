//! Thread-local storage: the TLS segment, where each thread's copy of a
//! thread-local variable is relative to the thread pointer, and the
//! relaxations that turn the code sequences of the other TLS models into
//! local exec, the only model a statically linked executable needs.

use crate::elf::*;
use crate::layout::{Layout, OutputSection};
use crate::link::Link;
use crate::object::{Object, Rela, Symbol};
use crate::relocate::{Field, Place, RelocError, apply};
pub use crate::startup::{is_tls_bss, memory_size};
use crate::write::align_up;
use crate::x86_64::*;

// @listing tls-segment
/// The TLS template: `.tdata`, the initial values, followed by `.tbss`,
/// zeros. `PT_TLS` describes it, and the C library copies it into a block
/// for each thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlsSegment {
    pub addr: u64,
    pub offset: u64,
    /// The bytes in the file: `.tdata`.
    pub filesz: u64,
    /// The whole block: `.tdata` and `.tbss`.
    pub memsz: u64,
    pub align: u64,
}

impl TlsSegment {
    /// The thread pointer's distance from the start of the block. In the
    /// x86-64 layout (variant II), the block ends at the thread pointer,
    /// rounded up to the block's alignment, so every variable is at a
    /// negative offset from `%fs:0`.
    pub fn size(&self) -> u64 {
        align_up(self.memsz, self.align)
    }

    /// The offset from the thread pointer of the variable at template
    /// address `addr`: what `R_X86_64_TPOFF32` writes.
    pub fn tpoff(&self, addr: u64) -> i128 {
        i128::from(addr) - i128::from(self.addr + self.size())
    }
}

impl Layout {
    /// The TLS template, if any output section is thread-local.
    pub fn tls_segment(&self) -> Option<TlsSegment> {
        let tls = |s: &&OutputSection| s.flags & SHF_TLS != 0 && s.size > 0;
        let first = self.sections.iter().find(tls)?;
        let last = self.sections.iter().rfind(tls)?;
        let in_file = self.sections.iter().filter(tls).filter(|s| !is_tls_bss(s));
        Some(TlsSegment {
            addr: first.addr,
            offset: first.offset,
            filesz: in_file
                .map(|s| s.offset + s.size - first.offset)
                .max()
                .unwrap_or(0),
            memsz: last.addr + last.size - first.addr,
            align: self.sections.iter().filter(tls).map(|s| s.align).max()?,
        })
    }

    /// Gives the first thread-local output section the strictest alignment
    /// of any, as GNU ld does (`_bfd_elf_tls_setup`), so that the block
    /// starts on that alignment.
    pub(crate) fn align_tls(&mut self) {
        let tls = |s: &OutputSection| s.flags & SHF_TLS != 0 && s.size > 0;
        let align = self.sections.iter().filter(|s| tls(s)).map(|s| s.align).max();
        if let (Some(align), Some(first)) =
            (align, self.sections.iter_mut().find(|s| tls(s)))
        {
            first.align = align;
        }
    }

    /// Adds `PT_TLS` for the template, if there is one.
    pub(crate) fn add_tls_segment(&mut self) {
        let Some(tls) = self.tls_segment() else { return };
        self.segments.push(crate::object::Segment {
            kind: PT_TLS,
            flags: PF_R,
            offset: tls.offset,
            vaddr: tls.addr,
            filesz: tls.filesz,
            memsz: tls.memsz,
            align: tls.align,
        });
    }
}
// @end

// @listing tls-relaxation
/// A code sequence for thread-local storage that the linker rewrites into
/// local exec, as the psABI's "TLS Linker Optimizations" (and Ulrich
/// Drepper's "ELF Handling For Thread-Local Storage") allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsRelaxation {
    /// General dynamic, 16 bytes: `data16 lea x@tlsgd(%rip), %rdi` and a
    /// call to `__tls_get_addr`, either `data16 data16 rex64 call` through
    /// the PLT or `data16 rex64 call *` through the GOT.
    GeneralDynamic,
    /// Local dynamic: `lea x@tlsld(%rip), %rdi` and a call, 12 bytes with
    /// `call` (`e8`) or 13 with `call *` (`ff 15`).
    LocalDynamic { length: usize },
    /// Initial exec: `mov x@gottpoff(%rip), %reg`, or `add` (`add: true`).
    InitialExec { add: bool },
}

/// The relaxation the instructions around TLS relocation `r` in `code`
/// allow, judged from their bytes, or `None` if they aren't a sequence
/// dowel knows.
pub fn tls_relaxation(r: &Rela, code: &[u8]) -> Option<TlsRelaxation> {
    let at = usize::try_from(r.offset).ok()?;
    let bytes = |from: usize, n: usize| code.get(from..from.checked_add(n)?);
    match r.kind {
        R_X86_64_TLSGD => {
            let lea = bytes(at.checked_sub(4)?, 4)? == [0x66, 0x48, 0x8d, 0x3d];
            let call = bytes(at + 4, 4)?;
            let call =
                call == [0x66, 0x66, 0x48, 0xe8] || call == [0x66, 0x48, 0xff, 0x15];
            (lea && call).then_some(TlsRelaxation::GeneralDynamic)
        }
        R_X86_64_TLSLD => {
            if bytes(at.checked_sub(3)?, 3)? != [0x48, 0x8d, 0x3d] {
                return None;
            }
            match bytes(at + 4, 2)? {
                [0xe8, _] => Some(TlsRelaxation::LocalDynamic { length: 12 }),
                [0xff, 0x15] => Some(TlsRelaxation::LocalDynamic { length: 13 }),
                _ => None,
            }
        }
        R_X86_64_GOTTPOFF => {
            let [rex, opcode, modrm] = *bytes(at.checked_sub(3)?, 3)? else {
                return None;
            };
            let rip = modrm & 0xc7 == 0x05;
            match opcode {
                _ if !rip || (rex != 0x48 && rex != 0x4c) => None,
                0x8b => Some(TlsRelaxation::InitialExec { add: false }),
                0x03 => Some(TlsRelaxation::InitialExec { add: true }),
                _ => None,
            }
        }
        _ => None,
    }
}
// @end

// @listing tls-calls
/// The offsets of the relocations in `relocs` that are the call to
/// `__tls_get_addr` after a `TLSGD` or `TLSLD`: the relaxation rewrites
/// the call away, so the linker skips its relocation.
pub fn tls_calls(relocs: &[Rela]) -> Vec<u64> {
    let call = [R_X86_64_PLT32, R_X86_64_PC32, R_X86_64_GOTPCRELX];
    let pairs = relocs.windows(2);
    let after_tls =
        pairs.filter(|p| matches!(p[0].kind, R_X86_64_TLSGD | R_X86_64_TLSLD));
    after_tls.filter(|p| call.contains(&p[1].kind)).map(|p| p[1].offset).collect()
}

/// Whether the only relocations in `object` against its symbol `index`
/// are calls that TLS relaxations remove: then, as with GNU ld, nothing
/// needs to define it. This is how a static link of code compiled with
/// `-fPIC` gets by without a `__tls_get_addr`.
pub fn only_tls_calls(object: &Object, index: usize) -> bool {
    let mut any = false;
    for s in &object.sections {
        let calls = tls_calls(&s.relocs);
        for r in s.relocs.iter().filter(|r| r.symbol as usize == index) {
            if !calls.contains(&r.offset) {
                return false;
            }
            any = true;
        }
    }
    any
}
// @end

impl Link<'_> {
    // @listing thread-pointer
    /// The TLS template, or why a TLS relocation can't be applied.
    pub(crate) fn tls(&self) -> std::result::Result<TlsSegment, RelocError> {
        let tls = self.layout.tls_segment();
        tls.ok_or(RelocError::Other(
            "refers to thread-local storage, but there is none",
        ))
    }
    // @end

    // @listing tls-relative
    /// In the executable's symbol table, a thread-local symbol's value is
    /// its offset in the TLS template, not an address: each thread has its
    /// own copy, and none of them is at the template's address.
    pub(crate) fn tls_relative(&self, symbol: &mut Symbol) {
        if symbol.kind == STT_TLS
            && let Some(tls) = self.layout.tls_segment()
        {
            symbol.value -= tls.addr;
        }
    }
    // @end

    // @listing relocate-tls
    /// Applies a `GOTTPOFF`, `TLSGD` or `TLSLD` relocation by rewriting its
    /// code sequence into local exec: the variable is at a fixed offset from
    /// the thread pointer, known now.
    pub(crate) fn relocate_tls(
        &self,
        file: usize,
        index: usize,
        r: &Rela,
        place: Place,
        image: &mut [u8],
    ) -> std::result::Result<(), RelocError> {
        let code = self.objects[file].data(index);
        let Some(relaxation) = tls_relaxation(r, code) else {
            return Err(RelocError::Other(
                "is in an instruction sequence dowel can't relax",
            ));
        };
        let s = self.symbol_address(file, r.symbol as usize);
        let tpoff = self.tls()?.tpoff(s.expect("a TLS symbol is in a section"));
        let at = place.offset as usize;
        match relaxation {
            TlsRelaxation::GeneralDynamic => {
                // mov %fs:0, %rax; lea x@tpoff(%rax), %rax
                image[at - 4..at + 8].copy_from_slice(&[
                    0x64, 0x48, 0x8b, 0x04, 0x25, 0, 0, 0, 0, 0x48, 0x8d, 0x80,
                ]);
                let field = Place { addr: place.addr + 8, offset: place.offset + 8 };
                apply(Field::I32(tpoff), field, image)
            }
            TlsRelaxation::LocalDynamic { length } => {
                // mov %fs:0, %rax, with data16 prefixes to fill the length:
                // %rax is the start of the block, minus nothing.
                let mov = [0x64, 0x48, 0x8b, 0x04, 0x25, 0, 0, 0, 0];
                let start = at - 3;
                let prefixes = length - mov.len();
                image[start..start + prefixes].fill(0x66);
                image[start + prefixes..start + length].copy_from_slice(&mov);
                Ok(())
            }
            TlsRelaxation::InitialExec { add } => {
                // In `mov $x, %reg` and `add $x, %reg` the register is in
                // ModRM's r/m field, so REX.R becomes REX.B; `lea x(%reg),
                // %reg` names it in both fields, so it needs both bits. An
                // `add` to %rsp or %r12 stays an `add`: as a base register,
                // either would need a SIB byte that isn't there.
                let (rex, modrm) = (image[at - 3], image[at - 1]);
                let reg = (modrm >> 3) & 7;
                let extended = rex & 0x04 != 0;
                let (opcode, modrm, rex) = if !add {
                    (0xc7, 0xc0 | reg, if extended { 0x49 } else { 0x48 }) // mov $x
                } else if reg == 4 {
                    (0x81, 0xc0 | reg, if extended { 0x49 } else { 0x48 }) // add $x
                } else {
                    (0x8d, 0x80 | reg << 3 | reg, if extended { 0x4d } else { 0x48 })
                };
                image[at - 3..at].copy_from_slice(&[rex, opcode, modrm]);
                apply(Field::I32(tpoff), place, image)
            }
        }
    }
    // @end
}
