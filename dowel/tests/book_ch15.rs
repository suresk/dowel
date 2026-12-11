//! The examples in Chapter 15: `cargo test --test book_ch15`.
mod common;
use common::*;
use dowel::{Link, Object, Options, Piece, build_id, link, sha1};

/// dowel's executable for `name`.
fn exe(name: &str) -> Vec<u8> {
    link(&program(name), options(name)).unwrap()
}

/// The symbol table of an executable as `readelf -s -W` prints it,
/// squeezed, one line per symbol.
fn symbols(text: &str) -> Vec<String> {
    let table = squeeze(text.split("Symbol table '.symtab'").nth(1).unwrap());
    table.lines().skip(2).map(String::from).collect()
}

/// `bytes` as hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn init_and_fini_are_assembled() {
    // @listing init-fini
    // _init is mini_crti.o's prologue, then init_part.o's call, then
    // mini_crtn.o's epilogue, in link-line order.
    let objects = program("startup");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let init = link_.layout.output_section(".init").unwrap();
    let from: Vec<&str> = init
        .pieces
        .iter()
        .map(|&(piece, _)| match piece {
            Piece::Input { file, .. } => objects[file].name.as_str(),
            _ => "?",
        })
        .collect();
    assert_eq!(from, ["mini_crti.o", "init_part.o", "mini_crtn.o"]);
    assert_eq!((init.addr, init.size), (0x401000, 0x19));
    assert_eq!(link_.address("_init"), Some(0x401000));
    // The program prints init_part.o's "init" before main runs.
    assert!(oracle("startup.ld.stdout").starts_with("init\n"));
    // @end
}

#[test]
fn constructors_in_priority_order() {
    // @listing priorities
    let objects = program("startup");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let array = link_.layout.output_section(".init_array").unwrap();
    let inputs: Vec<String> = array
        .pieces
        .iter()
        .map(|&(piece, _)| match piece {
            Piece::Input { file, index } => {
                format!(
                    "{} {}",
                    objects[file].name, objects[file].sections[index].name
                )
            }
            _ => "?".into(),
        })
        .collect();
    assert_eq!(
        inputs,
        [
            "ctors.o .init_array.00101",
            "ctors2.o .init_array.00150",
            "ctors.o .init_array.00200",
            "ctors.o .init_array",
            "ctors2.o .init_array",
        ]
    );
    // a from .preinit_array; b, x, c by priority; d, y in link order. The
    // destructors run last first: no priority, then 150, then 101.
    assert_eq!(oracle("startup.ld.stdout"), "init\nabxcdy\nPQZ");
    assert_eq!(oracle("startup.ld.exit"), "7\n");
    // @end
}

#[test]
fn the_symbols_the_linker_defines() {
    // @listing linker-symbols
    // Every symbol of these programs is ld's, the script's included: the
    // array bounds are local, since PROVIDE_HIDDEN makes them hidden;
    // __start_items and __stop_items are protected.
    for name in ["startup", "start_stop", "linker_symbols", "hello", "data"] {
        let ours = Object::parse(name, exe(name)).unwrap().symbol_table();
        let theirs = oracle(&format!("{name}.ld.readelf"));
        assert_eq!(symbols(&ours), symbols(&theirs), "{name}");
    }
    let ours = Object::parse("x", exe("start_stop")).unwrap().symbol_table();
    let line = |name: &str| {
        let l = symbols(&ours).into_iter().find(|l| l.ends_with(&format!(" {name}")));
        l.unwrap().split_once(' ').unwrap().1.to_string()
    };
    assert_eq!(
        line("__start_items"),
        "0000000000402000 0 NOTYPE GLOBAL PROTECTED 4 __start_items"
    );
    assert_eq!(
        line("__stop_items"),
        "0000000000402010 0 NOTYPE GLOBAL PROTECTED 4 __stop_items"
    );
    assert_eq!(oracle("start_stop.ld.exit"), "33\n");
    // __ehdr_start is the ELF header: main returns its second byte, 'E'.
    assert_eq!(oracle("linker_symbols.ld.exit"), "69\n");
    // @end
}

