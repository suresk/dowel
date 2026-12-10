//! The examples in Chapter 17: `cargo test --test book_ch17`. They need
//! musl's files in `fixtures/musl/`, which `cargo xtask musl` copies out of
//! the fixture image; without them, each test says so and passes.
mod common;
use common::*;
use dowel::{Archive, Input, Object, Options, link, load, sha1};

// @listing musl-inputs
/// The inputs of a static musl link, as musl-gcc gives them to ld:
/// `crt1.o crti.o <program>.o libc.a crtn.o`. `None`, after saying so, if
/// musl's files haven't been copied.
fn musl_inputs(program: &str) -> Option<Vec<Input>> {
    let dir = fixture("musl");
    if !dir.join("libc.a").exists() {
        eprintln!("skipped: no musl in fixtures/musl; run `cargo xtask musl`");
        return None;
    }
    let musl_object = |name: &str| Object::read(&dir.join(name)).unwrap();
    let bytes = std::fs::read(dir.join("libc.a")).unwrap();
    Some(vec![
        Input::Object(musl_object("crt1.o")),
        Input::Object(musl_object("crti.o")),
        Input::Object(object(program)),
        Input::Archive(Archive::parse("libc.a", &bytes).unwrap()),
        Input::Object(musl_object("crtn.o")),
    ])
}

/// The archive members GNU ld loaded, from `ld -t -t`, named as dowel
/// names them: "libc.a(printf.lo)".
fn ld_loaded(program: &str) -> Vec<String> {
    let trace = oracle(&format!("{program}.ld.trace"));
    let members = trace.lines().filter_map(|l| l.strip_prefix('('));
    let named = members.map(|m| m.split_once(')').unwrap());
    named
        .map(|(archive, member)| {
            format!("{}({member})", archive.rsplit('/').next().unwrap())
        })
        .collect()
}

/// The symbol table of an executable as `readelf -s -W` prints it,
/// squeezed, one line per symbol.
fn symbols(text: &str) -> Vec<String> {
    let table = squeeze(text.split("Symbol table '.symtab'").nth(1).unwrap());
    table.lines().skip(2).map(String::from).collect()
}
// @end

#[test]
fn the_members_ld_loads() {
    // @listing musl-members
    let Some(inputs) = musl_inputs("hello_musl") else { return };
    let objects = load(inputs).unwrap();
    let names: Vec<&str> = objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names[..3], ["crt1.o", "crti.o", "hello_musl.o"]);
    assert_eq!(names[names.len() - 1], "crtn.o");
    // The members, in the order ld loaded them: printf needs vfprintf,
    // which needs more, member after member.
    let members: Vec<&str> = names[3..names.len() - 1].to_vec();
    assert_eq!(members, ld_loaded("hello_musl"));
    assert_eq!(members.len(), 45);
    // @end
}

#[test]
fn hello_musl_runs() {
    // @listing musl-runs
    let Some(inputs) = musl_inputs("hello_musl") else { return };
    let exe = link(&load(inputs).unwrap(), Options::default()).unwrap();
    assert_eq!(oracle("hello_musl.ld.stdout"), "Hello, dowel! 42\n");
    if let Some(run) = run("hello_musl", &exe) {
        assert_eq!(run.status, 0);
        assert_eq!(run.stdout, b"Hello, dowel! 42\n");
    }
    // @end
}

#[test]
fn hello_musl_as_ld_links_it() {
    // @listing musl-same
    let Some(inputs) = musl_inputs("hello_musl") else { return };
    let exe = link(&load(inputs).unwrap(), Options::default()).unwrap();
    let ours = Object::parse("hello_musl", exe.clone()).unwrap();
    // The code, the constants and the data are ld's, byte for byte.
    for name in [".text", ".rodata", ".data"] {
        let (i, _) = ours.section(name).unwrap();
        assert_eq!(
            Some(ours.data(i).to_vec()),
            ld_contents("hello_musl", name),
            "{name}"
        );
    }
    // Every symbol is at ld's address.
    let theirs = oracle("hello_musl.ld.readelf");
    assert_eq!(symbols(&ours.symbol_table()), symbols(&theirs));
    // The file isn't ld's only because ld keeps the debugging sections of
    // musl's crt files, which dowel drops: every other section header is
    // ld's, and every loaded section is at ld's address and file offset.
    let hex: String = sha1(&exe).iter().map(|b| format!("{b:02x}")).collect();
    assert_ne!(hex, oracle("hello_musl.ld.sha1").trim());
    let ld = squeeze(&oracle("hello_musl.ld.readelf"));
    let ld_names: Vec<&str> = ld
        .lines()
        .filter_map(|l| l.strip_prefix('[')?.split_once("] ")?.1.split(' ').next())
        .filter(|n| !n.starts_with(".debug_"))
        .collect();
    let names: Vec<&str> = ours.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names[1..], ld_names[2..]); // after the heading and NULL
    for s in ours.sections.iter().filter(|s| s.addr != 0) {
        let row = format!("{:016x} {:06x} {:06x}", s.addr, s.offset, s.size);
        assert!(
            ld.contains(&format!(" {} ", row.split(' ').next().unwrap())),
            "{}",
            s.name
        );
    }
    // @end
}

#[test]
fn musl_sets_up_dowels_tls() {
    // @listing tls-musl
    // @unprinted Chapter 16 states this test's result in prose
    // musl's startup code copies the template dowel describes with PT_TLS.
    // It needs Chapter 16, which a reader may skip.
    if !written(16) {
        return;
    }
    let Some(inputs) = musl_inputs("tls_musl") else { return };
    let exe = link(&load(inputs).unwrap(), Options::default()).unwrap();
    let ours = Object::parse("tls_musl", exe.clone()).unwrap();
    for name in [".text", ".rodata", ".data"] {
        let (i, _) = ours.section(name).unwrap();
        assert_eq!(
            Some(ours.data(i).to_vec()),
            ld_contents("tls_musl", name),
            "{name}"
        );
    }
    // Every symbol is ld's, the TLS ones as offsets in the template.
    let theirs = oracle("tls_musl.ld.readelf");
    assert_eq!(symbols(&ours.symbol_table()), symbols(&theirs));
    assert_eq!(oracle("tls_musl.ld.stdout"), "per thread: 9 calls, total 42\n");
    if let Some(run) = run("tls_musl", &exe) {
        assert_eq!(run.status, 9);
        assert_eq!(run.stdout, b"per thread: 9 calls, total 42\n");
    }
    // @end
}
