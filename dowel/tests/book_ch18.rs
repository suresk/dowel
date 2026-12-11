//! The examples in Chapter 18: `cargo test --test book_ch18`. The musl
//! examples need musl's files in `fixtures/musl/` (`cargo xtask musl`).
mod common;
use common::*;
use dowel::{
    Archive, Input, Kind, Link, Object, Options, kept_by_script, link, load, sha1,
};

/// dowel's executable for `name`, with the options on its line.
fn exe(name: &str) -> Vec<u8> {
    link(&program(name), options(name)).unwrap()
}

/// The bytes of `exe`'s section `name`.
fn section(exe: &[u8], name: &str) -> Option<Vec<u8>> {
    let exe = Object::parse("exe", exe.to_vec()).unwrap();
    exe.section(name).map(|(i, _)| exe.data(i).to_vec())
}

/// `bytes` as hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The (kind, size in the output) of each entry `.eh_frame` input section
/// of `object` keeps, in a link of `program`.
fn kept_entries(program_name: &str, object: &str) -> Vec<(&'static str, u64)> {
    let objects = program(program_name);
    let link_ = Link::new(&objects, options(program_name)).unwrap();
    let file = objects.iter().position(|o| o.name == object).unwrap();
    let (index, _) = objects[file].section(".eh_frame").unwrap();
    let edited = link_.layout.eh_frames.section(file, index).unwrap();
    let kept = edited.entries.iter().filter(|e| e.kept);
    kept.map(|e| {
        let kind = match e.kind {
            Kind::Cie { .. } => "CIE",
            Kind::Fde { .. } => "FDE",
            Kind::Terminator => "end",
        };
        (kind, e.out_size())
    })
    .collect()
}

#[test]
fn trailing_nops_trimmed() {
    // @listing trimmed
    // @unprinted Chapter 18 states these sizes in the prose
    // answer.o's FDE ends in seven DW_CFA_nops, which pad it to 0x18
    // bytes; ld drops them, and pads to a multiple of 4: 0x14.
    let answer = object("answer");
    let (i, eh) = answer.section(".eh_frame").unwrap();
    assert_eq!(eh.size, 0x30);
    assert_eq!(answer.data(i)[0x29..0x30], [0; 7]);
    assert_eq!(kept_entries("answer", "answer.o"), [("CIE", 0x18), ("FDE", 0x14)]);
    let ours = section(&exe("answer"), ".eh_frame").unwrap();
    assert_eq!(ours.len(), 0x2c);
    assert_eq!(Some(ours), ld_contents("answer", ".eh_frame"));
    // @end
}

#[test]
fn one_cie_for_all() {
    // @listing one-cie
    // answer.o and lib.o each have a CIE; they are the same, so the
    // output keeps answer.o's and lib.o's FDEs point back at it. answer.o's
    // FDE grows again by 4 bytes of DW_CFA_nop, to fill the gap the
    // alignment of lib.o's .eh_frame (8) leaves before it.
    assert_eq!(kept_entries("eh_merge", "lib.o"), [("FDE", 0x14), ("FDE", 0x14)]);
    let ours = section(&exe("eh_merge"), ".eh_frame").unwrap();
    assert_eq!(ours.len(), 0x58);
    assert_eq!(ours[0x18..0x1c], [0x14, 0, 0, 0]); // answer.o's FDE: 0x18 bytes
    let cie_pointer =
        |at: usize| u32::from_le_bytes(ours[at + 4..at + 8].try_into().unwrap());
    assert_eq!(cie_pointer(0x30), 0x34); // 0x30 + 4 - 0x34 = 0, the CIE
    assert_eq!(Some(ours), ld_contents("eh_merge", ".eh_frame"));
    // @end
}

