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
// @unprinted the test for Challenge 24.4's bug, fixed; the prose may print it
#[test]
fn a_function_whose_address_is_taken_is_its_plt_entry() {
    // dyn_address.c, compiled -fno-pie, takes puts's address with an
    // R_X86_64_32S. ld gives puts its PLT entry as its value in .dynsym,
    // among the names the executable defines, so that dlsym finds the
    // same address.
    let Some(exe) = link_musl("dyn_address") else { return };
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
    if let Some(run) = run_in_tools("dyn_address", &exe) {
        assert_eq!((run.status, run.stdout), (6, b"equal\n".to_vec()));
    }
}
// @end

/// dowel's link of musl program `program` against `libc.so`, as
/// `fixtures/inside.sh` links it, or `None` without musl's files.
fn link_musl(program: &str) -> Option<Vec<u8>> {
    let dir = fixture("musl");
    if !dir.join("libc.so").exists() {
        eprintln!("skipped: no libc.so in fixtures/musl; run `cargo xtask musl`");
        return None;
    }
    let musl = |name: &str| Input::Object(Object::read(&dir.join(name)).unwrap());
    let bytes = std::fs::read(dir.join("libc.so")).unwrap();
    let libc = SharedLibrary::parse("/usr/lib/x86_64-linux-musl/libc.so", bytes);
    let inputs = vec![
        musl("crt1.o"),
        musl("crti.o"),
        Input::Object(object(program)),
        Input::Shared(libc.unwrap()),
        musl("crtn.o"),
    ];
    let (objects, shared, _) = load_dynamic(inputs).unwrap();
    let options = Options {
        shared,
        interpreter: Some("/lib/ld-musl-x86_64.so.1".into()),
        ..Options::default()
    };
    Some(link(&objects, options).unwrap())
}

/// Runs `exe` in the fixture image, which has musl's dynamic linker.
fn run_in_tools(name: &str, exe: &[u8]) -> Option<Run> {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("exe");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(&dir.join(name), exe).unwrap();
    let runner = Runner::find()?;
    Some(runner.run_in(&dir.join(name), TOOLS_IMAGE).unwrap())
}

/// `bytes` as `od -An -tx1` prints them, squeezed.
fn spaced(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

/// `bytes` in hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
