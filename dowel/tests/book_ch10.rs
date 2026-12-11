//! The examples in Chapter 10: `cargo test --test book_ch10`.
mod common;
use common::*;
use dowel::elf::*;
use dowel::{Object, Options, StringTable, bfd_hash, hash_order, link};

// @listing table-helpers
/// The symbol table of dowel's executable for `name`, as `readelf -s -W`
/// prints it, squeezed, without the header lines.
fn our_symbols(name: &str) -> Vec<String> {
    let options = Options::default();
    // @hide
    // Chapter 12's options from programs.txt, such as --build-id.
    let options = Options { entry: options.entry, ..common::options(name) };
    // @show
    let exe = Object::parse(name, link(&program(name), options).unwrap());
    let table = squeeze(&exe.unwrap().symbol_table());
    let lines = table.lines().skip(2);
    // @hide
    let lines = lines.filter(|l| !is_script_symbol(l)); // written from Chapter 15
    // @show
    renumber(lines)
}

/// The same from GNU ld's executable, without the symbols its linker
/// script defines, which dowel defines in Chapter 15, and with the rest
/// renumbered to match.
fn ld_symbols(name: &str) -> Vec<String> {
    let text = oracle(&format!("{name}.ld.readelf"));
    let table = squeeze(text.split("Symbol table '.symtab'").nth(1).unwrap());
    renumber(table.lines().skip(2).filter(|l| !is_script_symbol(l)))
}

/// Whether a line of a symbol table is for a symbol GNU ld's script
/// defines: `_end` and the like, and `__start_` and `__stop_` symbols.
fn is_script_symbol(line: &str) -> bool {
    const SCRIPT: [&str; 18] = [
        "__ehdr_start",
        "__executable_start",
        "__etext",
        "_etext",
        "etext",
        "__preinit_array_start",
        "__preinit_array_end",
        "__init_array_start",
        "__init_array_end",
        "__fini_array_start",
        "__fini_array_end",
        "_edata",
        "edata",
        "__bss_start",
        "_end",
        "end",
        "__rela_iplt_start",
        "__rela_iplt_end",
    ];
    let name = line.rsplit(' ').next().unwrap();
    SCRIPT.contains(&name)
        || name.starts_with("__start_")
        || name.starts_with("__stop_")
}

/// `lines` of a symbol table numbered from 0 again.
fn renumber<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    let entries = lines.map(|l| l.split_once(' ').unwrap().1);
    entries.enumerate().map(|(i, e)| format!("{i}: {e}")).collect()
}
// @end

#[test]
fn hello_has_a_symbol_table() {
    // @listing hello-symbols
    let exe = link(&program("hello"), Options::default()).unwrap();
    let exe = Object::parse("hello", exe).unwrap();
    let names: Vec<&str> = exe.sections.iter().map(|s| s.name.as_str()).collect();
    // The three tables come last (Chapter 11 puts .comment before them).
    assert_eq!(names[names.len() - 3..], [".symtab", ".strtab", ".shstrtab"]);
    let (_, symtab) = exe.section(".symtab").unwrap();
    assert_eq!((symtab.info, symtab.entsize), (2, 24));
    assert_eq!(exe.sections[symtab.link as usize].name, ".strtab");
    assert_eq!(
        our_symbols("hello"),
        [
            "0: 0000000000000000 0 NOTYPE LOCAL DEFAULT UND",
            "1: 0000000000000000 0 FILE LOCAL DEFAULT ABS hello.c",
            "2: 0000000000401031 8 FUNC GLOBAL DEFAULT 1 sys_write",
            "3: 0000000000401021 16 FUNC GLOBAL DEFAULT 1 _start",
            "4: 0000000000401000 33 FUNC GLOBAL DEFAULT 1 main",
            "5: 0000000000401039 7 FUNC GLOBAL DEFAULT 1 sys_exit",
        ]
    );
    assert_eq!(our_symbols("hello"), ld_symbols("hello"));
    // @end
}

#[test]
fn which_locals_ld_keeps() {
    // @listing locals
    // hello.o has a section symbol and .LC0, the label of its string in
    // .rodata.str1.1, a mergeable section: ld writes neither.
    let hello = object("hello");
    let locals: Vec<&str> = hello.symbols[1..hello.first_global]
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(locals, ["hello.c", "", ".LC0"]);
    // got.o, assembled from got.s, has no STT_FILE symbol, so ld names its
    // local symbols' file after the object.
    assert!(
        our_symbols("got")
            .contains(&"2: 0000000000401044 4 FUNC LOCAL DEFAULT 1 finish".into())
    );
    assert!(
        our_symbols("got")
            .contains(&"1: 0000000000000000 0 FILE LOCAL DEFAULT ABS got.o".into())
    );
    // In strong_then_weak, main is in weak_default.o, and .text.startup
    // comes first in .text: so do weak_default.o's locals.
    let ours = our_symbols("strong_then_weak");
    assert_eq!(
        ours[1],
        "1: 0000000000000000 0 FILE LOCAL DEFAULT ABS weak_default.c"
    );
    assert_eq!(ours[2], "2: 0000000000000000 0 FILE LOCAL DEFAULT ABS strong.c");
    // @end
}

