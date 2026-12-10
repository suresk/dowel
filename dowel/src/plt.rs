//! Chapter 24: the procedure linkage table. A call to a function in a
//! shared library goes to the function's PLT entry, which jumps to the
//! address in its `.got.plt` entry. That starts out as the address of the
//! entry's second instruction, which asks the dynamic linker, through the
//! PLT's first entry, to find the function and write its address in, so
//! that later calls go straight there (lazy binding).

use crate::dynlink::{MADE, Made, PLT_EH_FRAME, PLT_GOT_EH_FRAME};
use crate::eh_frame::Kind;
use crate::elf::RELA_SIZE;
use crate::got::Target;
use crate::link::Link;
use crate::x86_64::*;

// @listing plt-entries
/// The PLT's first entry, for a PLT at `plt` whose `.got.plt` is at `got`:
/// it pushes the second reserved word of `.got.plt`, which the dynamic
/// linker fills in to name the executable, and jumps to the third, its
/// resolver.
pub fn plt_header(plt: u64, got: u64) -> [u8; 16] {
    let mut code =
        [0xff, 0x35, 0, 0, 0, 0, 0xff, 0x25, 0, 0, 0, 0, 0x0f, 0x1f, 0x40, 0];
    let push = (got + 8).wrapping_sub(plt + 6) as u32;
    let jump = (got + 16).wrapping_sub(plt + 12) as u32;
    code[2..6].copy_from_slice(&push.to_le_bytes());
    code[8..12].copy_from_slice(&jump.to_le_bytes());
    code
}

/// PLT entry `i`, at `at`, of a PLT at `plt`: a jump through `slot`, its
/// word of `.got.plt`; then, for the first call, a push of `i`, its
/// relocation's index in `.rela.plt`, and a jump to the first entry.
pub fn plt_entry(i: usize, at: u64, slot: u64, plt: u64) -> [u8; 16] {
    let mut code = [0xff, 0x25, 0, 0, 0, 0, 0x68, 0, 0, 0, 0, 0xe9, 0, 0, 0, 0];
    code[2..6].copy_from_slice(&(slot.wrapping_sub(at + 6) as u32).to_le_bytes());
    code[7..11].copy_from_slice(&(i as u32).to_le_bytes());
    code[12..16].copy_from_slice(&(plt.wrapping_sub(at + 16) as u32).to_le_bytes());
    code
}
// @end

