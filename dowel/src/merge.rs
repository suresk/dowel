//! Mergeable sections: `SHF_MERGE` sections hold constants, or with
//! `SHF_STRINGS` strings, that the linker may store once however many input
//! files have them. GNU ld does it in `bfd/merge.c`; this is the same
//! algorithm, so that the merged bytes come out the same.

use crate::elf::*;
use crate::layout::{is_kept, output_name};
use crate::object::Object;
use std::collections::HashMap;

// @listing entry
/// One distinct string or constant of a group of mergeable sections.
#[derive(Clone, Debug)]
struct Entry {
    /// The bytes, with a string's terminator.
    bytes: Vec<u8>,
    /// The alignment it needs, from where it was found: a string at offset
    /// 12 of a section aligned to 8 needs only 4.
    align: u64,
    /// The input section, as (file, index), that stores it: the first that
    /// had it.
    owner: (usize, usize),
    /// Where it is in its owner's merged contents, once `place` has run.
    offset: u64,
    /// The longer entry this one is the tail of, if it isn't stored itself.
    tail_of: Option<usize>,
    /// Replaced by a copy with stricter alignment, and not stored.
    replaced: bool,
}
// @end

// @listing merged-section
/// What merging made of one input section.
#[derive(Clone, Debug, Default)]
pub struct MergedSection {
    /// Its new contents: the entries it stores, each aligned.
    pub contents: Vec<u8>,
    /// Whether it stores any entry. One that doesn't takes no space.
    pub kept: bool,
    /// Where each entry of the original section starts, and which entry it
    /// is, in order of offset.
    starts: Vec<(u64, usize)>,
    /// Its group: an index into `Merged::groups`.
    group: usize,
}
// @end

// @listing merged
/// The result of merging every group of mergeable input sections.
#[derive(Debug, Default)]
pub struct Merged {
    sections: HashMap<(usize, usize), MergedSection>,
    groups: Vec<Vec<Entry>>,
}
// @end

// @listing mergeable
/// Whether GNU ld merges input section `s`: it must say so (`SHF_MERGE`),
/// be a whole number of entries, have no relocations of its own, and have
/// an alignment that fits its entries.
fn mergeable(s: &crate::object::Section) -> bool {
    let align = s.align.max(1);
    s.flags & SHF_MERGE != 0
        && s.size > 0
        && s.entsize > 0
        && s.size.is_multiple_of(s.entsize)
        && s.relocs.is_empty()
        && is_kept_or_comment(s)
        && !(s.entsize < align && (!s.entsize.is_power_of_two() || !strings(s)))
        && !(s.entsize > align && !s.entsize.is_multiple_of(align))
}

fn strings(s: &crate::object::Section) -> bool {
    s.flags & SHF_STRINGS != 0
}

/// Loaded sections, and `.comment`, the one section that isn't loaded
/// that dowel writes.
pub fn is_kept_or_comment(s: &crate::object::Section) -> bool {
    is_kept(s) || s.name == ".comment"
}
// @end

impl Merged {
    // @listing new
    /// Merges the mergeable sections of `objects`, in groups of sections
    /// that go to the same output section with the same flags, entry size
    /// and alignment, as GNU ld groups them.
    pub fn new(
        objects: &[Object],
        // @hide
        discarded: &[Vec<bool>], // Chapter 18
                                 // @show
    ) -> Merged {
        let mut merged = Merged::default();
        let mut keys = Vec::new(); // the key of each group
        for (file, object) in objects.iter().enumerate() {
            for (index, s) in object.sections.iter().enumerate() {
                if !mergeable(s) {
                    continue;
                }
                // @hide
                if discarded.get(file).and_then(|d| d.get(index)) == Some(&true) {
                    continue; // collected, or a duplicate group's (Chapter 18)
                }
                // @show
                let key = (
                    s.flags & (SHF_MERGE | SHF_STRINGS),
                    s.entsize,
                    s.align.max(1),
                    output_name(&s.name).to_string(),
                );
                let group =
                    keys.iter().position(|k| *k == key).unwrap_or_else(|| {
                        keys.push(key);
                        merged.groups.push(Vec::new());
                        keys.len() - 1
                    });
                let section = MergedSection { group, ..MergedSection::default() };
                merged.sections.insert((file, index), section);
                merged.record(objects, (file, index));
            }
        }
        for group in 0..merged.groups.len() {
            merged.place(objects, group);
        }
        merged
    }
    // @end

