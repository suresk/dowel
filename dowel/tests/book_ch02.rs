//! The examples in Chapter 2: `cargo test --test book_ch02`.
mod common;
use common::*;
use dowel::elf::*;
use dowel::{Object, string_at};

#[test]
fn hello_symbols() {
    // @listing hello-symbols
    let hello = object("hello");
    let summary: Vec<(&str, u8, u8, u32)> = hello
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.bind, s.kind, s.shndx))
        .collect();
    assert_eq!(
        summary,
        [
            ("", STB_LOCAL, STT_NOTYPE, SHN_UNDEF),
            ("hello.c", STB_LOCAL, STT_FILE, SHN_ABS),
            ("", STB_LOCAL, STT_SECTION, 5),
            (".LC0", STB_LOCAL, STT_NOTYPE, 4),
            ("main", STB_GLOBAL, STT_FUNC, 5),
            ("sys_write", STB_GLOBAL, STT_NOTYPE, SHN_UNDEF),
        ]
    );
    assert_eq!(hello.first_global, 4);
    assert_eq!(hello.symbols[4].size, 33);
    // @end
}

#[test]
fn string_tables() {
    // @listing string-tables
    let table = b"\0main\0sys_write\0";
    assert_eq!(string_at(table, 1).unwrap(), "main");
    assert_eq!(string_at(table, 6).unwrap(), "sys_write");
    assert_eq!(string_at(table, 10).unwrap(), "write"); // a suffix is a string too
    assert_eq!(string_at(table, 0).unwrap(), "");
    assert_eq!(
        string_at(b"\0main", 1).unwrap_err().to_string(),
        "malformed input: no string at offset 1 of a 5-byte string table"
    );
    // @end
}

#[test]
fn every_kind_of_symbol() {
    // @listing every-kind
    let o = object("symbols");
    let find = |name: &str| o.symbols.iter().find(|s| s.name == name).unwrap();
    let section =
        |name: &str| o.sections[find(name).section().unwrap()].name.as_str();

    assert_eq!(section("defined_data"), ".data");
    assert_eq!(section("zeroed"), ".bss");
    assert_eq!(section("read_only"), ".rodata");
    assert_eq!(section("per_thread"), ".tdata");
    assert_eq!(find("per_thread").kind, STT_TLS);
    assert_eq!(
        (find("weak_data").bind, find("overridable").bind),
        (STB_WEAK, STB_WEAK)
    );
    assert_eq!(find("hidden_data").visibility, STV_HIDDEN);
    assert!(find("elsewhere").is_undefined() && find("elsewhere").bind == STB_GLOBAL);
    assert!(find("maybe").is_undefined() && find("maybe").bind == STB_WEAK);
    // GCC wrote a reference to the GOT, so the linker has to provide one.
    assert!(find("_GLOBAL_OFFSET_TABLE_").is_undefined());
    // static int file_local was constant-folded away; helper was inlined.
    assert!(o.symbols.iter().all(|s| s.name != "file_local" && s.name != "helper"));
    // @end
}

#[test]
fn common_symbols() {
    // @listing common
    let o = object("symbols.common");
    let zeroed = o.symbols.iter().find(|s| s.name == "zeroed").unwrap();
    assert!(zeroed.is_common());
    assert_eq!(zeroed.kind, STT_OBJECT);
    assert_eq!((zeroed.size, zeroed.value), (4, 4)); // 4 bytes, aligned to 4

    // Without -fcommon, the same tentative definition is in .bss.
    let o = object("symbols");
    let zeroed = o.symbols.iter().find(|s| s.name == "zeroed").unwrap();
    assert_eq!(o.sections[zeroed.section().unwrap()].name, ".bss");
    // @end
}

#[test]
fn locals_come_first() {
    // @listing locals-first
    for name in all_objects() {
        let o = object(&name);
        let (locals, globals) = o.symbols.split_at(o.first_global);
        assert!(locals.iter().all(|s| s.bind == STB_LOCAL), "{name}");
        assert!(globals.iter().all(|s| s.bind != STB_LOCAL), "{name}");
    }
    // The weak function is not local, so it is among the globals.
    let o = object("symbols");
    assert_eq!(o.first_global, 3);
    assert_eq!(
        (o.symbols[3].name.as_str(), o.symbols[3].bind),
        ("overridable", STB_WEAK)
    );
    // @end
}

#[test]
fn a_wrong_first_global() {
    // @listing wrong-first-global
    let hello = object("hello");
    let (symtab, _) = hello.section(".symtab").unwrap();
    let mut bytes = hello.bytes().to_vec();
    // sh_info is 44 bytes into the section header.
    let at = hello.header.shoff as usize + symtab * 64 + 44;
    bytes[at..at + 4].copy_from_slice(&3u32.to_le_bytes());
    assert_eq!(
        Object::parse("hello.o", bytes).unwrap_err().to_string(),
        "malformed input: hello.o: sh_info of the symbol table is 3, but that \
         is not where its local symbols end"
    );
    // @end
}

