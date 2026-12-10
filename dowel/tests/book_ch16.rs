//! The examples in Chapter 16: `cargo test --test book_ch16`.
mod common;
use common::*;
use dowel::x86_64::*;
use dowel::{
    Archive, Input, Link, Object, Options, TlsRelaxation, TlsSegment, link, load,
    program_headers, tls_relaxation,
};

// @listing helpers
/// dowel's executable for `name`.
fn exe(name: &str) -> Vec<u8> {
    link(&program(name), options(name)).unwrap()
}

/// The program headers of GNU ld's executable for `name`, squeezed, one
/// line per header.
fn ld_segments(name: &str) -> Vec<String> {
    let text = squeeze(&oracle(&format!("{name}.ld.readelf")));
    let table = text.split("Program Headers:\n").nth(1).unwrap();
    let rows = table.lines().skip(1).take_while(|l| !l.starts_with("Section to"));
    rows.map(String::from).collect()
}

/// The same for dowel's.
fn our_segments(name: &str) -> Vec<String> {
    let exe = Object::parse(name, exe(name)).unwrap();
    let text = squeeze(&program_headers(&exe.segments));
    text.lines().skip(2).map(String::from).collect()
}

/// The bytes of `exe`'s section `name`.
fn section(exe: &[u8], name: &str) -> Vec<u8> {
    let exe = Object::parse("exe", exe.to_vec()).unwrap();
    let (i, _) = exe.section(name).unwrap();
    exe.data(i).to_vec()
}

/// The address of `main` in dowel's executable for `name`, and its code.
fn main_code(name: &str) -> (u64, Vec<u8>) {
    let objects = program(name);
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let main = link_.address("main").unwrap();
    let exe = link_.write().unwrap();
    let text = link_.layout.output_section(".text").unwrap();
    let code = section(&exe, ".text");
    (main, code[(main - text.addr) as usize..].to_vec())
}

const TLS_PROGRAMS: [&str; 6] =
    ["tls", "tls_pic", "tls_noplt", "tls_clang", "tls_clang_pic", "tls_align"];
// @end

#[test]
fn the_tls_segment() {
    // @listing tls-segment
    // tls_main.o and tls_lib.o each have .tdata and .tbss; they become one
    // template of 0x14 bytes of initial values and 0x3c bytes of zeros.
    let objects = program("tls");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let tls = link_.layout.tls_segment().unwrap();
    assert_eq!(
        tls,
        TlsSegment {
            addr: 0x403fe0,
            offset: 0x2fe0,
            filesz: 0x14,
            memsz: 0x50,
            align: 16
        }
    );
    // .tbss takes no memory: .bss starts at the same address.
    let tbss = link_.layout.output_section(".tbss").unwrap();
    let bss = link_.layout.output_section(".bss").unwrap();
    assert_eq!((tbss.addr, tbss.size, bss.addr), (0x404000, 0x30, 0x404000));
    // The program headers are ld's, PT_TLS and PT_GNU_RELRO (which ends
    // where the file does, 0x14 bytes in) included, but for the segment
    // that holds .eh_frame, which dowel doesn't edit (Chapter 18).
    let (ours, ld) = (our_segments("tls"), ld_segments("tls"));
    assert_eq!(ours.len(), 7);
    assert_eq!(
        ours[4],
        "TLS 0x002fe0 0x0000000000403fe0 0x0000000000403fe0 0x000014 0x000050 R 0x10"
    );
    let relro = "GNU_RELRO 0x002fe0 0x0000000000403fe0 0x0000000000403fe0";
    assert_eq!(ours[6], format!("{relro} 0x000014 0x000020 R 0x1"));
    for (i, (a, b)) in ours.iter().zip(&ld).enumerate() {
        assert!(a == b || i == 2, "{a}\n{b}");
    }
    // @end
}

#[test]
fn offsets_from_the_thread_pointer() {
    // @listing tpoff
    // The thread pointer is at the end of the block: hits, at offset 0 of
    // the template, is 0x50 bytes below it.
    let objects = program("tls");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let tls = link_.layout.tls_segment().unwrap();
    assert_eq!(tls.size(), 0x50);
    let at = |name: &str| link_.address(name).unwrap();
    assert_eq!(tls.tpoff(tls.addr), -0x50); // hits
    assert_eq!(tls.tpoff(at("counter")), -0x40);
    assert_eq!(tls.tpoff(at("table")), -0x20);
    // In the symbol table, a TLS symbol's value is its offset in the
    // template, as in ld's.
    let readelf = oracle("tls.ld.readelf");
    assert!(
        readelf
            .contains("0000000000000010     4 TLS     GLOBAL DEFAULT    3 counter")
    );
    assert!(
        readelf.contains("0000000000000030    32 TLS     GLOBAL DEFAULT    4 table")
    );
    // main's first TPOFF32: movl %fs:-0x50, %eax.
    let (_, code) = main_code("tls");
    assert_eq!(code[6..15], [0x64, 0x8b, 0x04, 0x25, 0xb0, 0xff, 0xff, 0xff, 0xbf]);
    // @end
}

