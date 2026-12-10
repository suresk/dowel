//! The examples in Chapter 23: `cargo test --test book_ch23`, linking
//! programs against musl's shared C library as GNU ld links them. They
//! need `cargo xtask musl`; without it they say so and pass.
mod common;
use common::*;
use dowel::*;

/// `bytes` in hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// @listing dyn-musl
// @unprinted the chapter describes what it compares
/// dowel's link of `program` against musl's `libc.so`, as ld's line in
/// `fixtures/inside.sh` links it, or `None`, after saying so, without
/// musl's files.
fn link_against_libc_so(program: &str) -> Option<Vec<u8>> {
    link_variant(program, "")
}

/// As `link_against_libc_so`, for `variant` "" or "_pie" (with `-pie`
/// and `Scrt1.o`).
fn link_variant(program: &str, variant: &str) -> Option<Vec<u8>> {
    let dir = fixture("musl");
    if !dir.join("libc.so").exists() {
        eprintln!("skipped: no libc.so in fixtures/musl; run `cargo xtask musl`");
        return None;
    }
    let musl_object = |name: &str| Object::read(&dir.join(name)).unwrap();
    let bytes = std::fs::read(dir.join("libc.so")).unwrap();
    // ld records the library under the name the link line gave it.
    let libc = SharedLibrary::parse("/usr/lib/x86_64-linux-musl/libc.so", bytes);
    let inputs = vec![
        Input::Object(musl_object(if variant == "_pie" {
            "Scrt1.o"
        } else {
            "crt1.o"
        })),
        Input::Object(musl_object("crti.o")),
        Input::Object(object(program)),
        Input::Shared(libc.unwrap()),
        Input::Object(musl_object("crtn.o")),
    ];
    let (objects, shared, _) = load_dynamic(inputs).unwrap();
    let options = Options {
        shared,
        interpreter: Some("/lib/ld-musl-x86_64.so.1".into()),
        pie: variant == "_pie",
        ..Options::default()
    };
    Some(link(&objects, options).unwrap())
}

/// Checks dowel's link of musl program `name` against `libc.so` with
/// ld's: every section header, program header and symbol the same, the
/// same bytes in every section the dynamic linker reads, and the same
/// output when run. The one difference: ld copies the inputs' debugging
/// information (musl's `crt1.o` has some), which dowel leaves out.
fn as_ld_links_it(name: &str) {
    let (program, variant) = match name.rsplit_once('_') {
        Some((p, "pie")) => (p, "_pie"),
        _ => (name, ""),
    };
    let exe = match variant {
        "" => link_against_libc_so(program),
        _ => link_variant(program, variant),
    };
    let Some(exe) = exe else { return };
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("dyn");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), &exe).unwrap();
    let ours = Object::parse("dowel", exe.clone()).unwrap();
    let ld = squeeze(&oracle(&format!("{name}.ld.readelf")));
    let table = squeeze(&ours.section_table());
    for line in table.lines().filter(|l| l.contains("] .")) {
        let line = line.split_once("] ").unwrap().1;
        let line = line.split_whitespace().next().unwrap();
        assert!(ld.contains(&format!("] {line} ")), "{name}: {line}");
    }
    let ld_sections =
        ld.lines().filter(|l| l.contains("] .") && l.contains(" PROGBITS"));
    for line in ld_sections.filter(|l| !l.contains(" A") && !l.contains(" W")) {
        let s = line.split_once("] ").unwrap().1.split_whitespace().next().unwrap();
        assert!(s.starts_with(".debug_") || s == ".comment", "{name}: {s}");
    }
    let program_headers = squeeze(&dowel::program_headers(&ours.segments));
    for line in program_headers.lines().skip(1) {
        assert!(ld.contains(line), "{name}: not ld's: {line}");
    }
    for section in [
        ".hash",
        ".gnu.hash",
        ".dynsym",
        ".dynstr",
        ".rela.dyn",
        ".rela.plt",
        ".plt",
        ".plt.got",
        ".got",
        ".got.plt",
        ".dynamic",
        ".eh_frame",
    ] {
        let path = fixture(&format!("oracle/{name}.ld{section}.hex"));
        let Some((i, _)) = ours.section(section) else {
            assert!(!path.exists(), "{name}: no {section}");
            continue;
        };
        let ld = oracle(&format!("{name}.ld{section}.hex"));
        let ld: String = ld.split_whitespace().collect();
        assert_eq!(hex(ours.data(i)), ld, "{name}: {section}");
    }
    if let Some(run) = run_dynamic(name, &exe) {
        assert_eq!(run.stdout, oracle(&format!("{name}.ld.stdout")).as_bytes());
        let exit = oracle(&format!("{name}.ld.exit"));
        assert_eq!(run.status.to_string(), exit.trim());
    }
}

/// As `run`, in the image with musl's dynamic linker and `libc.so`.
fn run_dynamic(name: &str, exe: &[u8]) -> Option<Run> {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("exe");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(&dir.join(name), exe).unwrap();
    let runner = Runner::find()?;
    Some(runner.run_in(&dir.join(name), TOOLS_IMAGE).unwrap())
}

#[test]
fn dyn_musl_as_ld_links_it() {
    as_ld_links_it("dyn_musl");
}
// @end

#[test]
fn the_others_as_ld_links_them() {
    for name in [
        "dyn_plt",
        "dyn_stdout",
        "dyn_weak",
        "dyn_musl_pie",
        "dyn_plt_pie",
        "dyn_stdout_pie",
        "dyn_weak_pie",
    ] {
        as_ld_links_it(name);
    }
}
