//! Layout: which output section each input section goes to, in what order,
//! and at what address and file offset, and the segments that map them.

use crate::dynamic::DYNAMIC_HEADERS;
use crate::dynlink::{MADE, Made};
use crate::eh_frame::{EhFrames, edit_eh_frames};
use crate::elf::*;
use crate::error::{Error, Result};
use crate::merge::Merged;
use crate::object::{Object, Section, Segment};
use crate::resolve::{Definition, Symbols};
use crate::tls::{is_tls_bss, memory_size};
use crate::write::align_up;
use std::collections::HashMap;

// @listing constants
/// The address of the first byte of the file in memory, GNU ld's default
/// for x86-64 executables.
pub const BASE: u64 = 0x40_0000;
/// The page size: each segment starts on a page of its own, so that the
/// kernel can give each one its own permissions.
pub const PAGE: u64 = 0x1000;
/// The most memory an executable may span. Code compiled for the default
/// (small) code model reaches everything through 32-bit fields, so a
/// program at 0x400000 can't use more than 2 GiB anyway, and the limit keeps
/// every sum of sizes and alignments far from overflowing a `u64`.
pub const LIMIT: u64 = 1 << 31;
// @end

// @listing class
/// The four groups of output sections, in address order. Each becomes one
/// `PT_LOAD` segment, with the permissions named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// R: the ELF header, the program headers and any notes.
    Headers,
    /// R X: code.
    Code,
    /// R: constants and unwinding tables.
    ReadOnly,
    /// R W: variables, initialized and then zeroed.
    Writable,
}

impl Class {
    fn flags(self) -> u32 {
        match self {
            Class::Headers | Class::ReadOnly => PF_R,
            Class::Code => PF_R | PF_X,
            Class::Writable => PF_R | PF_W,
        }
    }
}
// @end

// @listing output-name
/// The output section GNU ld's default linker script puts input section
/// `name` into: `.text.startup` goes to `.text`, `.rodata.str1.1` to
/// `.rodata`. A name the script doesn't mention keeps its own output
/// section, which ld calls an orphan.
pub fn output_name(name: &str) -> &str {
    const PREFIXES: [&str; 9] = [
        ".text",
        ".rodata",
        ".data.rel.ro",
        ".data",
        ".bss",
        ".tdata",
        ".tbss",
        ".init_array",
        ".fini_array",
    ];
    // @hide
    // The old names for the arrays, which ld's script puts in them too.
    for (old, new) in [(".ctors", ".init_array"), (".dtors", ".fini_array")] {
        if name == old || name.strip_prefix(old).is_some_and(|r| r.starts_with('.')) {
            return new;
        }
    }
    // @show
    for prefix in PREFIXES {
        if name == prefix
            || name.strip_prefix(prefix).is_some_and(|r| r.starts_with('.'))
        {
            return prefix;
        }
    }
    name
}

/// Whether input section `s` goes into the executable at all. Sections that
/// are not loaded into memory (`.comment`, `.symtab`, debugging
/// information) are dropped, and so are those marked `SHF_EXCLUDE`.
pub fn is_kept(s: &Section) -> bool {
    s.flags & SHF_ALLOC != 0 && s.flags & SHF_EXCLUDE == 0 && s.kind != SHT_GROUP
}
// @end

// @listing rank
/// Where output section `name` goes: its segment, and its position among
/// that segment's sections, in the order of GNU ld's default script. Within
/// a segment, sections with no file contents (`SHT_NOBITS`) come last.
fn rank(name: &str, kind: u32, flags: u64) -> (Class, bool, u32) {
    let (class, n) = class_and_order(name, kind, flags);
    // @hide
    // .tbss takes no memory, so it keeps its place (Chapter 16).
    let kind = if flags & SHF_TLS != 0 { SHT_PROGBITS } else { kind };
    // .interp comes first of all (Chapter 23).
    let n = if class == Class::Headers && name != ".interp" { n + 1 } else { n };
    // .plt.got follows .plt (Chapter 24).
    let n = if name == ".plt.got" { 1 } else { n };
    // @show
    (class, kind == SHT_NOBITS, n)
}

