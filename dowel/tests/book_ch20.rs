//! The examples in Chapter 20: `cargo test --test book_ch20`. The Lua and
//! minigzip tests need `cargo xtask scoreboard` to have run (it builds them
//! and links them with GNU ld and lld into `target/scoreboard/`) and musl's
//! files in `fixtures/musl/` (`cargo xtask musl`); without them, they say so
//! and pass. The scoreboard's sizes and times are printed, never checked.
mod common;
use common::*;
use dowel::{Archive, Input, Link, Object, Options, link, load, sha1};
use std::path::{Path, PathBuf};

const SHF_ALLOC: u64 = 2;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// @listing relro-local-first
#[test]
fn data_rel_ro_local_comes_first() {
    // Lua's linit.o has .data.rel.ro; its other files, .data.rel.ro.local.
    // ld's script takes all of the second before any of the first.
    let objects = program("relro_order");
    let link_ = Link::new(&objects, options("relro_order")).unwrap();
    let out = link_.layout.output_section(".data.rel.ro").unwrap();
    let names: Vec<&str> = out
        .pieces
        .iter()
        .filter_map(|&(piece, _)| match piece {
            dowel::Piece::Input { file, index } => {
                Some(objects[file].sections[index].name.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(names, [".data.rel.ro.local", ".data.rel.ro"]);
    let exe = link(&objects, options("relro_order")).unwrap();
    assert_eq!(hex(&sha1(&exe)), oracle("relro_order.ld.sha1").trim());
    if let Some(run) = run("relro_order", &exe) {
        assert_eq!(run.status, 5);
    }
}
// @end

// @listing scoreboard-inputs
/// The scoreboard's directory, if `cargo xtask scoreboard` and `cargo
/// xtask musl` have run; otherwise `None`, after saying so.
fn scoreboard() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/scoreboard");
    if !dir.join("out/lua.ld").exists() || !fixture("musl/libc.a").exists() {
        eprintln!("skipped: run `cargo xtask musl` and `cargo xtask scoreboard`");
        return None;
    }
    Some(dir)
}

/// musl-gcc's static link line for `program` (its object, then its
/// library), as dowel's inputs.
fn inputs(dir: &Path, program: &str, library: &str) -> Vec<Input> {
    let musl = |name: &str| Object::read(&fixture(&format!("musl/{name}"))).unwrap();
    let archive = |path: PathBuf| {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Input::Archive(Archive::parse(&name, &bytes).unwrap())
    };
    let obj = dir.join("obj");
    vec![
        Input::Object(musl("crt1.o")),
        Input::Object(musl("crti.o")),
        Input::Object(Object::read(&obj.join(format!("{program}.o"))).unwrap()),
        archive(obj.join(library)),
        archive(fixture("musl/libc.a")),
        Input::Object(musl("crtn.o")),
    ]
}
// @end

// @listing as-ld-links-it
/// Checks that dowel's link of `program` is GNU ld's in everything but
/// ld's copies of the `.debug_*` sections of musl's crt files: every loaded
/// section at ld's address with ld's bytes, ld's program headers, and ld's
/// symbol and string tables.
fn as_ld_links_it(program: &str, library: &str) {
    let Some(dir) = scoreboard() else { return };
    let objects = load(inputs(&dir, program, library)).unwrap();
    let ours = link(&objects, Options::default()).unwrap();
    let ours = Object::parse("dowel", ours).unwrap();
    let ld = Object::read(&dir.join(format!("out/{program}.ld"))).unwrap();
    let wanted = |o: &Object| -> Vec<String> {
        o.sections
            .iter()
            .enumerate()
            .filter(|(_, s)| s.flags & SHF_ALLOC != 0 || s.name.ends_with("tab"))
            .filter(|(_, s)| s.name != ".shstrtab")
            .map(|(i, s)| {
                format!("{} {:#x} {}", s.name, s.addr, hex(&sha1(o.data(i))))
            })
            .collect()
    };
    assert_eq!(wanted(&ours), wanted(&ld), "{program}");
    assert_eq!(ours.segments, ld.segments, "{program}");
    let debug = ld.sections.iter().filter(|s| s.name.starts_with(".debug_"));
    assert_eq!(debug.count(), 9); // from musl's crt files
}

#[test]
fn lua_as_ld_links_it() {
    as_ld_links_it("lua", "liblua.a");
}

#[test]
fn minigzip_as_ld_links_it() {
    as_ld_links_it("minigzip", "libz.a");
}
// @end