#[test]
fn every_eh_frame_as_ld_writes_it() {
    // @listing every-eh-frame
    // @unprinted Chapter 18 states the count in the prose
    let mut compared = 0;
    for name in programs() {
        let Ok(exe) = link(&program(&name), options(&name)) else { continue };
        if let Some(ld) = ld_contents(&name, ".eh_frame") {
            assert_eq!(section(&exe, ".eh_frame"), Some(ld), "{name}");
            compared += 1;
        }
    }
    // Every program ld wrote an .eh_frame for: 46 once all are written.
    let with =
        programs().into_iter().filter(|n| ld_contents(n, ".eh_frame").is_some());
    assert_eq!(compared, with.count());
    // @end
}

#[test]
fn every_file_as_ld_writes_it() {
    // @listing whole-files
    // @unprinted Chapter 18 states the result in the prose
    // With .eh_frame edited, every executable is ld's, byte for byte, but
    // for the two whose GOT ld relaxes and dowel keeps (Chapter 9).
    let mut differ = Vec::new();
    for name in programs() {
        let Ok(ours) = link(&program(&name), options(&name)) else { continue };
        let theirs = oracle(&format!("{name}.ld.sha1"));
        if hex(&sha1(&ours)) != theirs.trim() {
            differ.push(name);
        }
    }
    assert_eq!(differ, ["got", "got_norelax"]);
    // @end
}

#[test]
fn the_roots() {
    // @listing roots
    // @unprinted Chapter 18 describes these checks in the prose
    for name in [".init", ".fini", ".init_array", ".init_array.00101", ".ctors.65435"]
    {
        assert!(kept_by_script(name), "{name}");
    }
    for name in [".text", ".initfoo", ".data.init_array", ".eh_frame"] {
        assert!(!kept_by_script(name), "{name}");
    }
    // retained() is marked SHF_GNU_RETAIN ("R" in readelf's flags).
    assert!(oracle("gc_main.readelf").contains(".text.retained    PROGBITS"));
    let main = object("gc_main");
    let retained = main.section(".text.retained").unwrap().1;
    assert_eq!(retained.flags & dowel::elf::SHF_GNU_RETAIN, 0x20_0000);
    // @end
}

#[test]
fn collected_as_ld_collects() {
    // @listing collected
    // @unprinted Chapter 18 shows ld's report and quotes the results in the prose
    let objects = program("gc");
    let link_ = Link::new(&objects, options("gc")).unwrap();
    let ld = oracle("gc.ld.stderr");
    let ld: Vec<&str> = ld.lines().map(|l| l.strip_prefix("ld: ").unwrap()).collect();
    assert_eq!(link_.gc_report(), ld);
    assert_eq!(
        ld[0],
        "removing unused section '.text.unused_function' in file 'gc_main.o'"
    );
    // The constructor and retained() stay; so do main and used_helper.
    let exe = exe("gc");
    let symbols = Object::parse("gc", exe.clone()).unwrap().symbol_table();
    for name in ["setup", "retained", "main", "used_helper"] {
        assert!(symbols.contains(&format!(" {name}\n")), "{name}");
    }
    for name in ["unused_function", "unused_helper", "unused_table", "spare"] {
        assert!(!symbols.contains(&format!(" {name}\n")), "{name}");
    }
    // Their FDEs went with them: 4 of gc_none's 6 are left.
    let fdes = |name: &str| {
        let objects = program(name);
        let link_ = Link::new(&objects, options(name)).unwrap();
        let sections = link_.layout.eh_frames.sections.values();
        let entries = sections.flat_map(|s| s.entries.iter());
        entries.filter(|e| e.kept && matches!(e.kind, Kind::Fde { .. })).count()
    };
    assert_eq!((fdes("gc_none"), fdes("gc")), (6, 4));
    // The file is ld's, byte for byte, and smaller than without.
    assert_eq!(hex(&sha1(&exe)), oracle("gc.ld.sha1").trim());
    assert!(exe.len() < link(&program("gc_none"), Options::default()).unwrap().len());
    assert_eq!(oracle("gc.ld.exit"), "40\n");
    if let Some(run) = run("gc", &exe) {
        assert_eq!((run.status, &run.stdout[..]), (40, &b"kept\n"[..]));
    }
    // @end
}