fn class_and_order(name: &str, kind: u32, flags: u64) -> (Class, u32) {
    // @hide
    // The tables a dynamic linker reads come after the notes (Part V).
    if let Some(n) = DYNAMIC_HEADERS.iter().position(|&k| k == name) {
        return (Class::Headers, 10 + n as u32);
    }
    if name == ".interp" {
        return (Class::Headers, 0); // before the notes (Chapter 23)
    }
    // @show
    if kind == SHT_NOTE {
        // ld 2.40 puts the property note first.
        let known = [".note.gnu.property", ".note.gnu.build-id"];
        return (
            Class::Headers,
            known.iter().position(|&k| k == name).unwrap_or(2) as u32,
        );
    }
    if flags & SHF_EXECINSTR != 0 {
        let known = [".init", ".plt", ".text", ".fini"];
        return (
            Class::Code,
            known.iter().position(|&k| k == name).unwrap_or(4) as u32,
        );
    }
    if flags & SHF_WRITE == 0 {
        let known = [".rodata", ".eh_frame_hdr", ".eh_frame"];
        let n = known.iter().position(|&k| k == name).unwrap_or(3);
        // @hide
        // A read-only orphan follows .rodata, as in ld (Challenge 6.2), which
        // Chapter 15's `items` needs.
        let n = match n {
            0 => 0, // .rodata
            3 => 1, // an orphan
            n => n + 1,
        };
        // @show
        return (Class::ReadOnly, n as u32);
    }
    let known = [
        ".tdata",
        ".tbss",
        ".preinit_array",
        ".init_array",
        ".fini_array",
        ".data.rel.ro",
        ".dynamic",
        ".got",
        ".got.plt",
        ".data",
        "",
        ".bss",
    ];
    let other = if kind == SHT_NOBITS { 12 } else { 10 }; // orphans
    (Class::Writable, known.iter().position(|&k| k == name).unwrap_or(other) as u32)
}

/// The order of input sections within `.text`, from the default script:
/// code the compiler marked as rarely run, then exit-time, then startup-
/// time, then hot code, and then everything else in link-line order.
fn text_rank(name: &str) -> u32 {
    let is = |group: &str| name == group || name.starts_with(&format!("{group}."));
    if is(".text.unlikely")
        || (name.starts_with(".text.") && name.ends_with("_unlikely"))
    {
        0
    } else if is(".text.exit") {
        1
    } else if is(".text.startup") {
        2
    } else if is(".text.hot") {
        3
    } else if name.starts_with(".text.sorted.") {
        4
    } else {
        5
    }
}
// @end

// @listing init-priority
/// The order of input sections within `.init_array` and `.fini_array`:
/// those with a priority in their name, `.init_array.00101` for a
/// constructor with priority 101, by priority, and then the rest, in
/// link-line order (`SORT_BY_INIT_PRIORITY` in the default script). The
/// old `.ctors.N` and `.dtors.N` count the other way, from 65535.
fn init_priority(name: &str) -> u32 {
    let number = |prefix: &str| name.strip_prefix(prefix)?.parse::<u32>().ok();
    let priority = number(".init_array.").or(number(".fini_array."));
    let old =
        number(".ctors.").or(number(".dtors.")).map(|n| 65535u32.saturating_sub(n));
    priority.or(old).unwrap_or(u32::MAX)
}
// @end

// @listing output-section
/// What an output section is made of: input sections, and COMMON symbols
/// that the linker allocates in `.bss`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Section `index` of input `file`.
    Input { file: usize, index: usize },
    /// The COMMON symbol `globals[global]`.
    Common { global: usize },
    // @hide
    /// Something the linker makes itself (Chapters 22 and 24).
    Made(Made),
    // @show
}

/// One section of the executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputSection {
    pub name: String,
    pub kind: u32,
    pub flags: u64,
    pub align: u64,
    pub entsize: u64,
    pub size: u64,
    /// Set by `assign_addresses`.
    pub addr: u64,
    pub offset: u64,
    /// The pieces, each with its offset from the start of the section.
    pub pieces: Vec<(Piece, u64)>,
    // @hide
    /// The output section the header's `sh_link` names, and its `sh_info`,
    /// for the dynamic linker's tables (Part V).
    pub link: Option<&'static str>,
    pub info: u32,
    /// Whether the section gets a header and a place even when empty, as
    /// a static PIE's `.eh_frame` does (Chapter 21).
    pub keep: bool,
    /// The output section the header's `sh_info` names, if any:
    /// `.rela.plt`'s names `.got.plt` (Chapter 24).
    pub info_link: Option<&'static str>,
    // @show
}

impl OutputSection {
    /// An output section with nothing in it yet.
    pub fn new(name: &str, kind: u32, flags: u64) -> OutputSection {
        OutputSection {
            name: name.to_string(),
            kind,
            flags,
            align: 1,
            entsize: 0,
            size: 0,
            addr: 0,
            offset: 0,
            pieces: Vec::new(),
            // @hide
            link: None,
            info: 0,
            keep: false,
            info_link: None,
            // @show
        }
    }

    /// Appends a piece of `size` bytes aligned to `align`.
    fn append(&mut self, piece: Piece, size: u64, align: u64) {
        let at = align_up(self.size, align);
        self.pieces.push((piece, at));
        self.size = at + size;
        self.align = self.align.max(align);
    }

    pub(crate) fn class(&self) -> Class {
        rank(&self.name, self.kind, self.flags).0
    }
}