#[test]
fn every_symbol_table_matches_readelf() {
    // @listing every-symbol-table
    for name in all_objects() {
        let ours = object(&name).symbol_table();
        let theirs = oracle(&format!("{name}.readelf"));
        assert!(squeeze(&theirs).contains(&squeeze(&ours)), "{name}.o:\n{ours}");
    }
    // @end
}

#[test]
fn extended_section_numbers() {
    // An object with 65,526 sections, built by hand: too many for e_shnum, so
    // the count is in section 0's sh_size and the name table's index in its
    // sh_link, and symbol `g` is in section 0xfff1, which only
    // SHT_SYMTAB_SHNDX can say (in st_shndx, 0xfff1 would mean SHN_ABS).
    let (symtab, strtab, shndx, shstrtab) = (65522u32, 65523u32, 65524u32, 65525u32);
    let count = 65526u64;
    let names = b"\0.symtab\0.strtab\0.symtab_shndx\0.shstrtab\0";
    let mut file = vec![0u8; 64];
    let at_strtab = file.len() as u64;
    file.extend_from_slice(b"\0g\0\0\0\0\0\0");
    let at_symtab = file.len() as u64;
    file.extend_from_slice(&[0; 24]);
    file.extend_from_slice(&1u32.to_le_bytes()); // st_name: "g"
    file.extend_from_slice(&[0x10, 0]); // STB_GLOBAL, STT_NOTYPE; st_other
    file.extend_from_slice(&0xffffu16.to_le_bytes()); // SHN_XINDEX
    file.extend_from_slice(&[0; 16]); // st_value, st_size
    let at_shndx = file.len() as u64;
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&0xfff1u32.to_le_bytes());
    let at_names = file.len() as u64;
    file.extend_from_slice(names);
    file.resize(file.len().next_multiple_of(8), 0);
    let shoff = file.len() as u64;

    let header = |name: u32,
                  kind: u32,
                  offset: u64,
                  size: u64,
                  link: u32,
                  info: u32,
                  entsize: u64| {
        let mut h = Vec::new();
        h.extend_from_slice(&name.to_le_bytes());
        h.extend_from_slice(&kind.to_le_bytes());
        h.extend_from_slice(&[0; 16]); // sh_flags, sh_addr
        h.extend_from_slice(&offset.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&link.to_le_bytes());
        h.extend_from_slice(&info.to_le_bytes());
        h.extend_from_slice(&1u64.to_le_bytes()); // sh_addralign
        h.extend_from_slice(&entsize.to_le_bytes());
        h
    };
    file.extend(header(0, SHT_NULL, 0, count, shstrtab, 0, 0));
    for _ in 1..symtab {
        file.extend(header(0, SHT_PROGBITS, 0, 0, 0, 0, 0));
    }
    file.extend(header(1, SHT_SYMTAB, at_symtab, 48, strtab, 1, 24));
    file.extend(header(9, SHT_STRTAB, at_strtab, 3, 0, 0, 0));
    file.extend(header(17, SHT_SYMTAB_SHNDX, at_shndx, 8, symtab, 0, 4));
    file.extend(header(31, SHT_STRTAB, at_names, names.len() as u64, 0, 0, 0));
    assert_eq!(shndx, symtab + 2);

    file[..16].copy_from_slice(&[
        0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);
    file[16..18].copy_from_slice(&ET_REL.to_le_bytes());
    file[18..20].copy_from_slice(&EM_X86_64.to_le_bytes());
    file[20] = 1; // e_version
    file[40..48].copy_from_slice(&shoff.to_le_bytes());
    file[52] = 64; // e_ehsize
    file[58] = 64; // e_shentsize; e_shnum stays 0
    file[62..64].copy_from_slice(&0xffffu16.to_le_bytes()); // e_shstrndx

    // @listing many-sections
    let object = Object::parse("many.o", file).unwrap();
    assert_eq!(object.sections.len(), 65526);
    assert_eq!(object.header.shstrndx, shstrtab);
    assert_eq!(object.sections[shndx as usize].name, ".symtab_shndx");
    let g = &object.symbols[1];
    assert_eq!((g.shndx, g.extended), (SHN_XINDEX, 0xfff1));
    assert!(!g.is_absolute());
    assert_eq!(g.section(), Some(0xfff1));
    assert!(object.symbol_table().contains("GLOBAL DEFAULT 65521 g"));
    // @end
}