#[test]
fn start_and_stop_keep_their_sections() {
    // @listing start-stop
    // @unprinted Chapter 18 states this result in the prose
    // Nothing refers to the "items" sections by name, but main uses
    // __start_items and __stop_items, so they stay, as with ld.
    let objects = program("start_stop_gc");
    let link_ = Link::new(&objects, options("start_stop_gc")).unwrap();
    assert!(link_.collected.is_empty());
    assert!(!fixture("oracle/start_stop_gc.ld.stderr").exists()); // ld: nothing
    let exe = exe("start_stop_gc");
    assert_eq!(hex(&sha1(&exe)), oracle("start_stop_gc.ld.sha1").trim());
    // @end
}

/// The inputs of a static musl link of fixture `program`, or `None`.
fn musl_inputs(program: &str) -> Option<Vec<Input>> {
    let dir = fixture("musl");
    if !dir.join("libc.a").exists() {
        eprintln!("skipped: no musl in fixtures/musl; run `cargo xtask musl`");
        return None;
    }
    let musl = |name: &str| Input::Object(Object::read(&dir.join(name)).unwrap());
    let bytes = std::fs::read(dir.join("libc.a")).unwrap();
    Some(vec![
        musl("crt1.o"),
        musl("crti.o"),
        Input::Object(object(program)),
        Input::Archive(Archive::parse("libc.a", &bytes).unwrap()),
        musl("crtn.o"),
    ])
}

#[test]
fn musl_hello_collected() {
    // @listing musl-gc
    // @unprinted Chapter 18 quotes these numbers and names in the prose
    let Some(inputs) = musl_inputs("hello_musl") else { return };
    let objects = load(inputs).unwrap();
    let options = Options { gc_sections: true, ..Options::default() };
    let link_ = Link::new(&objects, options).unwrap();
    // The 21 sections ld removes, in ld's order (ld names libc.a by the
    // path it was given).
    let ld = oracle("hello_musl_gc.ld.stderr");
    let ld: Vec<String> = ld
        .lines()
        .map(|l| {
            l.strip_prefix("ld: ").unwrap().replace("/usr/lib/x86_64-linux-musl/", "")
        })
        .collect();
    assert_eq!(link_.gc_report(), ld);
    assert_eq!(ld.len(), 21);
    let exe = link_.write().unwrap();
    for name in [".text", ".rodata", ".data", ".eh_frame"] {
        let ours = section(&exe, name);
        assert_eq!(ours, ld_contents("hello_musl_gc", name), "{name}");
    }
    // ld's files: 42,520 bytes, and 41,624 collected; dowel's are smaller
    // by the debugging sections of musl's crt files, which it drops.
    let size = |f: &str| oracle(f).trim().parse::<usize>().unwrap();
    assert_eq!(
        (size("hello_musl.ld.size"), size("hello_musl_gc.ld.size")),
        (42520, 41624)
    );
    let all =
        link(&load(musl_inputs("hello_musl").unwrap()).unwrap(), Options::default());
    assert!(exe.len() < all.unwrap().len());
    if let Some(run) = run("hello_musl_gc", &exe) {
        assert_eq!(run.stdout, b"Hello, dowel! 42\n");
    }
    // @end
}

#[test]
fn collected_code_has_no_undefined_references() {
    // gc_undef.c's only call to `missing` is in `unused`,
    // which --gc-sections collects; ld links it, and it exits 7.
    assert_eq!(oracle("gc_undef.ld.exit").trim(), "7");
    let exe = link(&program("gc_undef"), options("gc_undef")).unwrap();
    assert_eq!(hex(&sha1(&exe)), oracle("gc_undef.ld.sha1").trim());
    if let Some(run) = run("gc_undef", &exe) {
        assert_eq!(run.status, 7);
    }
    // Without --gc-sections, the call is kept, and so is the error.
    let options = dowel::Options::default();
    let error = link(&program("gc_undef"), options).unwrap_err().to_string();
    assert!(error.contains("undefined reference to `missing'"));
}