/// Where everything goes in the executable.
#[derive(Debug)]
pub struct Layout {
    /// The output sections, in address order once `assign_addresses` has run.
    pub sections: Vec<OutputSection>,
    /// The program headers: one `PT_LOAD` per class that has contents, then
    /// `PT_GNU_STACK`. Set by `assign_addresses`.
    pub segments: Vec<Segment>,
    /// The size of the file up to the end of the last section's contents.
    pub file_size: u64,
    /// `placed[file][index]`: the output section and offset within it of
    /// input section `index` of `file`, or `None` if it was dropped.
    placed: Vec<Vec<Option<(usize, u64)>>>,
    /// `commons[global]`: the same, for COMMON symbols.
    commons: Vec<Option<(usize, u64)>>,
    // @hide
    /// The mergeable sections, merged (Chapter 11).
    pub merged: Merged,
    /// The address the data segment starts at, or would if it had
    /// anything in it (Chapter 15).
    pub data_base: u64,
    /// The `.eh_frame` sections, edited (Chapter 18).
    pub eh_frames: EhFrames,
    /// The address of the file's first byte: `BASE`, or 0 for a
    /// position-independent executable (Chapter 21).
    pub base: u64,
    /// Where each piece the linker made went (Chapters 22 and 24).
    pub made: HashMap<Made, (usize, u64)>,
    // @show
    /// Whether GNU ld would lay the data segment out for RELRO even with no
    /// RELRO sections: it does whenever an input has `.eh_frame` (see
    /// `relro`).
    eh_frame: bool,
}
// @end

impl Layout {
    // @listing new
    /// Groups the kept input sections of `objects` into output sections,
    /// and allocates the COMMON symbols at the end of `.bss`.
    pub fn new(objects: &[Object], symbols: &Symbols) -> Result<Layout> {
        // @hide
        let merged = Merged::new(objects, &symbols.discarded);
        // @show
        let mut inputs = Vec::new(); // (output name, file, index)
        for (file, object) in objects.iter().enumerate() {
            for (index, s) in object.sections.iter().enumerate() {
                if !is_kept(s) {
                    continue;
                }
                // @hide
                if merged.section(file, index).is_some_and(|m| !m.kept) {
                    continue; // every entry is stored by another section
                }
                if symbols.is_discarded(file, index) || s.name == ".note.gnu.property"
                {
                    continue; // a duplicate group, or a note the linker rewrites
                }
                // @show
                if s.size > LIMIT || s.align > LIMIT {
                    return Err(Error::Unsupported(format!(
                        "{}: section {} of {:#x} bytes aligned to {:#x}: dowel's \
                         executables span at most {LIMIT:#x} bytes",
                        object.name, s.name, s.size, s.align
                    )));
                }
                inputs.push((output_name(&s.name), file, index));
            }
        }
        // A stable sort: within each rank, link-line order.
        inputs.sort_by_key(|&(out, file, index)| {
            if out == ".text" {
                text_rank(&objects[file].sections[index].name)
            // @hide
            } else if out == ".init_array" || out == ".fini_array" {
                init_priority(&objects[file].sections[index].name) // Chapter 15
            } else if out == ".data.rel.ro" {
                // The default script takes .data.rel.ro.local* first (found
                // linking Lua, Chapter 20).
                let name = &objects[file].sections[index].name;
                u32::from(!name.starts_with(".data.rel.ro.local"))
            // @show
            } else {
                0
            }
        });
        // @hide
        let eh_frames = edit_eh_frames(objects, symbols, &inputs); // Chapter 18
        // @show
        let mut layout = Layout {
            sections: Vec::new(),
            segments: Vec::new(),
            file_size: 0,
            placed: objects.iter().map(|o| vec![None; o.sections.len()]).collect(),
            commons: vec![None; symbols.globals.len()],
            // @hide
            merged,
            data_base: 0,
            eh_frames,
            base: BASE,
            made: HashMap::new(),
            // @show
            eh_frame: inputs.iter().any(|&(_, file, index)| {
                let s = &objects[file].sections[index];
                s.name == ".eh_frame" && s.size > 0
            }),
        };
        for (out, file, index) in inputs {
            let s = &objects[file].sections[index];
            let o = layout.output(out, s.kind, s.flags, s.entsize);
            let section = &mut layout.sections[o];
            // @hide
            if let Some(m) = layout.merged.section(file, index) {
                // A merged section takes the size of what it still stores.
                let size = m.contents.len() as u64;
                section.append(Piece::Input { file, index }, size, s.align);
                let at = section.pieces.last().expect("just appended").1;
                layout.placed[file][index] = Some((o, at));
                continue;
            }
            if let Some(e) = layout.eh_frames.section(file, index) {
                // An edited .eh_frame takes its edited size (Chapter 18).
                section.append(Piece::Input { file, index }, e.size, s.align);
                let at = section.pieces.last().expect("just appended").1;
                layout.placed[file][index] = Some((o, at));
                continue;
            }
            // @show
            section.append(Piece::Input { file, index }, s.size, s.align);
            let at = section.pieces.last().expect("just appended").1;
            layout.placed[file][index] = Some((o, at));
        }
        // @end
        // @listing new-commons
        for (global, g) in symbols.globals.iter().enumerate() {
            if let Definition::Common { size, align, .. } = g.definition {
                if size > LIMIT || align > LIMIT {
                    return Err(Error::Unsupported(format!(
                        "COMMON symbol {} of {size:#x} bytes aligned to {align:#x}",
                        g.name
                    )));
                }
                let o = layout.output(".bss", SHT_NOBITS, SHF_ALLOC | SHF_WRITE, 0);
                layout.sections[o].append(Piece::Common { global }, size, align);
                let at = layout.sections[o].pieces.last().expect("just appended").1;
                layout.commons[global] = Some((o, at));
            }
        }
        Ok(layout)
    }
    // @end

