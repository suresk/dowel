//! The examples in Chapter 25: `cargo test --test book_ch25`, linking
//! against glibc. They need glibc's files in `fixtures/glibc/` (`cargo
//! xtask musl` copies them); without them they say so and pass.
mod common;
use common::*;
use dowel::*;

// @listing libc-so-script
#[test]
fn libc_so_is_a_script() {
    let path = fixture("glibc/libc.so");
    if !path.exists() {
        eprintln!("skipped: no glibc files; run `cargo xtask musl`");
        return;
    }
    let text = std::fs::read_to_string(path).unwrap();
    let inputs = script_inputs(&text).unwrap();
    let named: Vec<(&str, bool)> =
        inputs.iter().map(|i| (i.path.as_str(), i.as_needed)).collect();
    assert_eq!(
        named,
        [
            ("/lib/x86_64-linux-gnu/libc.so.6", false),
            ("/usr/lib/x86_64-linux-gnu/libc_nonshared.a", false),
            ("/lib64/ld-linux-x86-64.so.2", true),
        ]
    );
}
// @end

// @listing glibc-inputs
// @unprinted the chapter describes the link line
/// The inputs of `program` as gcc gives them to ld for glibc (less the
/// options dowel doesn't take), with `-lc`'s script read as ld reads it,
/// or `None`, after saying so, without glibc's files. A `*_nopie`
/// program is linked as `gcc -no-pie` links it.
fn glibc_inputs(program: &str) -> Option<Vec<Input>> {
    let dir = fixture("glibc");
    if !dir.join("libc.so.6").exists() {
        eprintln!("skipped: no glibc files; run `cargo xtask musl`");
        return None;
    }
    let file = |name: &str| dir.join(name);
    let object = |name: &str| Input::Object(Object::read(&file(name)).unwrap());
    let script = std::fs::read_to_string(file("libc.so")).unwrap();
    let mut group = Vec::new();
    for input in script_inputs(&script).unwrap() {
        let base = input.path.rsplit('/').next().unwrap();
        let bytes = std::fs::read(file(base)).unwrap();
        group.push(if base.ends_with(".a") {
            Input::Archive(Archive::parse(&input.path, &bytes).unwrap())
        } else {
            let mut library = SharedLibrary::parse(&input.path, bytes).unwrap();
            library.as_needed = input.as_needed;
            Input::Shared(library)
        });
    }
    let pie = !program.ends_with("_nopie");
    let (crt, begin, end) = match pie {
        true => ("Scrt1.o", "crtbeginS.o", "crtendS.o"),
        false => ("crt1.o", "crtbegin.o", "crtend.o"),
    };
    Some(vec![
        object(crt),
        object("crti.o"),
        object(begin),
        Input::Object(common::object(program)),
        Input::Group(group),
        object(end),
        object("crtn.o"),
    ])
}

/// dowel's link of `program` against glibc, as a PIE unless its name
/// ends in `_nopie`.
fn link_glibc(program: &str) -> Option<Vec<u8>> {
    let (objects, shared, _) = load_dynamic(glibc_inputs(program)?).unwrap();
    let options = Options {
        shared,
        pie: !program.ends_with("_nopie"),
        interpreter: Some("/lib64/ld-linux-x86-64.so.2".into()),
        ..Options::default()
    };
    let exe = link(&objects, options).unwrap();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("dyn");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(program), &exe).unwrap();
    Some(exe)
}

#[test]
fn hello_glibc_as_ld_links_it() {
    let Some(exe) = link_glibc("hello_glibc") else { return };
    assert_eq!(hex(&sha1(&exe)), oracle("hello_glibc.ld.sha1").trim());
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("exe");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(&dir.join("hello_glibc"), &exe).unwrap();
    let Some(runner) = Runner::find() else { return };
    let run = runner.run_in(&dir.join("hello_glibc"), TOOLS_IMAGE).unwrap();
    assert_eq!(run.status, 5);
    assert_eq!(String::from_utf8_lossy(&run.stdout), "hello, glibc\nbye\n");
}
// @end

// @listing glibc-versions
#[test]
fn libc_so_6_has_versions() {
    let path = fixture("glibc/libc.so.6");
    if !path.exists() {
        eprintln!("skipped: no glibc files; run `cargo xtask musl`");
        return;
    }
    let bytes = std::fs::read(path).unwrap();
    let libc = SharedLibrary::parse("libc.so.6", bytes).unwrap();
    let mut versions: Vec<String> = Vec::new();
    for (i, s) in libc.symbols.iter().enumerate() {
        if s.name == "puts" || s.name == "__libc_start_main" {
            versions.push(libc.table_name(i));
        }
    }
    versions.sort();
    // puts has one version; __libc_start_main a new default and an old one,
    // kept for programs linked before glibc 2.34.
    assert_eq!(
        versions,
        [
            "__libc_start_main@@GLIBC_2.34",
            "__libc_start_main@GLIBC_2.2.5",
            "puts@@GLIBC_2.2.5",
        ]
    );
    // A name means its default version.
    let start = libc.definitions().filter(|s| s.name == "__libc_start_main");
    assert_eq!(start.count(), 1);
}
// @end

/// `bytes` in hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A non-PIE program against glibc: puts's address is its PLT entry's,
/// and crti.o's weak `__gmon_start__` keeps a GOT entry and an
/// `R_X86_64_GLOB_DAT` (Chapter 24).
#[test]
fn address_glibc_nopie_as_ld_links_it() {
    let name = "address_glibc_nopie";
    let Some(exe) = link_glibc(name) else { return };
    assert_eq!(hex(&sha1(&exe)), oracle(&format!("{name}.ld.sha1")).trim());
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("exe");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(&dir.join(name), &exe).unwrap();
    let Some(runner) = Runner::find() else { return };
    let run = runner.run_in(&dir.join(name), TOOLS_IMAGE).unwrap();
    assert_eq!((run.status, run.stdout), (7, b"equal\n".to_vec()));
}
