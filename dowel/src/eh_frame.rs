//! Editing `.eh_frame`, the unwinding tables, as GNU ld does
//! (`elf-eh-frame.c` in binutils): each input section is a list of CIEs
//! (Common Information Entries) and FDEs (Frame Description Entries, one
//! per function). The linker drops the FDEs of functions that aren't in the
//! output, keeps one copy of each distinct CIE, trims the padding no-ops
//! from the end of each entry, and rewrites each FDE's pointer to its CIE.

use crate::dynlink::{MADE, Made, PLT_EH_FRAME, PLT_GOT_EH_FRAME};
use crate::elf::*;
use crate::layout::{OutputSection, Piece};
use crate::link::Link;
use crate::object::Object;
use crate::resolve::{Definition, Symbols};
use crate::write::align_up;
use std::collections::{HashMap, HashSet};

// @listing entry
/// One CIE or FDE of an input `.eh_frame` section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Where it starts in the input section, length field included.
    pub offset: u64,
    /// Its size in the input, length field included.
    pub size: u64,
    /// Its size up to the end of its last instruction that isn't a
    /// `DW_CFA_nop`: the padding after that is dropped.
    pub trimmed: u64,
    pub kind: Kind,
    /// Whether it goes into the output.
    pub kept: bool,
    /// Where it starts in the edited section.
    pub out_offset: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A CIE: what an FDE refers to for the parts that functions share.
    /// `key` is what two CIEs must have alike to be merged.
    Cie { key: Vec<u8> },
    /// An FDE, with the input entry index of its CIE, and once decided,
    /// the CIE it uses in the output: (file, section, entry).
    Fde { cie: usize, uses: Option<(usize, usize, usize)> },
    /// A zero length: the end of the table, as crtend.o writes it.
    Terminator,
}

impl Entry {
    /// Its size in the output: trimmed, then padded to a multiple of 4.
    pub fn out_size(&self) -> u64 {
        align_up(self.trimmed, 4)
    }
}

/// An input `.eh_frame` section, edited. A section dowel can't parse is
/// `opaque` and copied as it is, as ld does.
#[derive(Clone, Debug, Default)]
pub struct EhSection {
    pub entries: Vec<Entry>,
    pub opaque: bool,
    /// Its size in the output.
    pub size: u64,
}
// @end

// @listing frames
/// The edited `.eh_frame` sections, by (file, index).
#[derive(Debug, Default)]
pub struct EhFrames {
    pub sections: HashMap<(usize, usize), EhSection>,
}

impl EhFrames {
    /// Edits the `.eh_frame` sections `order` (as (file, index), in the
    /// order they go into the output) of `objects`, where `kept(file,
    /// index)` says whether an input section is in the output.
    pub fn new(
        objects: &[Object],
        symbols: &Symbols,
        order: &[(usize, usize)],
        kept: &dyn Fn(usize, usize) -> bool,
    ) -> EhFrames {
        let mut frames = EhFrames::default();
        let mut cies: HashMap<Vec<u8>, (usize, usize, usize)> = HashMap::new();
        for (n, &(file, index)) in order.iter().enumerate() {
            // @hide
            if file == MADE {
                frames.add_plt(index, &mut cies); // Chapter 24
                continue;
            }
            // @show
            let object = &objects[file];
            let Some(mut section) = parse(object.data(index)) else {
                let size = object.sections[index].size;
                frames.sections.insert(
                    (file, index),
                    EhSection { opaque: true, size, ..EhSection::default() },
                );
                continue;
            };
            let last = n + 1 == order.len();
            for e in 0..section.entries.len() {
                let entry = &section.entries[e];
                match entry.kind {
                    // Only the last section's terminator is kept.
                    Kind::Terminator => section.entries[e].kept = last,
                    Kind::Cie { .. } => {}
                    Kind::Fde { cie, .. } => {
                        let pc_begin = entry.offset + 8;
                        if !describes_kept_code(
                            objects, symbols, file, index, pc_begin, kept,
                        ) {
                            continue;
                        }
                        let Kind::Cie { key } = &section.entries[cie].kind else {
                            unreachable!("parse checks that it is a CIE")
                        };
                        let mut key = key.clone();
                        if has_relocations(object, index, &section.entries[cie]) {
                            // A personality routine: never merged.
                            key.extend_from_slice(
                                format!("{file}.{index}").as_bytes(),
                            );
                        }
                        let uses = *cies.entry(key).or_insert_with(|| {
                            section.entries[cie].kept = true;
                            (file, index, cie)
                        });
                        let fde = &mut section.entries[e];
                        fde.kept = true;
                        fde.kind = Kind::Fde { cie, uses: Some(uses) };
                    }
                }
            }
            let mut offset = 0;
            for entry in section.entries.iter_mut().filter(|e| e.kept) {
                entry.out_offset = offset;
                offset += entry.out_size();
            }
            section.size = offset;
            frames.sections.insert((file, index), section);
        }
        frames
    }