    // @listing output
    /// The index of output section `name`, which an input section of type
    /// `kind` with `flags` and `entsize` is going into, created if this is
    /// its first input. The output section takes the type of its inputs if
    /// they agree, and their flags, but `SHF_MERGE` and `SHF_STRINGS` only
    /// if every input has them.
    fn output(&mut self, name: &str, kind: u32, flags: u64, entsize: u64) -> usize {
        // @hide
        // ld gives the arrays their types whatever went into them.
        let (kind, entsize) = match name {
            ".init_array" => (SHT_INIT_ARRAY, 8),
            ".fini_array" => (SHT_FINI_ARRAY, 8),
            _ => (kind, entsize),
        };
        // @show
        let Some(i) = self.sections.iter().position(|o| o.name == name) else {
            let mut o = OutputSection::new(name, kind, flags);
            o.entsize = entsize;
            self.sections.push(o);
            return self.sections.len() - 1;
        };
        let o = &mut self.sections[i];
        let mixed = o.kind != kind;
        // @hide
        // Clang's .eh_frame and GCC's together: the first one's type wins
        // (Chapter 18).
        let mixed = mixed && ![o.kind, kind].contains(&SHT_X86_64_UNWIND);
        // @show
        if mixed {
            o.kind = SHT_PROGBITS;
        }
        let merge = SHF_MERGE | SHF_STRINGS;
        if o.flags & merge != flags & merge || o.entsize != entsize {
            o.flags &= !merge;
            o.entsize = 0;
        }
        o.flags |= flags & (SHF_WRITE | SHF_ALLOC | SHF_EXECINSTR | SHF_TLS);
        i
    }

    /// Adds an output section the linker makes itself, such as the GOT, in
    /// its place in the order. Call before `assign_addresses`.
    pub fn add_section(&mut self, section: OutputSection) -> usize {
        self.sections.push(section);
        self.sections.len() - 1
    }
    // @end

    // @listing assign
    /// Sorts the output sections into their order and gives each an
    /// address and a file offset, and builds the segments that map them.
    /// Every segment starts on a page of its own. The code and the
    /// constants are at `BASE` plus their file offset; the data segment is
    /// placed by GNU ld's rules for it (`place_data`).
    pub fn assign_addresses(&mut self) -> Result<()> {
        self.sort();
        // @hide
        self.align_tls(); // Chapter 16
        // @show
        let present = |class| {
            let there = |s: &OutputSection| s.size > 0;
            // @hide
            let there = |s: &OutputSection| there(s) || s.keep; // Chapter 21
            // @show
            self.sections.iter().any(|s| there(s) && s.class() == class)
        };
        let classes: Vec<Class> = [Class::Code, Class::ReadOnly, Class::Writable]
            .into_iter()
            .filter(|&c| present(c))
            .collect();
        // One PT_LOAD for the headers, one per class, and PT_GNU_STACK.
        let mut phnum = 1 + classes.len() as u64 + 1;
        // @hide
        // ld makes PT_GNU_RELRO only for RELRO sections in the file: not
        // for a lone .tbss (Chapter 16).
        let in_file = |s: &OutputSection| s.size > 0 && s.kind != SHT_NOBITS;
        let relro_sections =
            self.sections.iter().any(|s| Self::is_relro(&s.name) && in_file(s));
        phnum += self.note_runs().len() as u64 + relro_sections as u64;
        phnum += self.output_section(".note.gnu.property").is_some_and(|s| s.size > 0)
            as u64;
        phnum += self.tls_segment().is_some() as u64; // PT_TLS (Chapter 16)
        phnum += self.output_section(".dynamic").is_some() as u64; // Part V
        phnum += 2 * self.output_section(".interp").is_some() as u64; // PHDR, INTERP
        // @show
        let mut offset = EHDR_SIZE + phnum * PHDR_SIZE;
        let base = BASE;
        // @hide
        let base = base - BASE + self.base; // 0 for a PIE (Chapter 21)
        // @show
        offset = self.place(Class::Headers, 0, offset, base);
        for class in [Class::Code, Class::ReadOnly] {
            if classes.contains(&class) {
                let start = align_up(offset, PAGE);
                offset = self.place(class, start, start, base);
            } else {
                self.place(class, offset, offset, base); // empty sections, if any
            }
        }
        offset = self.place_data(offset, classes.contains(&Class::ReadOnly));
        self.file_size = offset;
        // @hide
        self.add_note_segments();
        // @show
        self.segments.push(Segment {
            kind: PT_GNU_STACK,
            flags: PF_R | PF_W,
            offset: 0,
            vaddr: 0,
            filesz: 0,
            memsz: 0,
            align: 16,
        });
        // @hide
        self.add_relro_segment();
        self.add_interp_segments(); // Chapter 23
        // @show
        let end = self.sections.iter().map(|s| s.addr + s.size).max().unwrap_or(base);
        if end - base > LIMIT {
            return Err(Error::Unsupported(format!(
                "the executable would span {:#x} bytes, more than {LIMIT:#x}",
                end - base
            )));
        }
        Ok(())
    }
    // @end