    // @listing record
    /// Adds the entries of input section `at` to its group, splitting a
    /// section of strings at each terminator and one of constants every
    /// `entsize` bytes.
    fn record(&mut self, objects: &[Object], at: (usize, usize)) {
        let s = &objects[at.0].sections[at.1];
        let data = objects[at.0].data(at.1);
        let unit = s.entsize as usize;
        let align = s.align.max(1);
        let mut starts = Vec::new();
        let mut p = 0;
        let mut empty_added = false;
        while p < data.len() {
            if !strings(s) {
                let e = self.add(at, &data[p..p + unit], 1);
                starts.push((p as u64, e));
                p += unit;
                continue;
            }
            // The alignment the string's offset gives it, up to the section's.
            let natural = if p == 0 { align } else { 1 << p.trailing_zeros() };
            let len = string_len(&data[p..], unit);
            let e = self.add(at, &data[p..p + len], natural.min(align));
            starts.push((p as u64, e));
            p += len;
            // Padding between strings: the first run of it that starts at
            // an aligned offset counts as one empty string.
            while p < data.len() && data[p..p + unit].iter().all(|&b| b == 0) {
                if !empty_added && (p as u64).is_multiple_of(align) {
                    empty_added = true;
                    let e = self.add(at, &data[p..p + unit], align);
                    starts.push((p as u64, e));
                }
                p += unit;
            }
        }
        self.sections.get_mut(&at).expect("inserted by new").starts = starts;
    }
    // @end

    // @listing add
    /// The entry of `at`'s group with these bytes, added if it is new, or
    /// if the one there is less aligned than `align` (which ld then
    /// replaces, though the less aligned copy keeps its place in the order).
    fn add(&mut self, at: (usize, usize), bytes: &[u8], align: u64) -> usize {
        let group = self.sections[&at].group;
        let entries = &mut self.groups[group];
        let found = entries.iter().rposition(|e| !e.replaced && e.bytes == bytes);
        if let Some(i) = found {
            if entries[i].align >= align {
                return i;
            }
            entries[i].replaced = true;
        }
        entries.push(Entry {
            bytes: bytes.to_vec(),
            align,
            owner: at,
            offset: 0,
            tail_of: None,
            replaced: false,
        });
        entries.len() - 1
    }
    // @end

    // @listing place
    /// Decides where each entry of `group` goes. Strings that are the tail
    /// of another, longer string are stored as part of it (as `.strtab`'s
    /// names are, in Chapter 10); the rest are stored by the input section
    /// that first had them, in the order they were found.
    fn place(&mut self, objects: &[Object], group: usize) {
        let entries = &mut self.groups[group];
        let first = entries[0].owner;
        let last = entries.last().expect("a group has entries").owner;
        let s = &objects[first.0].sections[first.1];
        if strings(s) {
            share_tails(entries, s.entsize as usize);
        }
        let mut contents: HashMap<(usize, usize), Vec<u8>> = HashMap::new();
        for e in entries.iter_mut().filter(|e| e.tail_of.is_none() && !e.replaced) {
            let out = contents.entry(e.owner).or_default();
            out.resize(crate::write::align_up(out.len() as u64, e.align) as usize, 0);
            e.offset = out.len() as u64;
            out.extend_from_slice(&e.bytes);
        }
        for i in 0..entries.len() {
            if let Some(longer) = entries[i].tail_of {
                let skip = entries[longer].bytes.len() - entries[i].bytes.len();
                entries[i].offset = entries[longer].offset + skip as u64;
                entries[i].owner = entries[longer].owner;
            }
        }
        // @end
        // @listing place-pad
        // ld pads the last section of the group to its alignment, if every
        // section of the group was a multiple of its own alignment to begin
        // with ("the last" being the owner of the last entry it found).
        let members: Vec<(usize, usize)> = self
            .sections
            .iter()
            .filter(|(_, m)| m.group == group)
            .map(|(&at, _)| at)
            .collect();
        let section = |at: (usize, usize)| &objects[at.0].sections[at.1];
        let padded = members
            .iter()
            .all(|&at| section(at).size % section(at).align.max(1) == 0);
        for at in members {
            let m = self.sections.get_mut(&at).expect("a member");
            m.contents = contents.remove(&at).unwrap_or_default();
            m.kept = !m.contents.is_empty();
            if padded && at == last && m.kept {
                let align = section(at).align.max(1);
                let size = crate::write::align_up(m.contents.len() as u64, align);
                m.contents.resize(size as usize, 0);
            }
        }
    }
    // @end