#[test]
fn lds_order_is_its_hash_tables() {
    // @listing hash-order
    // hello's globals, in the order the link line first mentions them.
    let names = ["_start", "main", "sys_write", "sys_exit"];
    let buckets: Vec<u64> = names.iter().map(|n| bfd_hash(n) % 4051).collect();
    assert_eq!(buckets, [2015, 2566, 1935, 3486]);
    let order: Vec<&str> = hash_order(&names).iter().map(|&i| names[i]).collect();
    assert_eq!(order, ["sys_write", "_start", "main", "sys_exit"]);
    // @end
}

#[test]
fn every_symbol_at_lds_address() {
    // @listing every-program
    // got and got_norelax: ld relaxes the GOT away (Chapter 9). undef_weak
    // and got_addend: ld's _GLOBAL_OFFSET_TABLE_ is in .got.plt.
    let differ = ["undef_weak", "got", "got_norelax", "got_addend"];
    // @hide
    // Chapter 12 makes .got.plt.
    let differ = &differ[1..3];
    // @show
    let mut same = 0;
    for name in programs() {
        if link(&program(&name), Options::default()).is_err() {
            continue;
        }
        if our_symbols(&name) == ld_symbols(&name) {
            same += 1;
        } else {
            assert!(differ.contains(&name.as_str()), "{name}");
        }
    }
    // Every program but those and the ones ld refuses to link.
    assert_eq!(same, programs().len() - differ.len() - ld_refusals());
    // @end
}

#[test]
fn shared_tails() {
    // @listing tails
    // ld's .strtab for hello, from the names in the order it wrote them:
    // "_start" is the tail of "__bss_start", so it isn't stored again.
    let mut strings = StringTable::default();
    let order = ["hello.c", "sys_write", "_start", "__bss_start", "main"];
    let ids: Vec<usize> = order.iter().map(|s| strings.add(s)).collect();
    for name in ["_edata", "_end", "sys_exit"] {
        strings.add(name);
    }
    let (bytes, offsets) = strings.finish();
    assert_eq!(Some(bytes), ld_contents("hello", ".strtab"));
    assert_eq!(offsets[ids[2]], offsets[ids[3]] + 5); // "__bss" is 5 bytes
    assert_eq!(strings.add("main"), ids[4]); // each string once
    // @end
}

#[test]
fn section_names_as_ld_writes_them() {
    // @listing shstrtab
    // ld names its own tables first, then the sections in order.
    let mut strings = StringTable::default();
    for name in [".symtab", ".strtab", ".shstrtab", ".text", ".rodata", ".eh_frame"] {
        strings.add(name);
    }
    strings.add(".comment"); // which dowel writes from Chapter 11
    assert_eq!(Some(strings.finish().0), ld_contents("hello", ".shstrtab"));
    // @end
}

#[test]
fn a_linker_local_symbol() {
    // @listing linker-local
    // undef_weak needs a GOT entry for maybe, which is undefined and weak,
    // so the GOT exists and _GLOBAL_OFFSET_TABLE_ is written, as a local
    // symbol after a STT_FILE symbol with no name. maybe isn't written.
    let ours = our_symbols("undef_weak");
    assert_eq!(ours[2], "2: 0000000000000000 0 FILE LOCAL DEFAULT ABS");
    assert!(ours[3].contains(" OBJECT LOCAL DEFAULT "));
    assert!(ours[3].ends_with(" _GLOBAL_OFFSET_TABLE_"));
    assert!(!ours.iter().any(|l| l.ends_with(" maybe")));
    let exe =
        Object::parse("x", link(&program("undef_weak"), Options::default()).unwrap());
    assert_eq!(exe.unwrap().symbols[3].kind, STT_OBJECT);
    // @end
}

#[test]
fn hash_order_after_the_table_grows() {
    // 3,104 globals of its own (main, g0 to g3099 and start.o's three) and
    // ld's script symbols make ld's table grow from 4,051 buckets to 4,093;
    // every symbol is still in ld's order, at ld's address.
    let ours = our_symbols("many");
    assert_eq!(ours.iter().filter(|l| l.contains(" GLOBAL ")).count(), 3104);
    assert_eq!(ours, ld_symbols("many"));
}