    // @listing place
    /// Places the sections of `class` and adds their segment, which starts
    /// at file offset `start`; the sections start at file offset `offset`,
    /// and each one's address is its offset plus `bias`. Returns the file
    /// offset after them. A `SHT_NOBITS` section takes addresses but no
    /// file space, so it must come after all the others in its class.
    fn place(&mut self, class: Class, start: u64, mut offset: u64, bias: u64) -> u64 {
        let mut end = bias + offset; // the address after the last section
        let mut any = false;
        let mut contents = false;
        // @hide
        // After the RELRO sections, ld's script sets `.` to where RELRO
        // must end, DATA_SEGMENT_RELRO_END, which alignment may have put
        // past the last of them (Chapter 21).
        let relro_dot = class == Class::Writable && self.relro();
        let reserved = self.got_plt_reserved();
        let (mut seen_relro, mut past_relro) = (false, false);
        // @show
        for s in self.sections.iter_mut().filter(|s| s.class() == class) {
            // @hide
            if relro_dot && seen_relro && !past_relro && !Self::is_relro(&s.name) {
                past_relro = true;
                end = align_up(end + reserved, PAGE) - reserved;
            }
            seen_relro |= Self::is_relro(&s.name) && s.size > 0;
            // @show
            if s.size == 0 {
                // An empty section takes no space, but symbols may point at it.
                (s.addr, s.offset) = (end, offset);
                // @hide
                if s.keep {
                    // It makes a segment, aligned (Chapter 21).
                    offset = align_up(offset, s.align);
                    (s.addr, s.offset) = (bias + offset, offset);
                    (end, any, contents) = (s.addr, true, true);
                }
                // @show
                continue;
            }
            // @hide
            if is_tls_bss(s) {
                // .tbss takes no memory: what follows it overlaps it, from
                // its aligned start.
                (s.addr, s.offset) = (align_up(end, s.align), offset);
                (end, any) = (s.addr, true);
                continue; // Chapter 16
            }
            // @show
            if s.kind == SHT_NOBITS {
                s.addr = align_up(end, s.align);
                s.offset = offset;
                // @hide
                if s.name == ".bss" {
                    // ld's script ends .bss on a multiple of 8.
                    s.size = align_up(s.addr + s.size, 8) - s.addr;
                }
                // @show
            } else {
                // @hide
                offset = offset.max(end - bias); // past .tbss's alignment
                // @show
                assert!(end == bias + offset, "a section with contents after .bss");
                offset = align_up(offset, s.align);
                (s.addr, s.offset) = (bias + offset, offset);
                offset += s.size;
                contents = true;
            }
            end = s.addr + s.size;
            any = true;
        }
        if any || class == Class::Headers {
            // A segment with nothing in the file gets ld's "meaningless"
            // offset: the address modulo the page size.
            let vaddr = bias + start;
            // @hide
            // It starts at its first section, which alignment may have put
            // after where `.` was (the data segment without RELRO).
            let first =
                self.sections.iter().find(|s| s.class() == class && s.size > 0);
            let (start, vaddr) = match first {
                Some(s) if class != Class::Headers => (s.offset.max(start), s.addr),
                _ => (start, vaddr),
            };
            // @show
            let file_offset = if contents || class == Class::Headers {
                start
            } else {
                vaddr % PAGE
            };
            self.segments.push(Segment {
                kind: PT_LOAD,
                flags: class.flags(),
                offset: file_offset,
                vaddr,
                filesz: offset - start,
                memsz: end - vaddr,
                align: PAGE,
            });
        }
        offset
    }
    // @end

    // @listing relro
    /// The output sections GNU ld's script puts between `DATA_SEGMENT_ALIGN`
    /// and `DATA_SEGMENT_RELRO_END`, which a dynamic linker makes read-only
    /// once it has relocated them ("relocation read-only").
    pub(crate) fn is_relro(name: &str) -> bool {
        const RELRO: [&str; 8] = [
            ".tdata",
            ".tbss",
            ".preinit_array",
            ".init_array",
            ".fini_array",
            ".data.rel.ro",
            ".dynamic",
            ".got",
        ];
        RELRO.contains(&name)
    }

    /// Whether ld lays the data segment out for RELRO: if it has a RELRO
    /// section with something in it, or, by a quirk of ld's search for
    /// them, if any input has `.eh_frame`.
    fn relro(&self) -> bool {
        self.eh_frame
            || self.sections.iter().any(|s| Self::is_relro(&s.name) && s.size > 0)
    }