impl Link<'_> {
    // @listing write-plt
    /// Writes the PLT, `.got.plt`, whose first word is the address of
    /// `.dynamic`, the PLT's relocations (`R_X86_64_JUMP_SLOT`), and its
    /// `.eh_frame` entries.
    pub(crate) fn write_plt(&self, image: &mut [u8], dynamic: u64) {
        let at = |name: &str| self.layout.output_section(name);
        let Some(got_plt) = at(".got.plt") else { return };
        let mut slots = dynamic.to_le_bytes().to_vec();
        slots.resize(24, 0);
        let mut code = Vec::new();
        let mut rela = Vec::new();
        if let Some(plt) = at(".plt") {
            code.extend(plt_header(plt.addr, got_plt.addr));
            for (i, &g) in self.imports.plt.iter().enumerate() {
                let entry = plt.addr + 16 * (i as u64 + 1);
                let slot = got_plt.addr + 24 + 8 * i as u64;
                if self.imports.dynsym_index(g).is_none() {
                    // A call TLS relaxation removed: ld leaves the entry,
                    // its word and its relocation zero (R_X86_64_NONE).
                    code.extend([0; 16]);
                    slots.extend([0; 8]);
                    rela.extend([0; RELA_SIZE as usize]);
                    continue;
                }
                code.extend(plt_entry(i, entry, slot, plt.addr));
                slots.extend((entry + 6).to_le_bytes()); // the push
                let symbol = self.imports.dynsym_index(g).unwrap_or(0) as u64;
                rela.extend(slot.to_le_bytes());
                rela.extend(
                    (symbol << 32 | u64::from(R_X86_64_JUMP_SLOT)).to_le_bytes(),
                );
                rela.extend(0u64.to_le_bytes());
            }
            self.write_plt_eh_frame(image, Made::PltEhFrame, plt.addr, plt.size);
        }
        if let Some(plt_got) = at(".plt.got") {
            let got = at(".got").expect("the entries it jumps through");
            let mut code = Vec::new();
            for (i, &g) in self.imports.plt_got.iter().enumerate() {
                let entry = plt_got.addr + 8 * i as u64;
                let slot = got.addr + self.got.offset(Target::Global(g)).expect("in");
                code.extend([0xff, 0x25]); // jmp *slot(%rip)
                code.extend((slot.wrapping_sub(entry + 6) as u32).to_le_bytes());
                code.extend([0x66, 0x90]); // xchg %ax,%ax: a 2-byte no-op
            }
            let start = plt_got.offset as usize;
            image[start..start + code.len()].copy_from_slice(&code);
            let made = Made::PltGotEhFrame;
            self.write_plt_eh_frame(image, made, plt_got.addr, plt_got.size);
        }
        let mut put = |name: &str, bytes: &[u8]| {
            if let Some(s) = at(name) {
                let start = s.offset as usize;
                image[start..start + bytes.len()].copy_from_slice(bytes);
            }
        };
        put(".got.plt", &slots);
        put(".plt", &code);
        put(".rela.plt", &rela);
    }

    /// Writes the `.eh_frame` entries `made` for code of `size` bytes at
    /// `plt`: GNU ld's CIE, unless one before it is the same, and the FDE,
    /// pointing at whichever CIE it uses.
    fn write_plt_eh_frame(&self, image: &mut [u8], made: Made, plt: u64, size: u64) {
        let (Some(addr), Some(o)) =
            (self.layout.made_address(made), self.layout.made_output(made))
        else {
            return;
        };
        let out = &self.layout.sections[o];
        let start = (out.offset + addr - out.addr) as usize;
        let bytes = self.plt_eh_frame(made, addr, plt, size);
        image[start..start + bytes.len()].copy_from_slice(&bytes);
    }

    /// The bytes `write_plt_eh_frame` writes, at `addr`.
    fn plt_eh_frame(&self, made: Made, addr: u64, plt: u64, size: u64) -> Vec<u8> {
        let frames = &self.layout.eh_frames;
        let which = usize::from(made == Made::PltGotEhFrame);
        let template =
            if which == 0 { &PLT_EH_FRAME[..] } else { &PLT_GOT_EH_FRAME[..] };
        let section = frames.section(MADE, which).expect("edited with the others");
        let Kind::Fde { uses: Some((f, i, c)), .. } = section.entries[1].kind else {
            unreachable!("add_plt keeps the FDE")
        };
        let mut bytes = if section.entries[0].kept {
            template.to_vec()
        } else {
            template[24..].to_vec()
        };
        let cie_section = if f == MADE {
            self.layout
                .made_address(if i == 0 {
                    Made::PltEhFrame
                } else {
                    Made::PltGotEhFrame
                })
                .expect("placed")
        } else {
            self.layout.input_address(f, i).expect("placed")
        };
        let cie =
            cie_section + frames.section(f, i).expect("edited").entries[c].out_offset;
        let at = bytes.len() - (template.len() - 24); // where the FDE starts
        let fde = addr + at as u64;
        bytes[at + 4..at + 8]
            .copy_from_slice(&((fde + 4 - cie) as u32).to_le_bytes());
        bytes[at + 8..at + 12]
            .copy_from_slice(&(plt.wrapping_sub(fde + 8) as u32).to_le_bytes());
        bytes[at + 12..at + 16].copy_from_slice(&(size as u32).to_le_bytes());
        bytes
    }
    // @end
}