#[test]
fn the_sequences_dowel_recognizes() {
    // @listing recognize
    let kinds = |name: &str| -> Vec<Option<TlsRelaxation>> {
        let o = object(name);
        let (i, text) = o.section(".text.startup").or(o.section(".text")).unwrap();
        let tls = [R_X86_64_TLSGD, R_X86_64_TLSLD, R_X86_64_GOTTPOFF];
        let relocs = text.relocs.iter().filter(|r| tls.contains(&r.kind));
        relocs.map(|r| tls_relaxation(r, o.data(i))).collect()
    };
    use TlsRelaxation::*;
    let ie = InitialExec { add: false };
    assert_eq!(kinds("tls_main"), [Some(ie), Some(ie)]);
    assert_eq!(kinds("tls_main.clang"), [Some(ie), Some(InitialExec { add: true })]);
    let ld12 = Some(LocalDynamic { length: 12 });
    let gd = Some(GeneralDynamic);
    assert_eq!(kinds("tls_main.pic"), [ld12, gd, gd]);
    assert_eq!(kinds("tls_main.noplt"), [Some(LocalDynamic { length: 13 }), gd, gd]);
    // @end
}

#[test]
fn relaxed_as_ld_relaxes() {
    // @listing relaxed
    // Every TLS program's code is ld's, byte for byte.
    for name in TLS_PROGRAMS {
        assert_eq!(
            Some(section(&exe(name), ".text")),
            ld_contents(name, ".text"),
            "{name}"
        );
    }
    // Initial exec: movq table@gottpoff(%rip), %rbx became movq $-0x20, %rbx.
    let (_, code) = main_code("tls");
    assert_eq!(code[0x13..0x1a], [0x48, 0xc7, 0xc3, 0xe0, 0xff, 0xff, 0xff]);
    // Clang's addq word@gottpoff(%rip), %rsi became leaq -0x38(%rsi), %rsi.
    let (_, code) = main_code("tls_clang");
    assert_eq!(code[0x2e..0x35], [0x48, 0x8d, 0xb6, 0xc8, 0xff, 0xff, 0xff]);
    // General dynamic: the lea and the call to __tls_get_addr became
    // movq %fs:0, %rax; leaq -0x20(%rax), %rax, 16 bytes for 16.
    let (_, code) = main_code("tls_pic");
    assert_eq!(
        code[0x34..0x44],
        [
            0x64, 0x48, 0x8b, 0x04, 0x25, 0, 0, 0, 0, // mov %fs:0, %rax
            0x48, 0x8d, 0x80, 0xe0, 0xff, 0xff, 0xff, // lea -0x20(%rax), %rax
        ]
    );
    // Local dynamic: the module's block is the thread pointer minus the
    // block's size, so the call becomes data16 data16 data16 mov %fs:0, %rax,
    // and each DTPOFF32 the variable's TPOFF: hits is at -0x50.
    assert_eq!(
        code[4..0x10],
        [0x66, 0x66, 0x66, 0x64, 0x48, 0x8b, 0x04, 0x25, 0, 0, 0, 0]
    );
    assert_eq!(code[0x13..0x19], [0x8b, 0x80, 0xb0, 0xff, 0xff, 0xff]);
    // Through the GOT, the call is a byte longer: four prefixes.
    let (_, code) = main_code("tls_noplt");
    assert_eq!(code[4..9], [0x66, 0x66, 0x66, 0x66, 0x64]);
    // @end
}

#[test]
fn thread_locals_run() {
    // @listing tls-runs
    // counter is 40 in .tdata; bump makes it 41; table[2] is 9.
    for name in TLS_PROGRAMS.iter().filter(|&&n| n != "tls_align") {
        assert_eq!(oracle(&format!("{name}.ld.exit")), "50\n");
        if let Some(run) = run(name, &exe(name)) {
            assert_eq!(run.status, 50, "{name}");
            assert_eq!(run.stdout, b"thread\n", "{name}");
        }
    }
    // @end
}

