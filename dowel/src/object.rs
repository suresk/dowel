use crate::elf::*;
use crate::error::{Error, Result};
use crate::reader::{Reader, slice};
use std::path::Path;

// @listing header
/// The ELF header: the 64 bytes at the start of every ELF file, which say
/// what the file is and where its two tables, of program headers and of
/// section headers, are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// `e_type`: `ET_REL` for an object file, `ET_EXEC` for an executable.
    pub kind: u16,
    /// `e_entry`: the address of the first instruction, in an executable.
    pub entry: u64,
    /// `e_phoff` and `e_phnum`: where the program headers are, and how many.
    pub phoff: u64,
    pub phnum: u16,
    /// `e_shoff`: where the section headers are.
    pub shoff: u64,
    /// The number of section headers, and the index of the one that holds
    /// the section names. (`e_shnum` and `e_shstrndx`, unless they were too
    /// big for 16 bits: see `Object::parse`.)
    pub shnum: u32,
    pub shstrndx: u32,
}
// @end

// @listing section
/// One entry of the section header table (`Elf64_Shdr`), with its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    /// The name, read from the section name string table.
    pub name: String,
    /// `sh_type`: `SHT_PROGBITS`, `SHT_NOBITS`, `SHT_SYMTAB`, ...
    pub kind: u32,
    /// `sh_flags`: `SHF_ALLOC`, `SHF_WRITE`, `SHF_EXECINSTR`, ...
    pub flags: u64,
    /// `sh_addr`: the address in memory (0 in an object file).
    pub addr: u64,
    /// `sh_offset` and `sh_size`: where the contents are in the file.
    pub offset: u64,
    pub size: u64,
    /// `sh_link` and `sh_info`: two section indices or counts, whose meaning
    /// depends on `kind`.
    pub link: u32,
    pub info: u32,
    /// `sh_addralign`: the alignment the contents need in memory.
    pub align: u64,
    /// `sh_entsize`: the size of one entry, for a section that is a table.
    pub entsize: u64,
    // @hide
    /// The relocations that apply to this section, from the `SHT_RELA`
    /// section whose `sh_info` names it (Chapter 3).
    pub relocs: Vec<Rela>,
    // @show
}
// @end

// @listing symbol
/// One entry of a symbol table (`Elf64_Sym`), with its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    /// `st_value`: in an object file, an offset into the symbol's section;
    /// for a COMMON symbol, its alignment; for an absolute one, the value.
    pub value: u64,
    /// `st_size`: the size of the object or function, 0 if unknown.
    pub size: u64,
    /// The two halves of `st_info`: `STB_LOCAL`, `STB_GLOBAL`, `STB_WEAK`,
    /// and `STT_FUNC`, `STT_OBJECT`, `STT_SECTION`, ...
    pub bind: u8,
    pub kind: u8,
    /// The low two bits of `st_other`: `STV_DEFAULT`, `STV_HIDDEN`, ...
    pub visibility: u8,
    /// `st_shndx`, as in the file: the index of the section the symbol is
    /// defined in, or `SHN_UNDEF`, `SHN_ABS`, `SHN_COMMON` or `SHN_XINDEX`.
    pub shndx: u32,
    /// The section index from `SHT_SYMTAB_SHNDX`, when `shndx` is
    /// `SHN_XINDEX` (0 otherwise). It can be 0xfff1 without meaning
    /// `SHN_ABS`, which is why it is kept apart from `shndx`.
    pub extended: u32,
}
// @end

// @listing symbol-kinds
impl Symbol {
    pub fn is_undefined(&self) -> bool {
        self.shndx == SHN_UNDEF
    }

    pub fn is_common(&self) -> bool {
        self.shndx == SHN_COMMON
    }

    pub fn is_absolute(&self) -> bool {
        self.shndx == SHN_ABS
    }

    /// The index of the section the symbol is defined in, if it is one.
    pub fn section(&self) -> Option<usize> {
        match self.shndx {
            SHN_XINDEX => Some(self.extended as usize),
            SHN_UNDEF | SHN_LORESERVE.. => None,
            i => Some(i as usize),
        }
    }
}
// @end