    // @hide
    /// Adds GNU ld's entries for the PLT, as section (`MADE`, 0), or for
    /// `.plt.got`, as (`MADE`, 1): its FDE
    /// uses an input's CIE if one is the same as ld's, and later inputs'
    /// FDEs use ld's CIE if not (Chapter 24).
    fn add_plt(
        &mut self,
        index: usize,
        cies: &mut HashMap<Vec<u8>, (usize, usize, usize)>,
    ) {
        let bytes =
            if index == 0 { &PLT_EH_FRAME[..] } else { &PLT_GOT_EH_FRAME[..] };
        let mut section = parse(bytes).expect("well formed");
        let Kind::Cie { key } = &section.entries[0].kind else {
            unreachable!("a CIE first")
        };
        let uses = *cies.entry(key.clone()).or_insert_with(|| {
            section.entries[0].kept = true;
            (MADE, index, 0)
        });
        section.entries[1].kept = true;
        section.entries[1].kind = Kind::Fde { cie: 0, uses: Some(uses) };
        let mut offset = 0;
        for entry in section.entries.iter_mut().filter(|e| e.kept) {
            entry.out_offset = offset;
            offset += entry.out_size();
        }
        section.size = offset;
        self.sections.insert((MADE, index), section);
    }
    // @show

    /// The edited section `index` of `file`, if it is an `.eh_frame`.
    pub fn section(&self, file: usize, index: usize) -> Option<&EhSection> {
        self.sections.get(&(file, index))
    }

    /// Where the byte at `offset` of input section `index` of `file` is
    /// in the output section: moved, if the section is an edited
    /// `.eh_frame`, or `None` if its entry was dropped.
    pub fn moved(&self, file: usize, index: usize, offset: u64) -> Option<u64> {
        let Some(section) = self.section(file, index) else { return Some(offset) };
        if section.opaque {
            return Some(offset);
        }
        let e = section
            .entries
            .iter()
            .find(|e| e.offset <= offset && offset < e.offset + e.size)?;
        (e.kept && offset < e.offset + e.trimmed)
            .then(|| e.out_offset + (offset - e.offset))
    }
}
// @end

// @listing edit-eh-frames
/// Edits the `.eh_frame` sections among `inputs`, the input sections the
/// layout keeps, as (output name, file, index), in output order.
pub fn edit_eh_frames(
    objects: &[Object],
    symbols: &Symbols,
    inputs: &[(&str, usize, usize)],
) -> EhFrames {
    let kept: HashSet<(usize, usize)> =
        inputs.iter().map(|&(_, f, i)| (f, i)).collect();
    let order: Vec<(usize, usize)> = inputs
        .iter()
        .filter(|&&(_, f, i)| is_eh_frame(&objects[f].sections[i]))
        .map(|&(_, f, i)| (f, i))
        .collect();
    EhFrames::new(objects, symbols, &order, &|f, i| kept.contains(&(f, i)))
}
// @end

// @listing describes-kept-code
/// Whether the FDE whose `pc_begin` field is at `at` in section `index` of
/// `file` describes code that is in the output: whether the symbol its
/// relocation refers to is in a kept section. An FDE without one is kept.
fn describes_kept_code(
    objects: &[Object],
    symbols: &Symbols,
    file: usize,
    index: usize,
    at: u64,
    kept: &dyn Fn(usize, usize) -> bool,
) -> bool {
    let object = &objects[file];
    let Some(r) = object.sections[index].relocs.iter().find(|r| r.offset == at)
    else {
        return true;
    };
    let symbol = r.symbol as usize;
    let (file, symbol) = match symbols.bindings[file].get(symbol).copied().flatten() {
        Some(g) => match symbols.globals[g].definition {
            Definition::Strong(s) | Definition::Weak(s) => (s.file, s.index),
            _ => return true,
        },
        None => (file, symbol),
    };
    match objects[file].symbols.get(symbol).and_then(|s| s.section()) {
        Some(i) => kept(file, i),
        None => true,
    }
}

/// Whether any relocation applies inside `entry`, other than at an FDE's
/// `pc_begin`.
fn has_relocations(object: &Object, index: usize, entry: &Entry) -> bool {
    let relocs = &object.sections[index].relocs;
    relocs
        .iter()
        .any(|r| entry.offset <= r.offset && r.offset < entry.offset + entry.size)
}
// @end

