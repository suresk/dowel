//! The examples in Chapter 24: `cargo test --test book_ch24`, the
//! procedure linkage table.
mod common;
use common::*;
use dowel::*;

// @listing plt-code
#[test]
fn plt_entries_as_ld_writes_them() {
    // dyn_musl's PLT, from ld's link: the first entry at 0x401010, and
    // __libc_start_main's, whose .got.plt word is at 0x404000.
    let ld = oracle("dyn_musl.ld.plt.hex");
    let ld: Vec<u8> =
        ld.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect();
    let got_plt = 0x403fe8;
    let mut ours = plt_header(0x401010, got_plt).to_vec();
    ours.extend(plt_entry(0, 0x401020, got_plt + 24, 0x401010));
    assert_eq!(ours, ld);
}
// @end

// @listing tls-plt
#[test]
fn a_relaxed_tls_call_keeps_its_plt_entry() {
    // The general-dynamic TLS sequence calls __tls_get_addr@PLT. In a static
    // PIE ld relaxes the call away but has already made a PLT entry, a
    // .got.plt word and a .rela.plt relocation for it, which stay, zero.
    for name in ["tls_pic_pie", "tls_clang_pic_pie"] {
        let exe = link(&program(name), options(name)).unwrap();
        assert_eq!(hex(&sha1(&exe)), oracle(&format!("{name}.ld.sha1")).trim());
        let ours = Object::parse(name, exe).unwrap();
        let (plt, _) = ours.section(".plt").unwrap();
        assert_eq!(ours.data(plt)[16..], [0; 16]);
        let (rela, _) = ours.section(".rela.plt").unwrap();
        assert_eq!(ours.data(rela), [0; 24]); // R_X86_64_NONE
    }
}
// @end

// @listing plt-got-slip
#[test]
fn ld_jumps_one_byte_past_the_got_entry() {
    // undef_weak.c calls `maybe`, a weak name nothing defines, after
    // testing its GOT entry: the call gets a .plt.got entry, a jump
    // through that same entry. ld's jump reads from one byte past it:
    // ld marks an entry it has filled by setting bit 0 of its offset, and
    // forgets to clear the bit here. The jump never runs, as `maybe` is 0.
    // dowel jumps through the entry itself: a deliberate difference.
    let name = "undef_weak_pie";
    let exe = link(&program(name), options(name)).unwrap();
    let ours = Object::parse(name, exe).unwrap();
    let (i, s) = ours.section(".plt.got").unwrap();
    let (_, got) = ours.section(".got").unwrap();
    let field = i32::from_le_bytes(ours.data(i)[2..6].try_into().unwrap());
    let slot = (s.addr + 6).wrapping_add_signed(field.into());
    assert_eq!(slot, got.addr);
    let ld = oracle(&format!("{name}.ld.objdump"));
    let at = format!("    {:x}:", s.addr);
    let ld_jump = ld.lines().find(|l| l.starts_with(&at)).unwrap();
    assert!(ld_jump.contains(&format!("# {:x} ", got.addr + 1)), "{ld_jump}");
    // Everything else is ld's.
    assert_eq!(ours.data(i)[..2], [0xff, 0x25]);
    assert_eq!(ours.data(i)[6..], [0x66, 0x90]);
}
// @end

// @listing canonical-address
// @unprinted Section 24.6 describes what it checks
#[test]
fn a_function_whose_address_is_taken_is_its_plt_entry() {
    // dyn_address.c, compiled -fno-pie, takes puts's address with an
    // R_X86_64_32S. ld gives puts its PLT entry as its value in .dynsym,
    // among the names the executable defines, so that dlsym finds the
    // same address.
    let Some(exe) = link_against_libc_so("dyn_address") else { return };
    let ours = Object::parse("dyn_address", exe.clone()).unwrap();
    for section in [".dynsym", ".gnu.hash", ".hash", ".dynstr", ".plt", ".rela.plt"] {
        let (i, _) = ours.section(section).unwrap();
        let ld = oracle(&format!("dyn_address.ld{section}.hex"));
        assert_eq!(
            spaced(ours.data(i)),
            squeeze(&ld).replace('\n', " "),
            "{section}"
        );
    }
    if let Some(run) = run_dynamic("dyn_address", &exe) {
        assert_eq!((run.status, run.stdout), (6, b"equal\n".to_vec()));
    }
}
// @end

/// `bytes` as `od -An -tx1` prints them, squeezed.
fn spaced(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

/// `bytes` in hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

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

// @listing dyn-musl-whole
// @unprinted Chapter 24 states the result in the prose
#[test]
fn the_dynamic_programs_as_ld_links_them() {
    // With the PLT, the programs Chapter 23 linked are ld's in every
    // section the dynamic linker reads, and they run. dyn_weak's GOT is in
    // ld's order only once Chapter 25 sorts it by ld's walk.
    let mut names = vec![
        "dyn_musl",
        "dyn_plt",
        "dyn_stdout",
        "dyn_musl_pie",
        "dyn_plt_pie",
        "dyn_stdout_pie",
    ];
    if written(25) {
        names.extend(["dyn_weak", "dyn_weak_pie"]);
    }
    for name in names {
        as_ld_links_it(name);
    }
}
// @end