// @listing rela
/// One relocation with an explicit addend (`Elf64_Rela`): at `offset` in
/// the section it applies to, write a value of type `kind` computed from
/// symbol `symbol` and `addend`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rela {
    /// `r_offset`: where in the section the value goes.
    pub offset: u64,
    /// The high 32 bits of `r_info`: an index into the symbol table.
    pub symbol: u32,
    /// The low 32 bits of `r_info`: an `R_X86_64_*` type.
    pub kind: u32,
    /// `r_addend`, a signed constant added to the computed value.
    pub addend: i64,
}
// @end

// @listing segment
/// One entry of the program header table (`Elf64_Phdr`): a piece of the
/// file that the kernel maps into memory, or some other piece of
/// information for the kernel or the dynamic linker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// `p_type`: `PT_LOAD`, `PT_GNU_STACK`, ...
    pub kind: u32,
    /// `p_flags`: `PF_R`, `PF_W`, `PF_X`.
    pub flags: u32,
    /// `p_offset`, `p_vaddr` and `p_filesz`: map `filesz` bytes of the file
    /// at `offset` to memory at `vaddr`.
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    /// `p_memsz`: the size in memory; anything past `filesz` is zeroed.
    pub memsz: u64,
    /// `p_align`: `offset` and `vaddr` are equal modulo this.
    pub align: u64,
}
// @end

// @listing object
/// An ELF file, parsed: usually an object file (`ET_REL`), the input to a
/// link, but executables can be read too, to check what a link wrote.
#[derive(Debug)]
pub struct Object {
    /// The name the file is reported under in messages, such as "hello.o".
    pub name: String,
    pub header: Header,
    pub sections: Vec<Section>,
    // @hide
    pub segments: Vec<Segment>,
    /// The symbol table; empty if the file has none.
    pub symbols: Vec<Symbol>,
    /// The index of the first symbol that isn't `STB_LOCAL`.
    pub first_global: usize,
    // @show
    bytes: Vec<u8>,
}
// @end

impl Object {
    // @listing parse
    /// Parses the ELF file in `bytes`. `name` is used in error messages.
    pub fn parse(name: &str, bytes: Vec<u8>) -> Result<Object> {
        let header = parse_header(&bytes).map_err(|e| e.in_file(name))?;
        let mut object = Object {
            name: name.to_string(),
            header,
            sections: Vec::new(),
            // @hide
            segments: Vec::new(),
            symbols: Vec::new(),
            first_global: 0,
            // @show
            bytes,
        };
        object.parse_tables().map_err(|e| e.in_file(name))?;
        Ok(object)
    }

    fn parse_tables(&mut self) -> Result<()> {
        self.parse_sections()?;
        // @hide
        self.parse_symbols()?;
        // A shared library's or PIE's relocations name dynamic symbols
        // (Chapters 21 and 22).
        if self.header.kind != ET_DYN {
            self.parse_relocations()?;
        }
        self.parse_segments()?;
        // @show
        Ok(())
    }

    /// Reads and parses the ELF file at `path`, naming it by its file name.
    pub fn read(path: &Path) -> Result<Object> {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        Object::parse(&name, std::fs::read(path)?)
    }
    // @end

    // @listing data
    /// The contents of section `index`. Empty for a section that occupies no
    /// space in the file, such as `.bss`.
    pub fn data(&self, index: usize) -> &[u8] {
        let s = &self.sections[index];
        if s.kind == SHT_NOBITS {
            return &[];
        }
        // parse_sections checked that every section's contents are in the file.
        slice(&self.bytes, s.offset, s.size).expect("checked by parse_sections")
    }

    /// The first section called `name`, with its index.
    pub fn section(&self, name: &str) -> Option<(usize, &Section)> {
        self.sections.iter().enumerate().find(|(_, s)| s.name == name)
    }
    // @end