    // @listing queries
    /// What merging made of input section `index` of `file`, if it was
    /// merged.
    pub fn section(&self, file: usize, index: usize) -> Option<&MergedSection> {
        self.sections.get(&(file, index))
    }

    /// Where offset `offset` of merged input section `index` of `file` went:
    /// the input section, as (file, index), that stores the entry it was
    /// in, and the offset there. `None` if the section wasn't merged.
    pub fn place_of(
        &self,
        file: usize,
        index: usize,
        offset: u64,
    ) -> Option<((usize, usize), u64)> {
        let m = self.sections.get(&(file, index))?;
        let entries = &self.groups[m.group];
        // The entry that starts at or before `offset`. An offset past the
        // end, or before the first entry, maps to the end of the contents.
        let i = m.starts.partition_point(|&(start, _)| start <= offset);
        let Some(&(start, e)) = i.checked_sub(1).and_then(|i| m.starts.get(i)) else {
            return Some(((file, index), m.contents.len() as u64));
        };
        let mut e = &entries[e];
        if e.replaced {
            // Its stricter copy is the last entry with the same bytes.
            e = entries.iter().rev().find(|x| !x.replaced && x.bytes == e.bytes)?;
        }
        Some((e.owner, e.offset + (offset - start)))
    }
    // @end
}

// @listing string-len
/// The length of the string at the start of `data`, with its terminator: a
/// unit of `unit` zero bytes. A string the section ends without a terminator
/// is taken to the end.
fn string_len(data: &[u8], unit: usize) -> usize {
    let mut len = 0;
    while len + unit <= data.len() {
        len += unit;
        if data[len - unit..len].iter().all(|&b| b == 0) {
            return len;
        }
    }
    data.len()
}
// @end

// @listing share-tails
/// Marks each string that is the tail of a longer one, with an alignment
/// that lets it sit at that offset, as stored within it. As in Chapter 10,
/// sorting by the reversed strings puts each tail just before the strings
/// it ends.
fn share_tails(entries: &mut [Entry], unit: usize) {
    let mut sorted: Vec<usize> =
        (0..entries.len()).filter(|&i| !entries[i].replaced).collect();
    let text = |e: &Entry| e.bytes[..e.bytes.len() - unit].to_vec();
    let aligns: Vec<u64> = sorted.iter().map(|&i| entries[i].align).collect();
    let one_align = aligns.iter().all(|&a| a == aligns[0]) && aligns[0] > unit as u64;
    sorted.sort_by(|&a, &b| {
        let (ta, tb) = (text(&entries[a]), text(&entries[b]));
        // With one alignment for all, ld first sorts by the length modulo
        // that alignment.
        let align = entries[a].align as usize;
        let by_tail = (ta.len() % align).cmp(&(tb.len() % align));
        let by_text = ta.iter().rev().cmp(tb.iter().rev());
        if one_align { by_tail.then(by_text) } else { by_text }
    });
    let Some(&last) = sorted.last() else { return };
    let mut longer = last;
    for &i in sorted.iter().rev().skip(1) {
        let (e, cmp) = (&entries[longer], &entries[i]);
        let extra = (e.bytes.len() - cmp.bytes.len().min(e.bytes.len())) as u64;
        if e.align >= cmp.align
            && e.bytes.len() > cmp.bytes.len()
            && extra.is_multiple_of(cmp.align)
            && e.bytes.ends_with(&cmp.bytes)
        {
            entries[i].tail_of = Some(longer);
        } else {
            longer = i;
        }
    }
}
// @end
