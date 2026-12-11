//! The link itself: resolve, lay out, copy, relocate, and write the headers.

use crate::diagnostics::{Reporter, duplicates, undefined_references};
use crate::dynamic::{add_dynamic_sections, count_nones, count_relatives};
use crate::dynlink::{Imports, Made, add_import_sections, add_plt_sections};
use crate::elf::*;
use crate::error::{Error, Result};
use crate::gc::collect;
use crate::got::{
    Got, Relaxation, Target, has_address, is_dynamic, is_undefined_weak,
    relaxation_of,
};
use crate::layout::{Layout, OutputSection, Piece};
use crate::notes::{
    NT_GNU_BUILD_ID, executable_stack, merged_properties, note, sha1,
};
use crate::object::{Header, Object, Rela, Section};
use crate::relocate::{Field, Place, RelocError, apply};
use crate::resolve::{Definition, LinkerSymbol, SymbolRef, Symbols};
use crate::shared::SharedLibrary;
use crate::startup::define_script_symbols;
use crate::symtab::StringTable;
use crate::tls::tls_calls;
use crate::write::align_up;
use crate::x86_64::*;
use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::Arc; // Chapter 22

// @listing options
/// What the link line says besides the input files.
#[derive(Clone, Debug)]
pub struct Options {
    /// The symbol the program starts at: `-e`, `_start` by default.
    pub entry: String,
    // @hide
    /// `--build-id`: write a `.note.gnu.build-id` naming this build
    /// (Chapter 12).
    pub build_id: bool,
    /// `--gc-sections`: leave out the sections nothing uses, and
    /// `--print-gc-sections`: say which (Chapter 18).
    pub gc_sections: bool,
    pub print_gc_sections: bool,
    /// `-u name`: keep the section that defines `name` (Chapter 18).
    pub undefined: Vec<String>,
    /// Messages in GNU ld's words, with locations (Chapter 19), and the
    /// output's name, which one of them mentions.
    pub diagnostics: bool,
    pub output: String,
    /// `-pie`: a position-independent executable, which with `-static`
    /// relocates itself (Chapter 21).
    pub pie: bool,
    /// The shared libraries on the link line, and `-dynamic-linker`, the
    /// program that loads them (Chapter 22).
    pub shared: Vec<Arc<SharedLibrary>>,
    pub interpreter: Option<String>,
    // @show
}

impl Default for Options {
    fn default() -> Options {
        Options {
            entry: "_start".into(),
            // @hide
            build_id: false,
            gc_sections: false,
            print_gc_sections: false,
            undefined: Vec::new(),
            diagnostics: false,
            output: "a.out".into(),
            pie: false,
            shared: Vec::new(),
            interpreter: None,
            // @show
        }
    }
}
// @end

// @hide
impl Options {
    /// The dynamic linker `.interp` names: GNU ld's default, unless
    /// `-dynamic-linker` says otherwise (Chapter 22).
    pub fn interpreter_name(&self) -> &str {
        self.interpreter.as_deref().unwrap_or("/lib/ld64.so.1")
    }
}
// @show

// @listing link
/// A link in progress: its inputs, what their symbols resolved to, and
/// where everything goes.
#[derive(Debug)]
pub struct Link<'a> {
    pub objects: &'a [Object],
    pub options: Options,
    pub symbols: Symbols,
    pub layout: Layout,
    // @hide
    pub got: Got,
    /// The GNU property note the executable gets, if any (Chapter 12).
    pub property: Option<Vec<u8>>,
    /// The sections `--gc-sections` left out, as (file, index) (Chapter 18).
    pub collected: Vec<(usize, usize)>,
    /// What the executable needs from shared libraries (Chapter 23).
    pub imports: Imports,
    /// `forced_local`'s answer, found on first use (Chapter 25).
    pub(crate) forced: OnceCell<HashSet<usize>>,
    // @show
}
// @end

