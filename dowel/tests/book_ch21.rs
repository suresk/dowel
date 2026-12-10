//! The examples in Chapter 21: `cargo test --test book_ch21`. Static
//! position-independent executables, compared with GNU ld's links of the
//! programs in `fixtures/programs_pie.txt` (`ld -static -pie
//! --no-dynamic-linker -z text`) and of musl's programs with `rcrt1.o`. The
//! musl tests need `cargo xtask musl`; without it they say so and pass.
mod common;
use common::*;
use dowel::{Archive, Input, Link, Object, Options, link, load, sha1};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The names of the programs in `programs_pie.txt`.
fn pie_programs() -> Vec<String> {
    let list = std::fs::read_to_string(fixture("programs_pie.txt")).unwrap();
    let names = list.lines().filter(|l| !l.starts_with('#') && !l.is_empty());
    names.map(|l| l.split(':').next().unwrap().to_string()).collect()
}

// @listing every-pie
#[test]
fn every_pie_as_ld_links_it() {
    let mut differ = Vec::new();
    for name in pie_programs() {
        if fixture(&format!("oracle/{name}.ld.status")).exists() {
            continue; // ld refused it
        }
        let exe = link(&program(&name), options(&name)).unwrap();
        if hex(&sha1(&exe)) != oracle(&format!("{name}.ld.sha1")).trim() {
            let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("pie");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(&name), &exe).unwrap();
            differ.push(name);
        }
    }
    // ld turns plain GOTPCREL into lea, as in a static executable (Chapter
    // 9); the other three call through a PLT, which is Chapter 24's.
    let expected = ["undef_weak_pie", "got_norelax_pie", "tls_pic_pie"];
    // @hide
    // With Chapter 24's PLT the TLS PIEs are ld's, byte for byte, and
    // undef_weak_pie differs only where ld slips (book_ch24.rs).
    assert_eq!(differ, ["undef_weak_pie", "got_norelax_pie"]);
    let differ = [&expected[..], &["tls_clang_pic_pie"]].concat();
    // @show
    assert_eq!(differ, [&expected[..], &["tls_clang_pic_pie"]].concat());
}
// @end

// @listing relatives
// @unprinted Section 21.7 of the book describes it
#[test]
fn addresses_that_move() {
    // data.c's table of pointers: four R_X86_64_RELATIVE, as ld's.
    let objects = program("data_pie");
    let link_ = Link::new(&objects, options("data_pie")).unwrap();
    let ours: Vec<String> = link_
        .relatives()
        .iter()
        .map(|(at, value)| {
            format!("{at:016x} 0000000000000008 R_X86_64_RELATIVE {value:x}")
        })
        .collect();
    let ld = squeeze(&oracle("data_pie.ld.dynamic"));
    let ld: Vec<&str> = ld.lines().filter(|l| l.contains("RELATIVE")).collect();
    assert_eq!(ours, ld);
    assert_eq!(link_.layout.base, 0);
}
// @end

// @listing no-32-bit
// @unprinted Section 21.7 of the book describes it
#[test]
fn no_32_bit_addresses_in_a_pie() {
    // far.o's movl $far, %eax: ld refuses it, though far is absolute.
    let error = link(&program("far_pie"), options("far_pie")).unwrap_err();
    let ours = "R_X86_64_32 against `far' can not be used when making a PIE object";
    assert!(error.to_string().contains(ours));
    let ld = "R_X86_64_32 against symbol `far' can not be used when making a PIE \
              object";
    assert!(oracle("far_pie.ld.stderr").contains(ld));
}
// @end

// @listing musl-pie
// @unprinted Section 21.8 of the book describes what it compares
/// musl's inputs for a static PIE of `program`, as musl-gcc -static-pie
/// gives them to ld, or `None`, after saying so, without musl's files.
fn musl_pie_inputs(program: &str) -> Option<Vec<Input>> {
    let dir = fixture("musl");
    if !dir.join("rcrt1.o").exists() {
        eprintln!("skipped: no rcrt1.o in fixtures/musl; run `cargo xtask musl`");
        return None;
    }
    let musl_object = |name: &str| Object::read(&dir.join(name)).unwrap();
    let bytes = std::fs::read(dir.join("libc.a")).unwrap();
    Some(vec![
        Input::Object(musl_object("rcrt1.o")),
        Input::Object(musl_object("crti.o")),
        Input::Object(object(program)),
        Input::Archive(Archive::parse("libc.a", &bytes).unwrap()),
        Input::Object(musl_object("crtn.o")),
    ])
}

/// Checks dowel's static PIE of musl program `name` against ld's: the same
/// loaded sections at the same addresses, the same program headers, the
/// same `.dynamic`, and the same output when run.
fn musl_pie_as_ld_links_it(name: &str, stdout: &str) {
    let Some(inputs) = musl_pie_inputs(name) else { return };
    let objects = load(inputs).unwrap();
    let exe = link(&objects, Options { pie: true, ..Options::default() }).unwrap();
    let ours = Object::parse("dowel", exe.clone()).unwrap();
    let ld = oracle(&format!("{name}_pie.ld.readelf"));
    // Every loaded section's header line, and every program header, is ld's.
    let table = squeeze(&ours.section_table());
    for line in table.lines().filter(|l| l.contains(" A ") || l.contains(" WA ")) {
        let line = line.split_once("] ").unwrap().1;
        assert!(squeeze(&ld).contains(line), "{name}: not ld's: {line}");
    }
    let program_headers = squeeze(&dowel::program_headers(&ours.segments));
    for line in program_headers.lines().skip(1) {
        assert!(squeeze(&ld).contains(line), "{name}: not ld's: {line}");
    }
    for section in [".dynamic", ".got", ".got.plt", ".hash", ".gnu.hash"] {
        let Some((i, _)) = ours.section(section) else { continue };
        let ld = oracle(&format!("{name}_pie.ld{section}.hex"));
        let ld: String = ld.split_whitespace().collect();
        assert_eq!(hex(ours.data(i)), ld, "{name}: {section}");
    }
    if let Some(run) = run(&format!("{name}_pie"), &exe) {
        assert_eq!(String::from_utf8_lossy(&run.stdout), stdout);
        let exit = oracle(&format!("{name}_pie.ld.exit"));
        assert_eq!(run.status.to_string(), exit.trim());
    }
}

#[test]
fn musl_hello_as_a_static_pie() {
    musl_pie_as_ld_links_it("hello_musl", "Hello, dowel! 42\n");
}

#[test]
fn musl_tls_as_a_static_pie() {
    let stdout = oracle("tls_musl_pie.ld.stdout");
    musl_pie_as_ld_links_it("tls_musl", &stdout);
}
// @end