    /// The whole file.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

// @listing parse-header
fn parse_header(bytes: &[u8]) -> Result<Header> {
    let mut r = Reader::new(bytes);
    let ident = r.take(16)?;
    if ident[..4] != ELFMAG {
        return Err(Error::Malformed(format!(
            "not an ELF file: it starts with {:02x?}",
            &ident[..4]
        )));
    }
    if ident[4] != ELFCLASS64 || ident[5] != ELFDATA2LSB {
        return Err(Error::Unsupported(format!(
            "dowel reads 64-bit little-endian ELF files, and this one has \
             class {} and data encoding {}",
            ident[4], ident[5]
        )));
    }
    if ident[6] != EV_CURRENT {
        return Err(Error::Malformed(format!("ELF version {}", ident[6])));
    }
    let kind = r.u16()?;
    let machine = r.u16()?;
    if machine != EM_X86_64 {
        return Err(Error::Unsupported(format!(
            "machine {machine}, not x86-64 ({EM_X86_64})"
        )));
    }
    let _version = r.u32()?;
    let entry = r.u64()?;
    let phoff = r.u64()?;
    let shoff = r.u64()?;
    let _flags = r.u32()?;
    let _ehsize = r.u16()?;
    let phentsize = r.u16()?;
    let phnum = r.u16()?;
    let shentsize = r.u16()?;
    let shnum = r.u16()?;
    let shstrndx = r.u16()?;
    if (phnum > 0 && u64::from(phentsize) != PHDR_SIZE)
        || (shoff > 0 && u64::from(shentsize) != SHDR_SIZE)
    {
        return Err(Error::Malformed(format!(
            "table entries of {phentsize} and {shentsize} bytes, \
             not {PHDR_SIZE} and {SHDR_SIZE}"
        )));
    }
    let (shnum, shstrndx) = (u32::from(shnum), u32::from(shstrndx));
    Ok(Header { kind, entry, phoff, phnum, shoff, shnum, shstrndx })
}
// @end

impl Object {
    // @listing parse-sections
    fn parse_sections(&mut self) -> Result<()> {
        if self.header.shoff == 0 {
            return Ok(()); // no section header table at all
        }
        // With 0xff00 sections or more, e_shnum is 0 and e_shstrndx is
        // SHN_XINDEX, and the real numbers are in section 0's size and link.
        let (_, first) = self.section_header(0)?;
        if self.header.shnum == 0 {
            self.header.shnum = u32::try_from(first.size).map_err(|_| {
                Error::Malformed(format!("{} section headers", first.size))
            })?;
        }
        if self.header.shstrndx == SHN_XINDEX {
            self.header.shstrndx = first.link;
        }
        let mut sections = Vec::new();
        for i in 0..self.header.shnum {
            sections.push(self.section_header(i)?);
        }
        for (i, (_, s)) in sections.iter().enumerate() {
            if s.align > 1 && !s.align.is_power_of_two() {
                return Err(Error::Malformed(format!(
                    "section {i} has alignment {}, which is not a power of two",
                    s.align
                )));
            }
            if s.kind != SHT_NOBITS && slice(&self.bytes, s.offset, s.size).is_none()
            {
                return Err(Error::Malformed(format!(
                    "section {i} has {} bytes at offset {:#x}, past the end \
                     of the file ({:#x} bytes)",
                    s.size,
                    s.offset,
                    self.bytes.len()
                )));
            }
        }
        let names = sections.get(self.header.shstrndx as usize).ok_or_else(|| {
            Error::Malformed(format!(
                "section name table {} of {} sections",
                self.header.shstrndx,
                sections.len()
            ))
        })?;
        let names =
            slice(&self.bytes, names.1.offset, names.1.size).expect("checked");
        for (name, s) in &mut sections {
            s.name = string_at(names, *name)?;
        }
        self.sections = sections.into_iter().map(|(_, s)| s).collect();
        Ok(())
    }
    // @end