#[test]
fn no_tls_get_addr_needed() {
    // @listing tls-get-addr
    // @unprinted Chapter 16 quotes this test's facts in prose
    // -fPIC code calls __tls_get_addr, which nothing here defines; the
    // relaxations remove every call, so, as with ld, the link succeeds and
    // the symbol isn't in the output.
    let main = object("tls_main.pic");
    let called = main.symbols.iter().find(|s| s.name == "__tls_get_addr");
    assert!(called.unwrap().is_undefined());
    let exe = Object::parse("tls_pic", exe("tls_pic")).unwrap();
    assert!(exe.symbols.iter().all(|s| s.name != "__tls_get_addr"));
    // Through the GOT, ld still gives __tls_get_addr a GOT entry, which
    // nothing reads; so does dowel, to match it: 8 bytes of zero.
    let noplt = exe_with_got("tls_noplt");
    assert_eq!(Some(noplt), ld_contents("tls_noplt", ".got"));
    // @end
}

/// The contents of `.got` in dowel's executable for `name`.
fn exe_with_got(name: &str) -> Vec<u8> {
    section(&exe(name), ".got")
}

#[test]
fn the_block_takes_the_strictest_alignment() {
    // @listing tls-align
    // @unprinted Chapter 16 quotes these numbers in prose and Challenge 16.1
    // tls_align.c's .tbss is aligned to 64 and its .tdata to 1. ld gives
    // the first TLS section, and so the template, the alignment of 64, and
    // the block's size is rounded up to it: one, at offset 0, is at -0x80.
    let objects = program("tls_align");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let tdata = link_.layout.output_section(".tdata").unwrap();
    assert_eq!((tdata.addr, tdata.align), (0x403fc0, 64));
    let tls = link_.layout.tls_segment().unwrap();
    assert_eq!((tls.memsz, tls.align, tls.size()), (0x43, 64, 0x80));
    assert_eq!(tls.tpoff(tdata.addr), -0x80);
    assert_eq!(our_segments("tls_align")[4], ld_segments("tls_align")[4]);
    assert_eq!(oracle("tls_align.ld.exit"), "3\n");
    if let Some(run) = run("tls_align", &exe("tls_align")) {
        assert_eq!(run.status, 3);
    }
    // @end
}

#[test]
fn an_unknown_sequence_is_an_error() {
    // @listing unknown-sequence
    // @unprinted Chapter 16 quotes this message in prose
    // Damage the lea before tls_main.pic.o's first TLSGD: dowel says so
    // rather than guess.
    let mut objects = program("tls_pic");
    let main = objects.iter().position(|o| o.name == "tls_main.pic.o").unwrap();
    let mut bytes = objects[main].bytes().to_vec();
    let (i, text) = objects[main].section(".text.startup").unwrap();
    let r = text.relocs.iter().find(|r| r.kind == R_X86_64_TLSGD).unwrap();
    let at = (objects[main].sections[i].offset + r.offset - 2) as usize;
    bytes[at] = 0x8b; // lea becomes mov
    objects[main] = Object::parse("tls_main.pic.o", bytes).unwrap();
    let e = link(&objects, Options::default()).unwrap_err().to_string();
    assert_eq!(
        e,
        "tls_main.pic.o:(.text.startup+0x38): relocation R_X86_64_TLSGD against \
         `table' is in an instruction sequence dowel can't relax"
    );
    // @end
}

#[test]
fn musl_sets_up_dowels_tls() {
    // @listing tls-musl
    // @unprinted Chapter 16 states this test's result in prose
    // musl's startup code copies the template dowel describes with PT_TLS.
    let dir = fixture("musl");
    if !dir.join("libc.a").exists() {
        eprintln!("skipped: no musl in fixtures/musl; run `cargo xtask musl`");
        return;
    }
    let musl = |name: &str| Input::Object(Object::read(&dir.join(name)).unwrap());
    let libc = std::fs::read(dir.join("libc.a")).unwrap();
    let inputs = vec![
        musl("crt1.o"),
        musl("crti.o"),
        Input::Object(object("tls_musl")),
        Input::Archive(Archive::parse("libc.a", &libc).unwrap()),
        musl("crtn.o"),
    ];
    let exe = link(&load(inputs).unwrap(), Options::default()).unwrap();
    for name in [".text", ".rodata", ".data"] {
        assert_eq!(
            Some(section(&exe, name)),
            ld_contents("tls_musl", name),
            "{name}"
        );
    }
    // Every symbol is ld's, the TLS ones as offsets in the template.
    let ours = Object::parse("tls_musl", exe.clone()).unwrap().symbol_table();
    let table = |text: &str| -> Vec<String> {
        let table = squeeze(text.split("Symbol table '.symtab'").nth(1).unwrap());
        table.lines().skip(2).map(String::from).collect()
    };
    assert_eq!(table(&ours), table(&oracle("tls_musl.ld.readelf")));
    assert_eq!(oracle("tls_musl.ld.stdout"), "per thread: 9 calls, total 42\n");
    if let Some(run) = run("tls_musl", &exe) {
        assert_eq!(run.status, 9);
        assert_eq!(run.stdout, b"per thread: 9 calls, total 42\n");
    }
    // @end
}