    /// Places the data segment as GNU ld's `DATA_SEGMENT_ALIGN` does. It
    /// starts on the page after the constants (or the code), at the same
    /// offset within its page as where they end, so the two share a page
    /// of the file but not of memory. With RELRO it starts at a page
    /// boundary instead, and then moves up so that the RELRO sections end
    /// on one, so that the kernel can protect them by the page. Without,
    /// it moves down to a page boundary if that saves a page. Returns the
    /// file offset after the segment.
    fn place_data(&mut self, offset: u64, read_only: bool) -> u64 {
        let writable = |s: &OutputSection| s.class() == Class::Writable && s.size > 0;
        if !self.sections.iter().any(writable) {
            let base = BASE;
            // @hide
            let base = base - BASE + self.base; // 0 for a PIE (Chapter 21)
            // @show
            self.place(Class::Writable, offset, offset, base); // empty sections
            // @hide
            let last = self.segments.last().expect("the headers' segment");
            self.data_base = align_up(last.vaddr + last.memsz, PAGE);
            // @show
            return offset;
        }
        let last = self.segments.last().expect("the headers' segment");
        let mut dot = last.vaddr + last.memsz;
        if !read_only {
            dot = align_up(dot, PAGE);
        }
        let aligned = align_up(dot, PAGE);
        let relro = self.relro();
        let base = if relro { aligned } else { aligned + dot % PAGE };
        let mut end = self.place_writable(offset, base);
        let mut moved = base;
        if relro && let Some(relro_end) = self.relro_end() {
            // Move the RELRO sections up, last first, so that they end at
            // the page boundary; the rest follow them.
            moved = align_up(relro_end, PAGE) - self.got_plt_reserved();
            for s in self.sections.iter().rev().filter(|s| Self::is_relro(&s.name)) {
                if s.size > 0 {
                    let size = s.size;
                    // @hide
                    // `.tbss` takes no memory (Chapter 16).
                    let size = size.min(memory_size(s));
                    // @show
                    moved = (moved - size) & !(s.align.max(1) - 1);
                }
            }
        } else if !relro {
            let ends =
                self.sections.iter().filter(|s| writable(s)).map(|s| s.addr + s.size);
            let data_end = align_up(ends.max().expect("one at least"), 8);
            let (first, last) = (base.wrapping_neg() % PAGE, data_end % PAGE);
            let pages_differ = base / PAGE != data_end / PAGE;
            if first != 0 && last != 0 && pages_differ && first + last <= PAGE {
                moved = aligned; // a page saved
            }
        }
        if moved != base {
            self.segments.pop();
            end = self.place_writable(offset, moved);
        }
        // @hide
        self.data_base = moved;
        // @show
        end
    }

    /// Places the data segment at address `base`, at the first file offset
    /// from `offset` on that is `base` modulo the page size, as `mmap`
    /// requires. Returns the file offset after it: `offset` itself if the
    /// segment has nothing in the file.
    fn place_writable(&mut self, offset: u64, base: u64) -> u64 {
        let start = offset + (base.wrapping_sub(offset) & (PAGE - 1));
        let end = self.place(Class::Writable, start, start, base - start);
        if end == start { offset } else { end }
    }

    /// The address where the RELRO sections end, plus the part of
    /// `.got.plt` that is RELRO too, or `None` if there are none.
    fn relro_end(&self) -> Option<u64> {
        let relro =
            self.sections.iter().filter(|s| Self::is_relro(&s.name) && s.size > 0);
        let end = relro.map(|s| s.addr + s.size).max();
        // @hide
        // `.tbss` takes no memory, and what follows it overlaps it (Chapter 16).
        let relro =
            self.sections.iter().filter(|s| Self::is_relro(&s.name) && s.size > 0);
        let end = end.and(relro.map(|s| s.addr + memory_size(s)).max());
        // @show
        end.map(|end| end + self.got_plt_reserved())
    }

    /// The reserved entries at the start of `.got.plt`, which ld's script
    /// counts as RELRO: 24 bytes, if there is a `.got.plt`.
    fn got_plt_reserved(&self) -> u64 {
        let size = self.output_section(".got.plt").map_or(0, |s| s.size);
        if size >= 24 { 24 } else { 0 }
    }
    // @end

