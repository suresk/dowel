//! The examples in Chapter 13: `cargo test --test book_ch13`.
mod common;
use common::*;
use dowel::{AR_MAGIC, Archive, Input, Options, link, load};

/// `fixtures/obj/<name>`, read and parsed.
fn archive(name: &str) -> Archive {
    let bytes = std::fs::read(fixture(&format!("obj/{name}"))).unwrap();
    Archive::parse(name, &bytes).unwrap()
}

/// The objects dowel loads for `program`, by name.
fn loaded(program: &str) -> Vec<String> {
    common::program(program).into_iter().map(|o| o.name).collect()
}

/// The archive members GNU ld loaded for `program`, from the list `ld -t
/// -t` printed, named as dowel names them: "libmath.a(cube.o)".
fn ld_loaded(program: &str) -> Vec<String> {
    let trace = oracle(&format!("{program}.ld.trace"));
    let members = trace.lines().filter_map(|l| l.strip_prefix('('));
    members.map(|m| m.replacen(')', "(", 1) + ")").collect()
}

#[test]
fn the_members_of_an_archive() {
    // @listing members
    let bytes = std::fs::read(fixture("obj/libmath.a")).unwrap();
    assert!(bytes.starts_with(AR_MAGIC));
    // The first member is the symbol index, "/", and the second the long
    // names, "//"; the members proper follow.
    assert_eq!(&bytes[8..10], b"/ ");
    let math = archive("libmath.a");
    let names: Vec<&str> = math.members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        names,
        ["square.o", "cube.o", "unused.o", "a_member_with_a_long_name.o", "count.o"]
    );
    // The long name is in "//"; its member header says only "/0".
    let long = &math.members[3];
    assert_eq!(&bytes[long.offset..long.offset + 3], b"/0 ");
    // Each member is an object file, the same as the one ar was given.
    assert_eq!(math.members[1].data, object("cube").bytes());
    // @end
}

#[test]
fn the_symbol_index() {
    // @listing index
    let math = archive("libmath.a");
    let index: Vec<String> = math
        .index
        .iter()
        .map(|(name, m)| format!("{name} in {}", math.members[*m].name))
        .collect();
    let nm = oracle("libmath.nm");
    let ours = format!("Archive index:\n{}\n", index.join("\n"));
    assert!(nm.contains(&ours), "{ours}");
    // The index is big-endian, unlike the rest of an x86-64 link: the
    // count, 5, then the offset of square.o's header.
    let bytes = std::fs::read(fixture("obj/libmath.a")).unwrap();
    assert_eq!(bytes[68..72], [0, 0, 0, 5]);
    assert_eq!(u32::from_be_bytes(bytes[72..76].try_into().unwrap()) as usize, {
        math.members[0].offset
    });
    // @end
}

#[test]
fn only_the_members_needed() {
    // @listing needed
    // use_math.o calls cube and long_named. cube.o needs square, which
    // the index lists before cube, so it takes a second pass to load it.
    // unused.o and count.o stay out.
    assert_eq!(
        loaded("archive"),
        [
            "start.o",
            "use_math.o",
            "libmath.a(cube.o)",
            "libmath.a(a_member_with_a_long_name.o)",
            "libmath.a(square.o)",
        ]
    );
    assert_eq!(loaded("archive")[2..], ld_loaded("archive"));
    assert_eq!(oracle("archive.ld.exit"), "30\n");
    // @end
}

#[test]
fn weak_and_common_references() {
    // @listing weak-common
    // A weak reference loads nothing: unused stays 0, and main returns 2.
    assert_eq!(loaded("archive_weak"), ["start.o", "use_weak.o"]);
    assert!(ld_loaded("archive_weak").is_empty());
    assert_eq!(oracle("archive_weak.ld.exit"), "2\n");
    // A common symbol loads a member that really defines it, and the
    // definition wins: count is 5.
    assert_eq!(ld_loaded("archive_common"), ["libmath.a(count.o)"]);
    assert_eq!(loaded("archive_common")[2..], ld_loaded("archive_common"));
    assert_eq!(oracle("archive_common.ld.exit"), "5\n");
    // @end
}

#[test]
fn the_same_program_as_ld() {
    // @listing same-program
    // dowel's link of the archive programs runs as ld's does, and has the
    // same .text, and the same symbols.
    for name in ["archive", "archive_common", "archive_weak"] {
        let objects = common::program(name);
        let exe = link(&objects, Options::default()).unwrap();
        let exe = dowel::Object::parse(name, exe).unwrap();
        let (i, _) = exe.section(".text").unwrap();
        assert_eq!(Some(exe.data(i).to_vec()), ld_contents(name, ".text"), "{name}");
    }
    // @end
}

#[test]
fn no_damaged_archive_makes_dowel_panic() {
    // Every byte of libmath.a replaced in turn by 0x00, b'9' and 0xff, and
    // every length it could be cut to: dowel may refuse, but not panic.
    let bytes = std::fs::read(fixture("obj/libmath.a")).unwrap();
    let mut refused = 0;
    let mut try_one = |damaged: &[u8]| {
        let Ok(math) = Archive::parse("libmath.a", damaged) else {
            refused += 1;
            return;
        };
        let inputs = vec![Input::Object(object("use_math")), Input::Archive(math)];
        if load(inputs).is_err() {
            refused += 1;
        }
    };
    for i in 0..bytes.len() {
        for v in [0x00, b'9', 0xff] {
            let mut damaged = bytes.clone();
            damaged[i] = v;
            try_one(&damaged);
        }
        try_one(&bytes[..i]);
    }
    assert!(refused > 0);
}

#[test]
fn a_weak_reference_made_strong_loads_its_member() {
    // ld searches libweak.a again after a pass that loaded a
    // member, so f's member comes in after g's makes f strong.
    let objects = program("archive_weak_strong");
    let names: Vec<&str> = objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        ["start.o", "weak_main.o", "libweak.a(weak_b.o)", "libweak.a(weak_a.o)"]
    );
    assert!(
        oracle("archive_weak_strong.ld.trace").ends_with("(libweak.a)weak_a.o\n")
    );
    let exe = link(&program("archive_weak_strong"), options("archive_weak_strong"))
        .unwrap();
    if let Some(run) = run("archive_weak_strong", &exe) {
        assert_eq!(run.status, 42);
    }
}
