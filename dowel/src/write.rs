//! The three fixed-size records of an executable's headers, written as
//! bytes: the inverse of what `object.rs` reads.

use crate::elf::*;
use crate::object::{Header, Section, Segment, Symbol};

// @listing ehdr
impl Header {
    /// The 64-byte ELF header of an x86-64 executable with these fields.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(EHDR_SIZE as usize);
        b.extend_from_slice(&ELFMAG);
        b.extend_from_slice(&[ELFCLASS64, ELFDATA2LSB, EV_CURRENT]);
        b.extend_from_slice(&[0; 9]); // OS ABI 0 (System V), ABI version 0, padding
        b.extend_from_slice(&self.kind.to_le_bytes());
        b.extend_from_slice(&EM_X86_64.to_le_bytes());
        b.extend_from_slice(&u32::from(EV_CURRENT).to_le_bytes());
        b.extend_from_slice(&self.entry.to_le_bytes());
        b.extend_from_slice(&self.phoff.to_le_bytes());
        b.extend_from_slice(&self.shoff.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes()); // e_flags: none on x86-64
        b.extend_from_slice(&(EHDR_SIZE as u16).to_le_bytes());
        b.extend_from_slice(&(PHDR_SIZE as u16).to_le_bytes());
        b.extend_from_slice(&self.phnum.to_le_bytes());
        b.extend_from_slice(&(SHDR_SIZE as u16).to_le_bytes());
        b.extend_from_slice(&(self.shnum as u16).to_le_bytes());
        b.extend_from_slice(&(self.shstrndx as u16).to_le_bytes());
        b
    }
}
// @end

// @listing phdr
impl Segment {
    /// The 56-byte program header for this segment.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(PHDR_SIZE as usize);
        b.extend_from_slice(&self.kind.to_le_bytes());
        b.extend_from_slice(&self.flags.to_le_bytes());
        // p_paddr, the physical address, is unused on Linux; ld repeats vaddr.
        for field in [self.offset, self.vaddr, self.vaddr, self.filesz, self.memsz] {
            b.extend_from_slice(&field.to_le_bytes());
        }
        b.extend_from_slice(&self.align.to_le_bytes());
        b
    }
}
// @end

// @listing shdr
impl Section {
    /// The 64-byte section header for this section, whose name is at
    /// offset `name` in the section name string table.
    pub fn header_bytes(&self, name: u32) -> Vec<u8> {
        let mut b = Vec::with_capacity(SHDR_SIZE as usize);
        b.extend_from_slice(&name.to_le_bytes());
        b.extend_from_slice(&self.kind.to_le_bytes());
        for field in [self.flags, self.addr, self.offset, self.size] {
            b.extend_from_slice(&field.to_le_bytes());
        }
        b.extend_from_slice(&self.link.to_le_bytes());
        b.extend_from_slice(&self.info.to_le_bytes());
        b.extend_from_slice(&self.align.to_le_bytes());
        b.extend_from_slice(&self.entsize.to_le_bytes());
        b
    }
}
// @end

// @listing sym
impl Symbol {
    /// The 24-byte symbol table entry for this symbol, whose name is at
    /// offset `name` in the string table.
    pub fn to_bytes(&self, name: u32) -> Vec<u8> {
        let mut b = Vec::with_capacity(SYM_SIZE as usize);
        b.extend_from_slice(&name.to_le_bytes());
        b.push(self.bind << 4 | self.kind);
        b.push(self.visibility);
        b.extend_from_slice(&(self.shndx as u16).to_le_bytes());
        b.extend_from_slice(&self.value.to_le_bytes());
        b.extend_from_slice(&self.size.to_le_bytes());
        b
    }
}
// @end

// @listing align-up
/// `n` rounded up to a multiple of `align`, which is a power of two (or 0,
/// which ELF uses to mean 1).
pub fn align_up(n: u64, align: u64) -> u64 {
    let align = align.max(1);
    debug_assert!(align.is_power_of_two());
    (n + align - 1) & !(align - 1)
}
// @end
