//! The examples in Chapter 14: `cargo test --test book_ch14`.
mod common;
use common::*;
use dowel::{Options, link};
use std::process::Command;

/// The objects dowel loads for `program`, by name.
fn loaded(program: &str) -> Vec<String> {
    common::program(program).into_iter().map(|o| o.name).collect()
}

/// The archive members GNU ld loaded for `program`, from `ld -t -t`, as
/// dowel names them.
fn ld_loaded(program: &str) -> Vec<String> {
    let trace = oracle(&format!("{program}.ld.trace"));
    let members = trace.lines().filter_map(|l| l.strip_prefix('('));
    members.map(|m| m.replacen(')', "(", 1) + ")").collect()
}

/// dowel's complaint about `program`, which it refuses to link.
fn refusal(program: &str) -> String {
    link(&common::program(program), Options::default()).unwrap_err().to_string()
}

#[test]
fn an_archive_before_its_user() {
    // @listing order
    // With libmath.a before use_math.o, nothing is undefined yet when ld
    // reaches the archive, so it loads nothing, and the link fails.
    assert_eq!(loaded("archive_first"), ["start.o", "use_math.o"]);
    assert_eq!(oracle("archive_first.ld.status"), "1\n");
    assert!(
        oracle("archive_first.ld.stderr").contains("undefined reference to `cube'")
    );
    assert_eq!(
        refusal("archive_first"),
        "use_math.o: undefined reference to `cube'\n\
         use_math.o: undefined reference to `long_named'"
    );
    // @end
}

#[test]
fn archives_that_need_each_other() {
    // @listing cycle
    // ping.o needs pong, from libpong.a; pong.o needs back, from libping.a,
    // which ld has already left behind.
    assert_eq!(oracle("pingpong.ld.status"), "1\n");
    assert!(oracle("pingpong.ld.stderr").contains("undefined reference to `back'"));
    assert_eq!(
        refusal("pingpong"),
        "libpong.a(pong.o): undefined reference to `back'"
    );
    // Naming libping.a again works, and so does a group, which searches
    // its archives until a round of them adds nothing: ping.o, pong.o,
    // back.o, then nothing more from libpong.a.
    for name in ["pingpong_twice", "pingpong_group"] {
        assert_eq!(loaded(name)[2..], ld_loaded(name));
        assert_eq!(
            ld_loaded(name),
            ["libping.a(ping.o)", "libpong.a(pong.o)", "libping.a(back.o)"]
        );
        assert_eq!(oracle(&format!("{name}.ld.exit")), "8\n");
    }
    assert_eq!(oracle("pingpong_group.ld.trace").matches("libpong.a\n").count(), 2);
    // @end
}

#[test]
fn libraries_by_name() {
    // @listing library
    // -L. -lmath finds ./libmath.a, and loads what naming it would.
    let names = |p: &str| -> Vec<String> {
        ld_loaded(p).iter().map(|m| m.replace("./", "")).collect()
    };
    assert_eq!(names("library"), ld_loaded("archive"));
    assert_eq!(loaded("library")[2..], ld_loaded("library"));
    // @end
}

#[test]
fn the_dowel_command_with_archives() {
    // @listing command
    let obj = fixture("obj");
    let dowel = |out: &str, args: &[&str]| {
        let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(out);
        let mut command = Command::new(env!("CARGO_BIN_EXE_dowel"));
        let output =
            command.current_dir(&obj).arg("-o").arg(&out).args(args).output();
        let output = output.unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        (output.status.success(), std::fs::read(&out).ok(), stderr)
    };
    let library = link(&common::program("library"), options("library")).unwrap();
    let (ok, exe, _) = dowel("library", &["start.o", "use_math.o", "-L.", "-lmath"]);
    assert!(ok);
    assert_eq!(exe.unwrap(), library);
    let (ok, _, stderr) =
        dowel("library-first", &["-L", ".", "-lmath", "start.o", "use_math.o"]);
    assert!(!ok);
    assert!(stderr.contains("use_math.o: undefined reference to `cube'"), "{stderr}");
    let group = [
        "start.o",
        "use_ping.o",
        "--start-group",
        "libping.a",
        "libpong.a",
        "--end-group",
    ];
    let (ok, exe, _) = dowel("group", &group);
    assert!(ok);
    let expected =
        link(&common::program("pingpong_group"), Options::default()).unwrap();
    assert_eq!(exe.unwrap(), expected);
    let (ok, _, stderr) = dowel("missing", &["start.o", "-lnothing"]);
    assert_eq!((ok, stderr.as_str()), (false, "dowel: cannot find -lnothing\n"));
    // @end
}