    // @listing note-segments
    /// The runs of adjacent note sections with the same alignment: each
    /// becomes one `PT_NOTE`, as GNU ld makes them.
    fn note_runs(&self) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for (i, s) in self.sections.iter().enumerate() {
            if s.kind != SHT_NOTE || s.size == 0 {
                continue;
            }
            match runs.last_mut() {
                Some((_, end))
                    if *end == i && self.sections[i - 1].align == s.align =>
                {
                    *end = i + 1;
                }
                _ => runs.push((i, i + 1)),
            }
        }
        runs
    }

    /// Adds a `PT_NOTE` for each run of notes, and a `PT_GNU_PROPERTY` for
    /// the GNU property note.
    fn add_note_segments(&mut self) {
        // @hide
        self.add_dynamic_segment(); // Part V
        // @show
        for (first, end) in self.note_runs() {
            let (s, last) = (&self.sections[first], &self.sections[end - 1]);
            self.segments.push(Segment {
                kind: PT_NOTE,
                flags: PF_R,
                offset: s.offset,
                vaddr: s.addr,
                filesz: last.offset + last.size - s.offset,
                memsz: last.addr + last.size - s.addr,
                align: s.align,
            });
        }
        // @hide
        self.add_tls_segment(); // Chapter 16
        // @show
        if let Some(s) = self.output_section(".note.gnu.property")
            && s.size > 0
        {
            let (offset, vaddr, size, align) = (s.offset, s.addr, s.size, s.align);
            self.segments.push(Segment {
                kind: PT_GNU_PROPERTY,
                flags: PF_R,
                offset,
                vaddr,
                filesz: size,
                memsz: size,
                align,
            });
        }
    }

    /// Adds `PT_GNU_RELRO`, from the first RELRO section to the page
    /// boundary after the last, if there are any.
    fn add_relro_segment(&mut self) {
        let Some(end) = self.relro_end() else { return };
        let first =
            self.sections.iter().find(|s| Self::is_relro(&s.name) && s.size > 0);
        let first = first.expect("relro_end found one");
        let size = align_up(end, PAGE) - first.addr;
        let in_file = size;
        // @hide
        // None at all for a lone .tbss, which isn't in the file; and only
        // as much of it as is in the file, which, with nothing after
        // .tdata and .tbss, is less (Chapter 16).
        if !self
            .sections
            .iter()
            .any(|s| Self::is_relro(&s.name) && s.size > 0 && s.kind != SHT_NOBITS)
        {
            return;
        }
        let load = self.segments.iter().find(|p| {
            p.kind == PT_LOAD
                && p.vaddr <= first.addr
                && first.addr < p.vaddr + p.memsz
        });
        let in_file =
            in_file.min(load.map_or(size, |p| p.offset + p.filesz - first.offset));
        // @show
        self.segments.push(Segment {
            kind: PT_GNU_RELRO,
            flags: PF_R,
            offset: first.offset,
            vaddr: first.addr,
            filesz: in_file,
            memsz: size,
            align: 1,
        });
    }
    // @end

    // @listing sort
    /// Puts the output sections in address order: by class, then by rank,
    /// then in the order they were created.
    fn sort(&mut self) {
        let mut order: Vec<usize> = (0..self.sections.len()).collect();
        order.sort_by_key(|&i| {
            let s = &self.sections[i];
            rank(&s.name, s.kind, s.flags)
        });
        // Renumber the placements to match.
        let mut new_index = vec![0; order.len()];
        for (new, &old) in order.iter().enumerate() {
            new_index[old] = new;
        }
        let renumber = |p: &mut Option<(usize, u64)>| {
            if let Some((o, _)) = p {
                *o = new_index[*o];
            }
        };
        self.placed.iter_mut().flatten().for_each(renumber);
        self.commons.iter_mut().for_each(renumber);
        // @hide
        for (o, _) in self.made.values_mut() {
            *o = new_index[*o];
        }
        // @show
        let mut sections: Vec<Option<OutputSection>> =
            self.sections.drain(..).map(Some).collect();
        self.sections =
            order.iter().map(|&i| sections[i].take().expect("once")).collect();
    }
    // @end

    // @listing queries
    /// The output section called `name`.
    pub fn output_section(&self, name: &str) -> Option<&OutputSection> {
        self.sections.iter().find(|s| s.name == name)
    }

    /// The address of input section `index` of `file`, if it was kept.
    pub fn input_address(&self, file: usize, index: usize) -> Option<u64> {
        let (o, at) = self.placed[file][index]?;
        Some(self.sections[o].addr + at)
    }

    /// The file offset of input section `index` of `file`, if it was kept.
    pub fn input_offset(&self, file: usize, index: usize) -> Option<u64> {
        let (o, at) = self.placed[file][index]?;
        Some(self.sections[o].offset + at)
    }

    /// The output section input section `index` of `file` went into, if it
    /// was kept.
    pub fn output_of(&self, file: usize, index: usize) -> Option<usize> {
        // @hide
        if let Some(((f, i), _)) = self.merged.place_of(file, index, 0) {
            return self.placed[f][i].map(|(o, _)| o); // where its entries went
        }
        // @show
        self.placed[file][index].map(|(o, _)| o)
    }

    /// The output section the COMMON symbol `globals[global]` went into.
    pub fn common_output(&self, global: usize) -> Option<usize> {
        self.commons[global].map(|(o, _)| o)
    }

    /// The index of the output section called `name`.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.sections.iter().position(|s| s.name == name)
    }

    // @hide
    /// The address of a piece the linker made (Chapters 22 and 24).
    pub fn made_address(&self, made: Made) -> Option<u64> {
        let &(o, at) = self.made.get(&made)?;
        Some(self.sections[o].addr + at)
    }

    /// The output section a piece the linker made is in.
    pub fn made_output(&self, made: Made) -> Option<usize> {
        self.made.get(&made).map(|&(o, _)| o)
    }
    // @show

    /// The address the COMMON symbol `globals[global]` was given.
    pub fn common_address(&self, global: usize) -> Option<u64> {
        let (o, at) = self.commons[global]?;
        Some(self.sections[o].addr + at)
    }
    // @end
}