    // @listing section-header
    /// Section header `i`, and the offset of its name (`sh_name`) in the
    /// section name table, which parse_sections reads once it has them all.
    fn section_header(&self, i: u32) -> Result<(u32, Section)> {
        // Saturating: an offset near 2^64 then fails the range check in slice.
        let at = self.header.shoff.saturating_add(u64::from(i) * SHDR_SIZE);
        let bytes = slice(&self.bytes, at, SHDR_SIZE).ok_or_else(|| {
            Error::Malformed(format!(
                "section header {i} is past the end of the file"
            ))
        })?;
        let mut r = Reader::new(bytes);
        let name = r.u32()?;
        let section = Section {
            name: String::new(),
            kind: r.u32()?,
            flags: r.u64()?,
            addr: r.u64()?,
            offset: r.u64()?,
            size: r.u64()?,
            link: r.u32()?,
            info: r.u32()?,
            align: r.u64()?,
            entsize: r.u64()?,
            // @hide
            relocs: Vec::new(),
            // @show
        };
        Ok((name, section))
    }
    // @end

    // @listing table
    /// The contents of section `index` as a table of `entsize`-byte entries,
    /// checking that `index` exists and that the section's size is a whole
    /// number of entries.
    fn table(&self, index: usize, entsize: u64) -> Result<&[u8]> {
        let Some(s) = self.sections.get(index) else {
            return Err(Error::Malformed(format!("no section {index}")));
        };
        if s.size % entsize != 0 {
            return Err(Error::Malformed(format!(
                "section {} ({}) is {} bytes, not a multiple of {entsize}",
                index, s.name, s.size
            )));
        }
        Ok(self.data(index))
    }
    // @end

    // @listing parse-symbols
    fn parse_symbols(&mut self) -> Result<()> {
        let mut tables =
            (0..self.sections.len()).filter(|&i| self.sections[i].kind == SHT_SYMTAB);
        let Some(symtab) = tables.next() else { return Ok(()) };
        if tables.next().is_some() {
            return Err(Error::Malformed("two symbol tables".into()));
        }
        let strtab = self.sections[symtab].link as usize;
        if self.sections.get(strtab).map(|s| s.kind) != Some(SHT_STRTAB) {
            return Err(Error::Malformed(format!(
                "the symbol table's string table, section {strtab}, is not \
                 a string table"
            )));
        }
        let names = self.data(strtab);
        let indices = self.extended_indices(symtab)?;
        let mut symbols = Vec::new();
        for (i, entry) in self.table(symtab, SYM_SIZE)?.chunks(24).enumerate() {
            let mut r = Reader::new(entry);
            let name = r.u32()?;
            let info = r.u8()?;
            let other = r.u8()?;
            let shndx = u32::from(r.u16()?);
            let mut extended = 0;
            if shndx == SHN_XINDEX {
                extended = *indices.get(i).ok_or_else(|| {
                    Error::Malformed(format!("symbol {i} has no extended index"))
                })?;
            }
            // @end
            // @listing parse-symbols-rest
            let symbol = Symbol {
                name: string_at(names, name)?,
                value: r.u64()?,
                size: r.u64()?,
                bind: info >> 4,
                kind: info & 0xf,
                visibility: other & 0x3,
                shndx,
                extended,
            };
            if let Some(section) = symbol.section()
                && section >= self.sections.len()
            {
                return Err(Error::Malformed(format!(
                    "symbol {i} is in section {section}, which doesn't exist"
                )));
            }
            // A COMMON symbol's value is its alignment.
            if symbol.is_common()
                && symbol.value > 1
                && !symbol.value.is_power_of_two()
            {
                return Err(Error::Malformed(format!(
                    "COMMON symbol {i} has alignment {}, which is not a power of two",
                    symbol.value
                )));
            }
            symbols.push(symbol);
        }
        let first_global = self.sections[symtab].info as usize;
        if first_global > symbols.len()
            || symbols[first_global..].iter().any(|s| s.bind == STB_LOCAL)
        {
            return Err(Error::Malformed(format!(
                "sh_info of the symbol table is {first_global}, but that is not \
                 where its local symbols end"
            )));
        }
        self.symbols = symbols;
        self.first_global = first_global;
        Ok(())
    }
    // @end