// @listing parse
/// The entries of an `.eh_frame` section, or `None` if it holds
/// something dowel doesn't follow (64-bit lengths, an augmentation it
/// doesn't know, a CFA instruction it can't skip).
pub fn parse(data: &[u8]) -> Option<EhSection> {
    let mut entries = Vec::new();
    let mut cies: HashMap<u64, (usize, Cie)> = HashMap::new();
    let mut at = 0u64;
    while (at as usize) < data.len() {
        let mut r = Cursor { data, at: at as usize };
        let length = u64::from(r.u32()?);
        if length == 0 {
            entries.push(entry(at, 4, 4, Kind::Terminator));
            at += 4;
            continue;
        }
        if length == 0xffff_ffff {
            return None; // the 64-bit DWARF format
        }
        let end = at.checked_add(4 + length).filter(|&e| e <= data.len() as u64)?;
        let id_at = at + 4;
        let id = u64::from(r.u32()?);
        if id == 0 {
            let cie = Cie::parse(&mut r)?;
            let insns_end = skip_non_nops(data, r.at, end as usize, 0, true)?;
            let key = data[id_at as usize + 4..insns_end].to_vec();
            cies.insert(at, (entries.len(), cie));
            entries.push(entry(
                at,
                end - at,
                insns_end as u64 - at,
                Kind::Cie { key },
            ));
        } else {
            let cie_at = id_at.checked_sub(id)?;
            let &(cie, ref info) = cies.get(&cie_at)?;
            r.skip(2 * info.width)?; // pc_begin, pc_range
            if info.augmented {
                let n = r.uleb()?;
                r.skip(usize::try_from(n).ok()?)?;
            }
            let insns_end =
                skip_non_nops(data, r.at, end as usize, info.width, false)?;
            let kind = Kind::Fde { cie, uses: None };
            entries.push(entry(at, end - at, insns_end as u64 - at, kind));
        }
        at = end;
    }
    Some(EhSection { entries, ..EhSection::default() })
}

fn entry(offset: u64, size: u64, trimmed: u64, kind: Kind) -> Entry {
    Entry { offset, size, trimmed, kind, kept: false, out_offset: 0 }
}

/// What an FDE needs to know of its CIE: whether it has the 'z'
/// augmentation (augmentation data in each FDE), and the width of an
/// address, from the 'R' augmentation's pointer encoding.
struct Cie {
    augmented: bool,
    width: usize,
}

impl Cie {
    /// Reads a CIE from just after its ID, leaving `r` at its initial
    /// instructions.
    fn parse(r: &mut Cursor) -> Option<Cie> {
        let version = r.u8()?;
        let mut augmentation = Vec::new();
        loop {
            match r.u8()? {
                0 => break,
                c => augmentation.push(c),
            }
        }
        r.uleb()?; // code alignment factor
        r.uleb()?; // data alignment factor (signed, but skipped alike)
        if version == 1 {
            r.u8()?;
        } else {
            r.uleb()?;
        } // return address column
        let mut cie = Cie { augmented: false, width: 8 };
        let Some((&b'z', letters)) = augmentation.split_first() else {
            return augmentation.is_empty().then_some(cie);
        };
        cie.augmented = true;
        let length = usize::try_from(r.uleb()?).ok()?;
        let end = r.at.checked_add(length)?;
        for &letter in letters {
            match letter {
                b'R' => cie.width = encoded_width(r.u8()?)?,
                b'L' => _ = r.u8()?,
                b'P' => {
                    let encoding = r.u8()?;
                    r.skip(encoded_width(encoding)?)?;
                }
                b'S' | b'B' => {}
                _ => return None,
            }
        }
        (r.at == end).then_some(cie)
    }
}

/// The width in bytes of a pointer with DWARF exception-handling encoding
/// `encoding` (`DW_EH_PE_*`): its low four bits.
fn encoded_width(encoding: u8) -> Option<usize> {
    match encoding & 0x0f {
        0x00 => Some(8),        // absptr
        0x02 | 0x0a => Some(2), // udata2, sdata2
        0x03 | 0x0b => Some(4), // udata4, sdata4
        0x04 | 0x0c => Some(8), // udata8, sdata8
        _ => None,
    }
}
// @end