// @listing insert-made
impl Layout {
    /// Puts a piece the linker makes, `size` bytes aligned to `align`,
    /// into output section `name` (made if need be, with `kind` and
    /// `flags`), after the pieces of the first input file, as GNU ld makes
    /// it a section of that file. The pieces after it move up.
    pub(crate) fn insert_made(
        &mut self,
        (name, kind, flags): (&str, u32, u64),
        made: Made,
        extent: &dyn Fn(&Layout, Piece) -> (u64, u64),
        before: &dyn Fn(Piece) -> bool,
    ) {
        let o = match self.index_of(name) {
            Some(o) => o,
            None => self.add_section(OutputSection::new(name, kind, flags)),
        };
        let mut pieces: Vec<Piece> =
            self.sections[o].pieces.iter().map(|&(p, _)| p).collect();
        let after = pieces
            .iter()
            .rposition(|&p| {
                before(p)
                    || matches!(p, Piece::Input { file: 0, .. } | Piece::Made(_))
            })
            .map_or(0, |i| i + 1);
        pieces.insert(after, Piece::Made(made));
        self.rebuild(o, &pieces, extent);
    }

    /// Lays out output section `o` again with `pieces`, whose sizes and
    /// alignments `extent` gives.
    pub(crate) fn rebuild(
        &mut self,
        o: usize,
        pieces: &[Piece],
        extent: &dyn Fn(&Layout, Piece) -> (u64, u64),
    ) {
        let extents: Vec<(u64, u64)> =
            pieces.iter().map(|&p| extent(self, p)).collect();
        let section = &mut self.sections[o];
        (section.size, section.pieces) = (0, Vec::new());
        for (&piece, &(size, align)) in pieces.iter().zip(&extents) {
            section.append(piece, size, align);
        }
        for &(piece, at) in &self.sections[o].pieces {
            match piece {
                Piece::Input { file, index } => {
                    self.placed[file][index] = Some((o, at))
                }
                Piece::Common { global } => self.commons[global] = Some((o, at)),
                Piece::Made(made) => {
                    self.made.insert(made, (o, at));
                }
            }
        }
    }

    /// The size and alignment of an input section as laid out: merged or
    /// edited, if it was.
    pub(crate) fn input_extent(
        &self,
        objects: &[Object],
        file: usize,
        index: usize,
    ) -> (u64, u64) {
        let s = &objects[file].sections[index];
        let size = if let Some(m) = self.merged.section(file, index) {
            m.contents.len() as u64
        } else if let Some(e) = self.eh_frames.section(file, index) {
            e.size
        } else {
            s.size
        };
        (size, s.align)
    }
}
// @end

// @listing plt-eh-frame-pieces
impl Layout {
    /// The `.eh_frame` input sections, edited again with the entries of
    /// the PLT and of `.plt.got` (if `plt_got`) after the first file's
    /// (Chapter 24).
    pub(crate) fn add_plt_eh_frame(
        &mut self,
        objects: &[Object],
        symbols: &Symbols,
        plt_got: bool,
    ) {
        let flags = (".eh_frame", SHT_PROGBITS, SHF_ALLOC);
        let placeholder = |_: &Layout, _: Piece| (0, 8);
        let none = |_: Piece| false;
        self.insert_made(flags, Made::PltEhFrame, &placeholder, &none);
        if plt_got {
            self.insert_made(flags, Made::PltGotEhFrame, &placeholder, &none);
        }
        let o = self.index_of(".eh_frame").expect("just made");
        let order: Vec<(usize, usize)> = self.sections[o]
            .pieces
            .iter()
            .filter_map(|&(p, _)| match p {
                Piece::Input { file, index } => Some((file, index)),
                Piece::Made(Made::PltEhFrame) => Some((MADE, 0)),
                Piece::Made(Made::PltGotEhFrame) => Some((MADE, 1)),
                _ => None,
            })
            .collect();
        let placed = &self.placed;
        let kept = |f: usize, i: usize| placed[f][i].is_some();
        self.eh_frames = EhFrames::new(objects, symbols, &order, &kept);
        let pieces: Vec<Piece> =
            self.sections[o].pieces.iter().map(|&(p, _)| p).collect();
        let extent = |layout: &Layout, p: Piece| match p {
            Piece::Input { file, index } => layout.input_extent(objects, file, index),
            Piece::Made(made) => {
                let i = usize::from(made == Made::PltGotEhFrame);
                (layout.eh_frames.section(MADE, i).map_or(0, |e| e.size), 8)
            }
            Piece::Common { .. } => (0, 1),
        };
        self.rebuild(o, &pieces, &extent);
    }
}
// @end