    // @listing extended-indices
    /// The `SHT_SYMTAB_SHNDX` section that goes with symbol table `symtab`,
    /// if there is one: the section index of each symbol whose `st_shndx`
    /// is `SHN_XINDEX`, which a file needs only when it has 0xff00 sections
    /// or more.
    fn extended_indices(&self, symtab: usize) -> Result<Vec<u32>> {
        let Some(i) = (0..self.sections.len()).find(|&i| {
            self.sections[i].kind == SHT_SYMTAB_SHNDX
                && self.sections[i].link as usize == symtab
        }) else {
            return Ok(Vec::new());
        };
        let words = self.table(i, 4)?.chunks(4);
        Ok(words
            .map(|w| u32::from_le_bytes(w.try_into().expect("4 bytes")))
            .collect())
    }
    // @end

    // @listing parse-relocations
    fn parse_relocations(&mut self) -> Result<()> {
        for i in 0..self.sections.len() {
            let s = &self.sections[i];
            if s.kind == SHT_REL {
                return Err(Error::Unsupported(format!(
                    "{} is SHT_REL; x86-64 objects use SHT_RELA",
                    s.name
                )));
            }
            if s.kind != SHT_RELA {
                continue;
            }
            let target = s.info as usize;
            if self.sections.get(target).is_none_or(|t| !t.relocs.is_empty()) {
                return Err(Error::Malformed(format!(
                    "{} applies to section {target}, which doesn't exist or \
                     already has relocations",
                    s.name
                )));
            }
            let relocs = self.relas(i)?;
            self.sections[target].relocs = relocs;
        }
        Ok(())
    }
    // @end

    // @listing relas
    /// The entries of `SHT_RELA` section `index`.
    fn relas(&self, index: usize) -> Result<Vec<Rela>> {
        let mut relocs = Vec::new();
        for entry in self.table(index, RELA_SIZE)?.chunks(24) {
            let mut r = Reader::new(entry);
            let offset = r.u64()?;
            let info = r.u64()?;
            let rela = Rela {
                offset,
                symbol: (info >> 32) as u32,
                kind: info as u32,
                addend: r.i64()?,
            };
            if rela.symbol as usize >= self.symbols.len() {
                return Err(Error::Malformed(format!(
                    "a relocation in {} names symbol {}, and there are {}",
                    self.sections[index].name,
                    rela.symbol,
                    self.symbols.len()
                )));
            }
            relocs.push(rela);
        }
        Ok(relocs)
    }
    // @end

    // @listing parse-segments
    fn parse_segments(&mut self) -> Result<()> {
        for i in 0..u64::from(self.header.phnum) {
            let at = self.header.phoff.saturating_add(i * PHDR_SIZE);
            let Some(entry) = slice(&self.bytes, at, PHDR_SIZE) else {
                return Err(Error::Malformed(format!(
                    "program header {i} is past the end of the file"
                )));
            };
            let mut r = Reader::new(entry);
            let (kind, flags) = (r.u32()?, r.u32()?);
            let (offset, vaddr, _paddr) = (r.u64()?, r.u64()?, r.u64()?);
            let (filesz, memsz, align) = (r.u64()?, r.u64()?, r.u64()?);
            self.segments.push(Segment {
                kind,
                flags,
                offset,
                vaddr,
                filesz,
                memsz,
                align,
            });
        }
        Ok(())
    }
    // @end
}

// @listing string-at
/// The NUL-terminated string at `offset` in the string table `table`.
pub fn string_at(table: &[u8], offset: u32) -> Result<String> {
    let rest = table.get(offset as usize..).unwrap_or_default();
    let Some(end) = rest.iter().position(|&b| b == 0) else {
        return Err(Error::Malformed(format!(
            "no string at offset {offset} of a {}-byte string table",
            table.len()
        )));
    };
    String::from_utf8(rest[..end].to_vec()).map_err(|_| {
        Error::Unsupported(format!("the name at offset {offset} is not UTF-8"))
    })
}
// @end