// @listing skip-non-nops
/// The offset in `data` just after the last call frame instruction from
/// `at` to `end` that isn't `DW_CFA_nop`: where the padding starts. `None`
/// for an instruction dowel can't skip, or a `DW_CFA_set_loc` in a CIE,
/// where ld gives up too (`skip_non_nops` and `skip_cfa_op`).
fn skip_non_nops(
    data: &[u8],
    at: usize,
    end: usize,
    width: usize,
    cie: bool,
) -> Option<usize> {
    let mut r = Cursor { data: &data[..end], at };
    let mut last = at;
    while r.at < end {
        let op = r.u8()?;
        if op == 0 {
            continue; // DW_CFA_nop
        }
        match if op & 0xc0 != 0 { op & 0xc0 } else { op } {
            0x40 | 0xc0 | 0x0a | 0x0b | 0x2d => {} // advance_loc, restore, ...
            0x80 | 0x06 | 0x07 | 0x08 | 0x0d | 0x0e | 0x13 | 0x2e => _ = r.uleb()?,
            0x05 | 0x09 | 0x0c | 0x11 | 0x12 | 0x14 | 0x15 | 0x2f => {
                r.uleb()?;
                r.uleb()?;
            }
            0x0f => {
                let n = r.uleb()?; // def_cfa_expression
                r.skip(usize::try_from(n).ok()?)?;
            }
            0x10 | 0x16 => {
                r.uleb()?; // expression, val_expression
                let n = r.uleb()?;
                r.skip(usize::try_from(n).ok()?)?;
            }
            0x01 if !cie => r.skip(width)?, // set_loc
            0x02 => r.skip(1)?,
            0x03 => r.skip(2)?,
            0x04 => r.skip(4)?,
            0x1d => r.skip(8)?,
            _ => return None,
        }
        last = r.at;
    }
    Some(last)
}

/// A checked reader of little-endian fields and LEB128 numbers.
struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn skip(&mut self, n: usize) -> Option<()> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len())?;
        self.at = end;
        Some(())
    }

    fn u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    fn u32(&mut self) -> Option<u32> {
        let b = self.data.get(self.at..self.at.checked_add(4)?)?;
        self.at += 4;
        Some(u32::from_le_bytes(b.try_into().ok()?))
    }

    /// An unsigned LEB128 number; a signed one is skipped the same way.
    fn uleb(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.u8()?;
            value |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
}
// @end

impl Link<'_> {
    // @listing contents
    /// The bytes of `.eh_frame` input section `index` of `file` as edited
    /// for output section `out`: its kept entries, trimmed and padded, each
    /// FDE pointing at the CIE it now uses, which may be in another file.
    /// The last entry grows to fill the gap alignment leaves before the next
    /// input section, as in ld. `None` if the section isn't an edited
    /// `.eh_frame`.
    pub(crate) fn eh_frame_contents(
        &self,
        out: &OutputSection,
        file: usize,
        index: usize,
    ) -> Option<Vec<u8>> {
        let frames = &self.layout.eh_frames;
        let section = frames.section(file, index).filter(|s| !s.opaque)?;
        let data = self.objects[file].data(index);
        let start = |f: usize, i: usize| {
            out.pieces.iter().find_map(|&(p, at)| {
                (p == Piece::Input { file: f, index: i }).then_some(at)
            })
        };
        // @hide
        // The PLT's entries, which the linker made (Chapter 24).
        let made = |i: usize| {
            let made = if i == 0 { Made::PltEhFrame } else { Made::PltGotEhFrame };
            out.pieces
                .iter()
                .find_map(|&(p, at)| (p == Piece::Made(made)).then_some(at))
        };
        let start =
            |f: usize, i: usize| if f == MADE { made(i) } else { start(f, i) };
        // @show
        let here = start(file, index).expect("placed in out");
        let next = out.pieces.iter().map(|&(_, at)| at).find(|&at| at > here);
        let gap = next.map_or(0, |next| next - (here + section.size));
        let mut bytes = Vec::with_capacity((section.size + gap) as usize);
        let kept: Vec<&Entry> = section.entries.iter().filter(|e| e.kept).collect();
        for (n, e) in kept.iter().enumerate() {
            let mut entry =
                data[e.offset as usize..(e.offset + e.trimmed) as usize].to_vec();
            let pad = if n + 1 == kept.len() { gap } else { 0 };
            entry.resize((e.out_size() + pad) as usize, 0); // DW_CFA_nop
            if let Kind::Fde { uses: Some((f, i, c)), .. } = e.kind {
                let cie =
                    &frames.section(f, i).expect("an edited section").entries[c];
                let cie_at = start(f, i).expect("placed") + cie.out_offset;
                let id = here + e.out_offset + 4 - cie_at;
                entry[4..8].copy_from_slice(&(id as u32).to_le_bytes());
            }
            if e.kind != Kind::Terminator {
                let length = entry.len() as u32 - 4;
                entry[..4].copy_from_slice(&length.to_le_bytes());
            }
            bytes.extend_from_slice(&entry);
        }
        Some(bytes)
    }
    // @end
}

/// Whether section `s` is an input `.eh_frame` (GCC's `SHT_PROGBITS` or
/// Clang's `SHT_X86_64_UNWIND`).
pub fn is_eh_frame(s: &crate::object::Section) -> bool {
    s.name == ".eh_frame" && (s.kind == SHT_PROGBITS || s.kind == SHT_X86_64_UNWIND)
}