#[test]
fn the_same_build_id_as_ld() {
    // @listing same-build-id
    // With the script's symbols, the symbol tables are ld's, and so is the
    // whole file of build_id, and with it, the build ID.
    let ours = exe("build_id");
    let theirs = ld_contents("build_id", "").unwrap(); // all of build_id.ld.hex
    assert_eq!(ours, theirs);
    let note = ld_contents("build_id", ".note.gnu.build-id").unwrap();
    assert_eq!(build_id(&ours), note[16..]);
    // @end
}

#[test]
fn whole_files_as_ld_writes_them() {
    // @listing whole-files
    // @unprinted Chapter 15 describes the comparison and names the seven
    // dowel's executable is ld's, byte for byte, for every program but
    // those whose .eh_frame ld edits (Chapter 18) and those whose GOT ld
    // relaxes away (Chapter 9).
    let mut same = Vec::new();
    let mut differ = Vec::new();
    for name in programs() {
        let Ok(ours) = link(&program(&name), options(&name)) else { continue };
        let theirs = oracle(&format!("{name}.ld.sha1"));
        if hex(&sha1(&ours)) == theirs.trim() {
            same.push(name);
        } else {
            differ.push(name);
        }
    }
    let alike = [
        "hello",
        "weak_only",
        "hello_clang",
        "execstack",
        "comdat",
        "build_id",
        "got_addend",
    ];
    // (Since Chapter 18 edits .eh_frame as ld does, all but the GOT
    // programs are alike.)
    assert!(alike.iter().all(|name| same.contains(&name.to_string())));
    assert!(!differ.iter().any(|n| same.contains(n)));
    // @end
}

#[test]
fn old_constructors_go_to_init_array() {
    // .ctors.65434 sorts as priority 101, before
    // .init_array.00150; plain .ctors follows, in .init_array of type
    // INIT_ARRAY with entries of 8 bytes.
    let objects = program("oldctors");
    let link_ = Link::new(&objects, options("oldctors")).unwrap();
    let array = link_.layout.output_section(".init_array").unwrap();
    assert_eq!((array.size, array.kind, array.entsize), (0x18, 14, 8));
    assert!(link_.layout.output_section(".ctors").is_none());
    assert_eq!(oracle("oldctors.ld.stdout"), "bxd\n");
    let exe = link(&program("oldctors"), options("oldctors")).unwrap();
    if let Some(run) = run("oldctors", &exe) {
        assert_eq!((run.status, &run.stdout[..]), (4, &b"bxd\n"[..]));
    }
}

#[test]
fn rela_iplt_bounds_after_the_headers() {
    // with no .rela.iplt, ld defines its bounds where it would
    // be, at the end of the headers (0x400120), in the section after them.
    let exe = link(&program("rela_iplt"), options("rela_iplt")).unwrap();
    let symbols = Object::parse("x", exe).unwrap().symbol_table();
    let line = squeeze(&symbols);
    assert!(
        line.contains("0000000000400120 0 NOTYPE LOCAL DEFAULT 1 __rela_iplt_start")
    );
}

#[test]
fn an_input_defining_end_keeps_it() {
    // A deliberate difference: GNU ld's script assigns `_end`
    // over the input's definition (its program reads the zero after .data
    // and exits 5); dowel, like lld 14, keeps the input's `_end` (exit 11).
    assert_eq!(oracle("defines_end.ld.exit").trim(), "5");
    let objects = program("defines_end");
    let link_ = Link::new(&objects, options("defines_end")).unwrap();
    let data = link_.layout.output_section(".data").unwrap();
    let exe = link(&objects, options("defines_end")).unwrap();
    let symbols = squeeze(&Object::parse("x", exe.clone()).unwrap().symbol_table());
    let ld = squeeze(&oracle("defines_end.ld.readelf"));
    // ld: `_end` at the end of .data (0x403008), keeping the input's size.
    assert!(ld.contains("0000000000403008 4 OBJECT GLOBAL DEFAULT 5 _end"));
    let ours = format!("{:016x} 4 OBJECT GLOBAL DEFAULT 5 _end", data.addr);
    assert!(symbols.contains(&ours), "{symbols}");
    if let Some(run) = run("defines_end", &exe) {
        assert_eq!(run.status, 11);
    }
}