impl<'a> Link<'a> {
    // @listing new
    /// Resolves the symbols of `objects` and lays them out.
    pub fn new(objects: &'a [Object], options: Options) -> Result<Link<'a>> {
        // @hide
        if options.diagnostics {
            duplicates(objects)?; // Chapter 19
        }
        // @show
        let mut symbols = Symbols::resolve(objects)?;
        // @hide
        symbols.define("_GLOBAL_OFFSET_TABLE_", LinkerSymbol::GlobalOffsetTable);
        define_script_symbols(&mut symbols, objects);
        let dynamic = !options.shared.is_empty(); // Chapter 23
        if options.pie || dynamic {
            symbols.define_always("_DYNAMIC", LinkerSymbol::Dynamic); // Chapter 21
        }
        symbols.add_shared(options.shared.clone());
        // Collect first, so that what is collected can't be an undefined
        // reference, as in ld (Chapter 18).
        let collected = if options.gc_sections {
            let mut roots = vec![options.entry.as_str()];
            roots.extend(options.undefined.iter().map(String::as_str));
            collect(objects, &symbols, &roots) // Chapter 18
        } else {
            Vec::new()
        };
        for &(file, index) in &collected {
            symbols.discarded[file][index] = true;
        }
        if options.diagnostics {
            undefined_references(objects, &symbols)?; // Chapter 19
        }
        // @show
        symbols.check_undefined(objects)?;
        let mut layout = Layout::new(objects, &symbols)?;
        // @hide
        let got = Got::scan(objects, &symbols, options.pie);
        let mut section =
            OutputSection::new(".got", SHT_PROGBITS, SHF_ALLOC | SHF_WRITE);
        (section.size, section.align) = (got.size(), 8);
        section.entsize = if options.pie || dynamic { 8 } else { 0 }; // Chapter 21
        layout.add_section(section);
        let property = merged_properties(objects);
        add_linker_sections(&mut layout, &got, &property, &options);
        let imports = if dynamic || options.pie {
            Imports::new(objects, &symbols, &got, options.pie) // Chapter 23
        } else {
            Imports::default()
        };
        if options.pie {
            layout.base = 0; // Chapter 21
            // ld makes an .eh_frame of its own, first, for a PLT, so there
            // always is one, and it takes ld's type.
            match layout.sections.iter_mut().find(|s| s.name == ".eh_frame") {
                Some(s) => s.kind = SHT_PROGBITS,
                None => {
                    let mut s =
                        OutputSection::new(".eh_frame", SHT_PROGBITS, SHF_ALLOC);
                    (s.align, s.keep) = (8, true);
                    layout.add_section(s);
                }
            }
            let relatives = count_relatives(objects, &symbols, &got);
            let nones = count_nones(&symbols, &got);
            if !dynamic {
                add_plt(&mut layout, objects, &symbols, &imports); // Chapter 24
            }
            add_dynamic_sections(&mut layout, &symbols, relatives, nones);
        }
        if dynamic {
            add_imports(&mut layout, objects, &symbols, &got, &imports, &options);
        }
        // @show
        layout.assign_addresses()?;
        // @hide
        if executable_stack(objects) {
            let stack = layout.segments.iter_mut().find(|p| p.kind == PT_GNU_STACK);
            stack.expect("always there").flags |= PF_X;
        }
        // @show
        Ok(Link {
            objects,
            options,
            symbols,
            layout,
            // @hide
            got,
            property,
            collected,
            imports,
            forced: OnceCell::new(), // Chapter 25
                                     // @show
        })
    }
    // @end

    // @listing address
    /// The address of the global called `name`, if it has one.
    pub fn address(&self, name: &str) -> Option<u64> {
        let g = self.symbols.globals.iter().position(|g| g.name == name)?;
        self.global_address(g)
    }

    /// The address of `globals[g]`: 0 for an undefined weak symbol.
    pub(crate) fn global_address(&self, g: usize) -> Option<u64> {
        match self.symbols.globals[g].definition {
            Definition::Strong(s) | Definition::Weak(s) => self.defined_address(s),
            Definition::Common { .. } => self.layout.common_address(g),
            // @hide
            Definition::Linker(LinkerSymbol::GlobalOffsetTable) => {
                // .got.plt if there is one (Chapter 12), else the GOT.
                let got_plt = self.layout.output_section(".got.plt");
                Some(got_plt.or(self.layout.output_section(".got"))?.addr)
            }
            Definition::Linker(LinkerSymbol::Script(s)) => {
                let name = &self.symbols.globals[g].name;
                Some(self.layout.script_symbol(s, name).0) // Chapter 15
            }
            Definition::Linker(LinkerSymbol::Dynamic) => {
                Some(self.layout.output_section(".dynamic")?.addr) // Chapter 21
            }
            Definition::Shared(_) => self.shared_address(g), // Chapter 23
            // @show
            Definition::Undefined => Some(0),
        }
    }

    /// The address of a symbol that a file defines: its section's address
    /// plus its offset in the section, or for an absolute symbol, its value.
    /// `None` if its section was dropped.
    pub(crate) fn defined_address(&self, s: SymbolRef) -> Option<u64> {
        let symbol = &self.objects[s.file].symbols[s.index];
        // @hide
        if let Some(i) = symbol.section()
            && let Some(((f, i), at)) =
                self.layout.merged.place_of(s.file, i, symbol.value)
        {
            return Some(self.layout.input_address(f, i)? + at); // Chapter 11
        }
        // @show
        match symbol.section() {
            // Addresses wrap modulo 2^64, as they do in the processor.
            Some(i) => {
                Some(self.layout.input_address(s.file, i)?.wrapping_add(symbol.value))
            }
            None if symbol.is_absolute() => Some(symbol.value),
            None => Some(0), // symbol 0, the null symbol
        }
    }
    // @end

    // @listing symbol-address
    /// The address of symbol `index` of input `file`: what the psABI calls
    /// S.
    pub fn symbol_address(&self, file: usize, index: usize) -> Option<u64> {
        match self.symbols.bindings[file][index] {
            Some(g) => self.global_address(g),
            None => self.defined_address(SymbolRef { file, index }),
        }
    }
    // @end

    // @listing image
    /// The file's contents up to the end of the last section: every kept
    /// input section copied to its place and relocated. The space for the
    /// headers at the start is left zero.
    pub fn image(&self) -> Result<Vec<u8>> {
        let mut image = vec![0; self.layout.file_size as usize];
        for out in &self.layout.sections {
            for &(piece, at) in &out.pieces {
                if let Piece::Input { file, index } = piece
                    && out.kind != SHT_NOBITS
                {
                    let data = self.objects[file].data(index);
                    // @hide
                    let merged = self.layout.merged.section(file, index);
                    let data = merged.map_or(data, |m| &m.contents[..]);
                    let edited = self.eh_frame_contents(out, file, index);
                    let data = edited.as_deref().unwrap_or(data); // Chapter 18
                    // @show
                    if data.is_empty() {
                        continue; // an empty section may be placed past the end
                    }
                    let start = (out.offset + at) as usize;
                    image[start..start + data.len()].copy_from_slice(data);
                }
            }
            // @hide
            if out.flags & SHF_EXECINSTR != 0 {
                self.fill_gaps(out, &mut image);
            }
            // @show
        }
        self.relocate(&mut image)?;
        // @hide
        self.fill_got(&mut image);
        self.write_notes(&mut image);
        if self.symbols.libraries.is_empty() {
            self.write_dynamic(&mut image); // Chapter 21
        } else {
            self.write_imports(&mut image); // Chapter 23
        }
        // @show
        Ok(image)
    }
    // @end

    // @listing write
    /// The executable: the image, with the headers in front and the section
    /// header table at the end.
    pub fn write(&self) -> Result<Vec<u8>> {
        let mut image = self.image()?;
        let entry = self.entry()?;
        let (shoff, shnum) = self.write_section_headers(&mut image);
        let header = Header {
            kind: ET_EXEC,
            entry,
            phoff: EHDR_SIZE,
            phnum: self.layout.segments.len() as u16,
            shoff,
            shnum,
            shstrndx: shnum - 1,
        };
        // @hide
        let header = Header {
            kind: if self.options.pie { ET_DYN } else { ET_EXEC }, // Chapter 21
            ..header
        };
        // @show
        image[..EHDR_SIZE as usize].copy_from_slice(&header.to_bytes());
        for (i, segment) in self.layout.segments.iter().enumerate() {
            let at = (EHDR_SIZE + i as u64 * PHDR_SIZE) as usize;
            image[at..at + PHDR_SIZE as usize].copy_from_slice(&segment.to_bytes());
        }
        // @hide
        if let Some(note) = self.layout.output_section(".note.gnu.build-id") {
            let id = build_id(&image);
            let at = (note.offset + 16) as usize; // after the header and "GNU"
            image[at..at + id.len()].copy_from_slice(&id);
        }
        // @show
        Ok(image)
    }
    // @end

    // @listing entry
    /// The address of the entry symbol, which must be defined.
    fn entry(&self) -> Result<u64> {
        let name = &self.options.entry;
        let defined = self.symbols.get(name).map(|g| g.definition);
        match (defined, self.address(name)) {
            (Some(Definition::Strong(_) | Definition::Weak(_)), Some(a)) => Ok(a),
            _ => Err(Error::Link(vec![format!("undefined entry symbol `{name}'")])),
        }
    }
    // @end

    // @listing section-headers
    /// Appends the tables that follow the loaded sections to `image`: the
    /// section name table, and then the section header table, with a null
    /// header, one per output section with contents, and one for the name
    /// table. Returns where the header table starts and how many headers
    /// it has.
    fn write_section_headers(&self, image: &mut Vec<u8>) -> (u64, u32) {
        let mut headers = vec![Section::default()];
        // @hide
        let mut header_of = vec![None; self.layout.sections.len()];
        // @show
        for (o, out) in self.layout.sections.iter().enumerate() {
            let empty = out.size == 0;
            // @hide
            let empty = empty && !out.keep; // a static PIE's .eh_frame (Chapter 21)
            // @show
            if empty {
                continue;
            }
            // @hide
            header_of[o] = Some(headers.len() as u32);
            // @show
            headers.push(Section {
                name: out.name.clone(),
                kind: out.kind,
                flags: out.flags,
                addr: out.addr,
                offset: out.offset,
                size: out.size,
                align: out.align,
                entsize: out.entsize,
                ..Section::default()
            });
        }
        // @hide
        for (o, out) in self.layout.sections.iter().enumerate() {
            if let (Some(h), Some(name)) = (header_of[o], out.link) {
                let to = self.layout.index_of(name).and_then(|i| header_of[i]);
                headers[h as usize].link = to.unwrap_or(0); // Part V
                headers[h as usize].info = out.info;
                if let Some(info) = out.info_link {
                    let to = self.layout.index_of(info).and_then(|i| header_of[i]);
                    headers[h as usize].info = to.unwrap_or(0);
                }
            }
        }
        self.write_comment(image, &mut headers);
        self.write_symbol_table(image, &header_of, &mut headers);
        // @show
        headers.push(Section {
            name: ".shstrtab".into(),
            kind: SHT_STRTAB,
            offset: image.len() as u64,
            align: 1,
            ..Section::default()
        });
        let (names, offsets) = section_names(&headers);
        headers.last_mut().expect("just pushed").size = names.len() as u64;
        image.extend_from_slice(&names);
        let shoff = align_up(image.len() as u64, 8);
        image.resize(shoff as usize, 0);
        for (s, name) in headers.iter().zip(offsets) {
            image.extend_from_slice(&s.header_bytes(name));
        }
        (shoff, headers.len() as u32)
    }
    // @end

    // @listing write-comment
    /// The input sections called `.comment`, as (file, index), in link-line
    /// order: notes on what made each object, such as "GCC: (Debian
    /// 12.2.0-14+deb12u1) 12.2.0", which GNU ld merges like strings.
    pub fn comments(&self) -> Vec<(usize, usize)> {
        let mut comments = Vec::new();
        for (file, object) in self.objects.iter().enumerate() {
            for (index, s) in object.sections.iter().enumerate() {
                let merged = self.layout.merged.section(file, index);
                if s.name == ".comment" && merged.is_some_and(|m| m.kept) {
                    comments.push((file, index));
                }
            }
        }
        comments
    }

    /// Appends `.comment` to `image`, if any input has one, and its header
    /// to `headers`. It isn't loaded, so it has no address.
    fn write_comment(&self, image: &mut Vec<u8>, headers: &mut Vec<Section>) {
        let comments = self.comments();
        if comments.is_empty() {
            return;
        }
        let offset = image.len() as u64;
        for &(file, index) in &comments {
            let merged = self.layout.merged.section(file, index).expect("merged");
            image.extend_from_slice(&merged.contents);
        }
        headers.push(Section {
            name: ".comment".into(),
            kind: SHT_PROGBITS,
            flags: SHF_MERGE | SHF_STRINGS,
            offset,
            size: image.len() as u64 - offset,
            align: 1,
            entsize: 1,
            ..Section::default()
        });
    }
    // @end

    // @listing write-symtab
    /// Appends `.symtab` and `.strtab` to `image`, each aligned as GNU ld
    /// aligns it, and their section headers to `headers`.
    fn write_symbol_table(
        &self,
        image: &mut Vec<u8>,
        header_of: &[Option<u32>],
        headers: &mut Vec<Section>,
    ) {
        let symbols = self.symbol_table(header_of);
        let mut strings = StringTable::default();
        let ids: Vec<Option<usize>> = symbols
            .iter()
            .map(|s| (!s.name.is_empty()).then(|| strings.add(&s.name)))
            .collect();
        let (names, offsets) = strings.finish();
        let symtab_at = align_up(image.len() as u64, 8);
        image.resize(symtab_at as usize, 0);
        for (s, id) in symbols.iter().zip(&ids) {
            image.extend_from_slice(&s.to_bytes(id.map_or(0, |id| offsets[id])));
        }
        let first_global = symbols.iter().take_while(|s| s.bind == STB_LOCAL).count();
        headers.push(Section {
            name: ".symtab".into(),
            kind: SHT_SYMTAB,
            offset: symtab_at,
            size: symbols.len() as u64 * SYM_SIZE,
            link: headers.len() as u32 + 1, // .strtab, next
            info: first_global as u32,
            align: 8,
            entsize: SYM_SIZE,
            ..Section::default()
        });
        headers.push(Section {
            name: ".strtab".into(),
            kind: SHT_STRTAB,
            offset: image.len() as u64,
            size: names.len() as u64,
            align: 1,
            ..Section::default()
        });
        image.extend_from_slice(&names);
    }
    // @end

    // @listing relocate
    /// Applies the relocations of every kept input section to its copy in
    /// `image`. All the problems found are reported together.
    fn relocate(&self, image: &mut [u8]) -> Result<()> {
        let mut problems = Vec::new();
        // @hide
        let mut reporter = Reporter::default(); // Chapter 19
        // @show
        for (file, object) in self.objects.iter().enumerate() {
            for (index, section) in object.sections.iter().enumerate() {
                let (Some(addr), Some(offset)) = (
                    self.layout.input_address(file, index),
                    self.layout.input_offset(file, index),
                ) else {
                    continue; // dropped
                };
                if section.kind == SHT_NOBITS {
                    continue;
                }
                // @hide
                let tls_calls = tls_calls(&section.relocs); // Chapter 16
                // @show
                for r in &section.relocs {
                    // @hide
                    if tls_calls.contains(&r.offset) {
                        continue; // a call that a TLS relaxation removed
                    }
                    // An edited .eh_frame's entries moved (Chapter 18).
                    let eh_frames = &self.layout.eh_frames;
                    let Some(moved) = eh_frames.moved(file, index, r.offset) else {
                        continue; // in an entry that was dropped
                    };
                    let r = &Rela { offset: moved, ..*r };
                    // @show
                    // r_offset is read from the file: check it before using it.
                    let end = r.offset.checked_add(width(r.kind));
                    let fits = end.is_some_and(|end| end <= section.size);
                    let result = if fits {
                        let place = Place {
                            addr: addr + r.offset,
                            offset: offset + r.offset,
                        };
                        self.relocate_one(file, index, r, place, image)
                    } else {
                        Err(RelocError::Other(
                            "has a field past the end of the section",
                        ))
                    };
                    // @hide
                    // Only a value that doesn't fit is "truncated"; any other
                    // problem keeps its own words.
                    let overflow =
                        matches!(result, Err(RelocError::OutOfRange { .. }));
                    if overflow && self.options.diagnostics {
                        problems.push(self.truncated(&mut reporter, file, index, r));
                        continue; // Chapter 19
                    }
                    // @show
                    if let Err(e) = result {
                        let kind =
                            name(r.kind).map_or(r.kind.to_string(), String::from);
                        let s =
                            object.display_name(&object.symbols[r.symbol as usize]);
                        problems.push(format!(
                            "{}:({}+{:#x}): relocation {kind} against `{s}' {e}",
                            object.name, section.name, r.offset
                        ));
                    }
                }
            }
        }
        if problems.is_empty() { Ok(()) } else { Err(Error::Link(problems)) }
    }
    // @end

    // @listing relocate-one
    /// Applies relocation `r` of section `index` of `file` at `place`.
    fn relocate_one(
        &self,
        file: usize,
        index: usize,
        r: &Rela,
        place: Place,
        image: &mut [u8],
    ) -> std::result::Result<(), RelocError> {
        let Some(s) = self.symbol_address(file, r.symbol as usize) else {
            return Err(RelocError::Other("refers to a section that was dropped"));
        };
        let (s, a, p) = (i128::from(s), i128::from(r.addend), i128::from(place.addr));
        // @hide
        let a = self.merged_addend(file, r).map_or(a, |target| target - s);
        let s = match (r.kind, self.symbols.bindings[file][r.symbol as usize]) {
            (R_X86_64_PLT32, Some(g)) => self.plt_address(g).map_or(s, i128::from),
            _ => s, // a call to a PLT entry goes there (Chapter 24)
        };
        // @show
        // @hide
        let g = self.symbols.bindings[file][r.symbol as usize];
        if r.kind == R_X86_64_64
            && g.and_then(|g| self.imports.word_symbol(g)).is_some()
        {
            return Ok(()); // the dynamic linker's to fill in (Chapter 23)
        }
        // @show
        let field = match r.kind {
            R_X86_64_NONE => return Ok(()),
            R_X86_64_64 => Field::U64(s + a),
            R_X86_64_PC64 => Field::U64(s + a - p),
            // @hide
            R_X86_64_32 | R_X86_64_32S if self.options.pie => {
                // Chapter 21
                return Err(RelocError::Other(
                    "can not be used when making a PIE object; recompile with -fPIE",
                ));
            }
            // @show
            R_X86_64_32 => Field::U32(s + a),
            R_X86_64_32S => Field::I32(s + a),
            R_X86_64_PC32 | R_X86_64_PLT32 => Field::I32(s + a - p),
            // @hide
            R_X86_64_GOTPCREL | R_X86_64_GOTPCRELX | R_X86_64_REX_GOTPCRELX => {
                return self.relocate_got(file, index, r, place, image);
            }
            // Chapter 16: offsets from the thread pointer.
            R_X86_64_TPOFF32 | R_X86_64_DTPOFF32 => {
                let tls = self.tls()?;
                Field::I32(s + a - i128::from(tls.addr + tls.size()))
            }
            R_X86_64_GOTTPOFF | R_X86_64_TLSGD | R_X86_64_TLSLD => {
                return self.relocate_tls(file, index, r, place, image);
            }
            // @show
            _ => return Err(RelocError::Other("is not supported")),
        };
        apply(field, place, image)
    }
    // @end

    // @listing relocate-got
    /// Applies a GOT relocation: relaxed to a PC-relative instruction if the
    /// instruction and the target allow it, and otherwise G + GOT + A - P,
    /// the address of the target's GOT entry relative to the place.
    fn relocate_got(
        &self,
        file: usize,
        index: usize,
        r: &Rela,
        place: Place,
        image: &mut [u8],
    ) -> std::result::Result<(), RelocError> {
        let target = Target::of(&self.symbols, file, r.symbol as usize);
        let code = self.objects[file].data(index);
        let a = i128::from(r.addend);
        let p = i128::from(place.addr);
        // @hide
        if relaxation_of(r, code) == Some(Relaxation::Mov)
            && is_undefined_weak(&self.symbols, target)
            && !self.options.pie
            && self.symbols.libraries.is_empty()
        {
            // Not in a dynamic link: a library may define it (Chapter 25).
            return relax(Relaxation::Mov, r, 0, place, image); // mov $0 (Chapter 17)
        }
        // @show
        if let Some(relaxation) = relaxation_of(r, code)
            && has_address(self.objects, &self.symbols, target)
            // @hide
            && !is_dynamic(&self.symbols, target)
        // Chapter 21
        // @show
        {
            let s =
                self.symbol_address(file, r.symbol as usize).expect("has an address");
            // @hide
            if self.options.pie && relaxation == Relaxation::Mov {
                // An address that moves can't be an immediate: lea (Chapter 21).
                image[place.offset as usize - 2] = 0x8d;
                return apply(Field::I32(i128::from(s) + a - p), place, image);
            }
            // @show
            return relax(relaxation, r, i128::from(s), place, image);
        }
        let got = self.layout.output_section(".got").expect("added by new");
        let entry = self.got.offset(target).expect("scan gave it an entry");
        let g = i128::from(got.addr + entry);
        apply(Field::I32(g + a - p), place, image)
    }
    // @end

    // @listing merged-addend
    /// For a relocation against the section symbol of a merged section,
    /// S + A: the address that offset A of the section moved to. The
    /// addend picks the string, so it has to be moved with it. `None` for
    /// any other relocation.
    pub(crate) fn merged_addend(&self, file: usize, r: &Rela) -> Option<i128> {
        let symbol = &self.objects[file].symbols[r.symbol as usize];
        let i = symbol.section().filter(|_| symbol.kind == STT_SECTION)?;
        let offset = symbol.value.wrapping_add_signed(r.addend);
        let ((f, i), at) = self.layout.merged.place_of(file, i, offset)?;
        Some(i128::from(self.layout.input_address(f, i)? + at))
    }
    // @end

    // @listing write-notes
    /// Writes the notes the linker makes: the GNU property note, and the
    /// build ID note, whose ID stays zero until the file is complete.
    fn write_notes(&self, image: &mut [u8]) {
        let mut notes = Vec::new();
        if let Some(note) = &self.property {
            notes.push((".note.gnu.property", note.clone()));
        }
        notes.push((".note.gnu.build-id", note(NT_GNU_BUILD_ID, &[0; 20], 4)));
        for (name, bytes) in notes {
            if let Some(s) = self.layout.output_section(name) {
                let at = s.offset as usize;
                image[at..at + bytes.len()].copy_from_slice(&bytes);
            }
        }
    }
    // @end

    // @listing fill-gaps
    /// Fills the gaps that alignment left between the input sections of
    /// code section `out` with no-ops, as GNU ld does. Zero bytes would run
    /// too, as `add %al,(%rax)`, but no-ops are what a disassembler and a
    /// profiler expect to find between functions.
    fn fill_gaps(&self, out: &OutputSection, image: &mut [u8]) {
        let mut end = 0; // the end of the last piece, from the section's start
        for &(piece, at) in &out.pieces {
            if at > end {
                let start = (out.offset + end) as usize;
                let gap = (at - end) as usize;
                image[start..start + gap].copy_from_slice(&nop_fill(gap));
            }
            if let Piece::Input { file, index } = piece {
                end = at + self.objects[file].sections[index].size;
            }
        }
    }
    // @end

    // @listing fill-got
    /// Writes each GOT entry: the address of its target.
    fn fill_got(&self, image: &mut [u8]) {
        let Some(got) = self.layout.output_section(".got") else { return };
        for (i, &target) in self.got.entries.iter().enumerate() {
            let address = match target {
                Target::Global(g) => self.global_address(g),
                Target::Local(s) => self.defined_address(s),
            };
            // @hide
            // Filled in when it runs, with `R_X86_64_GLOB_DAT` (Chapter 23).
            let shared = |g: usize| {
                matches!(self.symbols.globals[g].definition, Definition::Shared(_))
            };
            let address = match target {
                Target::Global(g) if shared(g) && self.imports.copy(g).is_none() => {
                    None
                }
                _ => address,
            };
            // @show
            let at = (got.offset + 8 * i as u64) as usize;
            image[at..at + 8].copy_from_slice(&address.unwrap_or(0).to_le_bytes());
        }
    }
    // @end
}

// @listing relax
/// Rewrites the instruction around relaxable GOT relocation `r`, at
/// `place`, to use the target's address, `s`, directly.
fn relax(
    relaxation: Relaxation,
    r: &Rela,
    s: i128,
    place: Place,
    image: &mut [u8],
) -> std::result::Result<(), RelocError> {
    let at = place.offset as usize;
    let a = i128::from(r.addend);
    let p = i128::from(place.addr);
    match relaxation {
        Relaxation::Mov => {
            // The field is P-relative and A is -4, so S + A + 4 is S.
            let rex = (r.kind == R_X86_64_REX_GOTPCRELX).then(|| image[at - 3]);
            let wide = rex.is_some_and(|rex| rex & 0x08 != 0); // REX.W: 64 bits
            let value = s + a + 4;
            let fits = if wide {
                i32::try_from(value).is_ok()
            } else {
                u32::try_from(value).is_ok()
            };
            if !fits {
                image[at - 2] = 0x8d; // lea foo(%rip), %reg
                return apply(Field::I32(s + a - p), place, image);
            }
            // mov $imm32, %reg is C7 /0, with the register in ModRM's r/m
            // field; REX.R, which extended the reg field, becomes REX.B.
            let reg = (image[at - 1] >> 3) & 7;
            image[at - 2..at].copy_from_slice(&[0xc7, 0xc0 | reg]);
            if let Some(rex) = rex {
                image[at - 3] = (rex & !0x04) | ((rex & 0x04) >> 2);
            }
            apply(
                if wide { Field::I32(value) } else { Field::U32(value) },
                place,
                image,
            )
        }
        Relaxation::Call => {
            image[at - 2..at].copy_from_slice(&[0x67, 0xe8]); // addr32 call
            apply(Field::I32(s + a - p), place, image)
        }
        Relaxation::Jump => {
            // jmp rel32 is a byte shorter than jmp *disp(%rip), so the field
            // moves one byte earlier and a nop fills the byte left over.
            image[at - 2] = 0xe9;
            image[at + 3] = 0x90;
            let earlier = Place { addr: place.addr - 1, offset: place.offset - 1 };
            apply(Field::I32(s + a - (p - 1)), earlier, image)
        }
    }
}
// @end

// @listing width
/// The size in bytes of the field relocation type `kind` writes.
fn width(kind: u32) -> u64 {
    match kind {
        R_X86_64_NONE => 0,
        R_X86_64_64 | R_X86_64_PC64 => 8,
        _ => 4,
    }
}
// @end

// @listing link-fn
/// Links `objects` into an executable.
pub fn link(objects: &[Object], options: Options) -> Result<Vec<u8>> {
    Link::new(objects, options)?.write()
}
// @end

// @listing section-names
/// The section name table for `headers`, and the offset of each header's
/// name in it. GNU ld adds the names of the tables it writes itself first,
/// and shares tails as it does in `.strtab`.
fn section_names(headers: &[Section]) -> (Vec<u8>, Vec<u32>) {
    let mut strings = StringTable::default();
    for name in [".symtab", ".strtab", ".shstrtab"] {
        if headers.iter().any(|h| h.name == name) {
            strings.add(name);
        }
    }
    let ids: Vec<Option<usize>> = headers
        .iter()
        .map(|h| (!h.name.is_empty()).then(|| strings.add(&h.name)))
        .collect();
    let (names, offsets) = strings.finish();
    (names, ids.iter().map(|id| id.map_or(0, |id| offsets[id])).collect())
}
// @end

// @listing linker-sections
/// Adds the sections the linker makes besides the GOT: `.got.plt`, whose
/// three reserved entries a static executable has whenever it has a GOT
/// (the first would hold the address of `_DYNAMIC`, which is 0 here); the
/// GNU property note; and the build ID note, if asked for.
fn add_linker_sections(
    layout: &mut Layout,
    got: &Got,
    property: &Option<Vec<u8>>,
    options: &Options,
) {
    let mut sections = Vec::new();
    if got.size() > 0 {
        let mut got_plt =
            OutputSection::new(".got.plt", SHT_PROGBITS, SHF_ALLOC | SHF_WRITE);
        (got_plt.size, got_plt.align, got_plt.entsize) = (24, 8, 8);
        sections.push(got_plt);
    }
    if let Some(note) = property {
        let mut s = OutputSection::new(".note.gnu.property", SHT_NOTE, SHF_ALLOC);
        (s.size, s.align) = (note.len() as u64, 8);
        sections.push(s);
    }
    if options.build_id {
        let mut s = OutputSection::new(".note.gnu.build-id", SHT_NOTE, SHF_ALLOC);
        (s.size, s.align) = (0x24, 4); // the note header, "GNU", 20 bytes of ID
        sections.push(s);
    }
    for s in sections {
        layout.add_section(s);
    }
}
// @end

// @listing add-plt
/// Adds the PLT a static PIE needs, and its `.eh_frame` entries: GNU ld
/// makes one for a call to a weak name nothing defines, and for a call to
/// `__tls_get_addr` that a TLS relaxation removed (Chapter 24).
fn add_plt(
    layout: &mut Layout,
    objects: &[Object],
    symbols: &Symbols,
    imports: &Imports,
) {
    if imports.plt.is_empty() && imports.plt_got.is_empty() {
        return;
    }
    add_plt_sections(layout, imports);
    layout.add_plt_eh_frame(objects, symbols, !imports.plt_got.is_empty());
}
// @end

// @listing add-imports
/// Adds what a dynamically linked executable has besides what a static
/// PIE has: the copies of variables, in `.bss`, the PLT's `.eh_frame`
/// entries, and the dynamic linking sections, sized (Chapter 23).
fn add_imports(
    layout: &mut Layout,
    objects: &[Object],
    symbols: &Symbols,
    got: &Got,
    imports: &Imports,
    options: &Options,
) {
    let extent = |layout: &Layout, p: Piece| match p {
        Piece::Input { file, index } => layout.input_extent(objects, file, index),
        Piece::Common { global } => match symbols.globals[global].definition {
            Definition::Common { size, align, .. } => (size, align),
            _ => (0, 1),
        },
        Piece::Made(Made::Copy(c)) => {
            (imports.copies[c].size, imports.copies[c].align)
        }
        Piece::Made(_) => (0, 8),
    };
    // A copy goes where GNU ld's script puts the section ld makes for it,
    // `.dynbss` or `.data.rel.ro`: after the first file's, and in
    // `.data.rel.ro` after every `.data.rel.ro.local*`, which come first.
    let bss = (".bss", SHT_NOBITS, SHF_ALLOC | SHF_WRITE);
    let relro = (".data.rel.ro", SHT_PROGBITS, SHF_ALLOC | SHF_WRITE);
    let local = |p: Piece| match p {
        Piece::Input { file, index } => {
            objects[file].sections[index].name.starts_with(".data.rel.ro.local")
        }
        _ => false,
    };
    for (c, copy) in imports.copies.iter().enumerate() {
        let to = if copy.relro { relro } else { bss };
        layout.insert_made(to, Made::Copy(c), &extent, &local);
    }
    // @hide
    if !imports.plt.is_empty() || !imports.plt_got.is_empty() {
        // The PLT's .eh_frame entries (Chapter 24).
        layout.add_plt_eh_frame(objects, symbols, !imports.plt_got.is_empty());
    }
    // @show
    let (relatives, nones) = if options.pie {
        (count_relatives(objects, symbols, got), count_nones(symbols, got))
    } else {
        add_dynamic_sections(layout, symbols, 0, 0);
        (0, count_nones(symbols, got))
    };
    let relocations = relatives + nones + imports.relocation_count(got);
    let interpreter = options.interpreter_name();
    add_import_sections(
        layout,
        symbols,
        imports,
        interpreter,
        (relocations, relatives),
        options.pie,
    );
}
// @end

// @listing build-id
/// The build ID GNU ld computes for executable `image`: the SHA-1 hash of
/// the ELF header and the section headers with their file offsets zeroed,
/// the program headers, and the contents of every section that came from
/// the link (not `.symtab`, `.strtab` or `.shstrtab`, which ld writes
/// itself), in section header order (`elf_checksum_contents` in binutils).
/// The build ID note itself is hashed as zeros, header and all: that is
/// what ld's file holds when it hashes it.
pub fn build_id(image: &[u8]) -> [u8; 20] {
    let exe = Object::parse("", image.to_vec()).expect("dowel wrote it");
    let mut hashed = Vec::new();
    let mut header = image[..EHDR_SIZE as usize].to_vec();
    header[0x20..0x30].fill(0); // e_phoff and e_shoff
    hashed.extend_from_slice(&header);
    let phdrs = EHDR_SIZE as usize
        ..(EHDR_SIZE + PHDR_SIZE * exe.segments.len() as u64) as usize;
    hashed.extend_from_slice(&image[phdrs]);
    let shoff = exe.header.shoff as usize;
    for (i, s) in exe.sections.iter().enumerate() {
        let at = shoff + i * SHDR_SIZE as usize;
        let mut shdr = image[at..at + SHDR_SIZE as usize].to_vec();
        shdr[0x18..0x20].fill(0); // sh_offset
        hashed.extend_from_slice(&shdr);
        let own = [".symtab", ".strtab", ".shstrtab"].contains(&s.name.as_str());
        if s.name == ".note.gnu.build-id" {
            hashed.resize(hashed.len() + s.size as usize, 0);
        } else if i > 0 && !own && s.kind != SHT_NOBITS {
            hashed.extend_from_slice(exe.data(i));
        }
    }
    sha1(&hashed)
}
// @end
