//! The notes a linker reads and writes: the GNU property note, which says
//! what hardware features the code supports, the build ID, which names one
//! build of a program, and `.note.GNU-stack`, which says whether the code
//! needs an executable stack. Also COMDAT groups, which say which sections
//! to keep only once.

use crate::elf::*;
use crate::object::Object;
use crate::reader::Reader;

// @listing note-constants
/// `n_type` of the GNU property note, and of the build ID note.
pub const NT_GNU_PROPERTY_TYPE_0: u32 = 5;
pub const NT_GNU_BUILD_ID: u32 = 3;
/// The x86 properties whose values are ANDed across the inputs (such as
/// `GNU_PROPERTY_X86_FEATURE_1_AND`, 0xc0000002: bit 0 IBT, bit 1 SHSTK),
/// and those that are ORed.
pub const GNU_PROPERTY_X86_UINT32_AND_LO: u32 = 0xc000_0002;
pub const GNU_PROPERTY_X86_UINT32_AND_HI: u32 = 0xc000_7fff;
pub const GNU_PROPERTY_X86_UINT32_OR_LO: u32 = 0xc000_8000;
pub const GNU_PROPERTY_X86_UINT32_OR_HI: u32 = 0xc000_ffff;
/// `GRP_COMDAT`: keep only one group with this signature.
pub const GRP_COMDAT: u32 = 1;
// @end

// @listing note
/// An ELF note: a 12-byte header (the sizes of the name and the descriptor,
/// and the type), the name "GNU" with its terminator, and the descriptor,
/// each padded to `align`.
pub fn note(kind: u32, desc: &[u8], align: usize) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&4u32.to_le_bytes()); // n_namesz: "GNU\0"
    b.extend_from_slice(&(desc.len() as u32).to_le_bytes());
    b.extend_from_slice(&kind.to_le_bytes());
    b.extend_from_slice(b"GNU\0");
    b.resize(b.len().next_multiple_of(align), 0);
    b.extend_from_slice(desc);
    b.resize(b.len().next_multiple_of(align), 0);
    b
}
// @end

// @listing properties-of
/// The x86 properties in an object's `.note.gnu.property`, as (type,
/// value) pairs, or `None` if it has no such note. Each property is a type,
/// a size and a value, padded to 8 bytes; dowel reads the 4-byte ones.
pub fn properties_of(object: &Object) -> Option<Vec<(u32, u32)>> {
    let (index, _) = object.section(".note.gnu.property")?;
    let data = object.data(index);
    let mut properties = Vec::new();
    let mut r = Reader::new(data);
    // Any note in the section that doesn't parse adds no property.
    let (Ok(namesz), Ok(descsz), Ok(kind)) = (r.u32(), r.u32(), r.u32()) else {
        return Some(properties);
    };
    if kind != NT_GNU_PROPERTY_TYPE_0 || namesz != 4 || r.take(4).is_err() {
        return Some(properties);
    }
    let Ok(desc) = r.take(descsz as usize) else { return Some(properties) };
    let mut r = Reader::new(desc);
    while let (Ok(kind), Ok(size)) = (r.u32(), r.u32()) {
        let Ok(value) = r.take((size as usize).next_multiple_of(8)) else { break };
        if size == 4 {
            let v = u32::from_le_bytes(value[..4].try_into().expect("4 bytes"));
            properties.push((kind, v));
        }
    }
    Some(properties)
}
// @end

// @listing merge-properties
/// The GNU property note of the output, as GNU ld merges the inputs': an
/// AND property survives only if every input has it, with the bits all of
/// them set, and an OR property has the bits any of them set. `None` if no
/// property survives.
pub fn merged_properties(objects: &[Object]) -> Option<Vec<u8>> {
    let mut merged: Option<Vec<(u32, u32)>> = None;
    for object in objects {
        let ours = properties_of(object).unwrap_or_default();
        let Some(so_far) = merged.as_mut() else {
            merged = Some(ours);
            continue;
        };
        let is_and = |k: u32| {
            (GNU_PROPERTY_X86_UINT32_AND_LO..=GNU_PROPERTY_X86_UINT32_AND_HI)
                .contains(&k)
        };
        so_far.retain(|&(k, _)| !is_and(k) || ours.iter().any(|&(o, _)| o == k));
        for (k, v) in so_far.iter_mut() {
            if let Some(&(_, o)) = ours.iter().find(|&&(o, _)| o == *k) {
                *v = if is_and(*k) { *v & o } else { *v | o };
            }
        }
        for &(k, v) in &ours {
            let is_or = (GNU_PROPERTY_X86_UINT32_OR_LO
                ..=GNU_PROPERTY_X86_UINT32_OR_HI)
                .contains(&k);
            if is_or && !so_far.iter().any(|&(s, _)| s == k) {
                so_far.push((k, v));
            }
        }
    }
    let mut properties = merged?;
    properties.sort();
    if properties.is_empty() {
        return None;
    }
    let mut desc = Vec::new();
    for (kind, value) in properties {
        desc.extend_from_slice(&kind.to_le_bytes());
        desc.extend_from_slice(&4u32.to_le_bytes());
        desc.extend_from_slice(&value.to_le_bytes());
        desc.extend_from_slice(&[0; 4]); // padding to 8 bytes
    }
    Some(note(NT_GNU_PROPERTY_TYPE_0, &desc, 8))
}
// @end

// @listing executable-stack
/// Whether the program needs an executable stack, as GNU ld judges it: an
/// object says it doesn't with an empty `.note.GNU-stack` section, and one
/// without that section, such as most hand-written assembly, is taken to
/// need one.
pub fn executable_stack(objects: &[Object]) -> bool {
    objects.iter().any(|o| match o.section(".note.GNU-stack") {
        Some((_, s)) => s.flags & SHF_EXECINSTR != 0,
        None => true,
    })
}
// @end

// @listing discarded
/// The sections each object loses to COMDAT groups: `discarded[file][index]`
/// is true for a member of a group whose signature an earlier group, in
/// link-line order, already had. Each group is kept or dropped whole.
pub fn discarded_sections(objects: &[Object]) -> Vec<Vec<bool>> {
    let mut seen: Vec<String> = Vec::new();
    let mut discarded = Vec::new();
    for object in objects {
        let mut dropped = vec![false; object.sections.len()];
        for (index, s) in object.sections.iter().enumerate() {
            if s.kind != SHT_GROUP {
                continue;
            }
            let words: Vec<u32> = object
                .data(index)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&w| u32::from_le_bytes(w))
                .collect();
            // The signature is the name of symbol sh_info.
            let signature =
                object.symbols.get(s.info as usize).map(|s| s.name.clone());
            let (Some(&flags), Some(signature)) = (words.first(), signature) else {
                continue;
            };
            if flags & GRP_COMDAT == 0 {
                continue;
            }
            if seen.contains(&signature) {
                for &member in &words[1..] {
                    if let Some(d) = dropped.get_mut(member as usize) {
                        *d = true;
                    }
                }
            } else {
                seen.push(signature);
            }
        }
        discarded.push(dropped);
    }
    discarded
}
// @end

// @listing sha1
// @unprinted a textbook SHA-1; Chapter 12 has readers copy it
/// The SHA-1 hash of `data` (FIPS 180-4), which GNU ld's `--build-id`
/// uses by default.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] =
        [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes(word.try_into().expect("4 bytes"));
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5a82_7999),
                20..40 => (b ^ c ^ d, 0x6ed9_eba1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t.wrapping_add(word));
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}
// @end
