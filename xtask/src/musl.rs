//! `cargo xtask musl`: copies musl's startup files and static C library out
//! of the fixture image into `dowel/fixtures/musl/`, for Chapter 17's tests
//! (and `rcrt1.o`, `Scrt1.o` and `libc.so` for Part V's), and glibc's
//! shared C library and startup files into `dowel/fixtures/glibc/`, for
//! Chapter 25's.
//! They are not committed: they are musl's, and the image can always make
//! them again. The tests that need them skip, and say so, without them.

use std::path::Path;
use std::process::{Command, ExitCode};

/// The image `dowel/fixtures/build.sh` builds, with musl-tools in it.
const TOOLS: &str = "dowel-tools:1";
/// Where Debian's musl-dev puts them, and the files the tests use.
const MUSL_DIR: &str = "/usr/lib/x86_64-linux-musl";
const FILES: [&str; 7] =
    ["crt1.o", "crti.o", "crtn.o", "libc.a", "rcrt1.o", "Scrt1.o", "libc.so"];

pub fn copy() -> ExitCode {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let fixtures = workspace.join("dowel/fixtures");
    let out = fixtures.join("musl");
    let built = Command::new("docker")
        .args(["build", "--quiet", "--platform", "linux/amd64", "-t", TOOLS])
        .arg(&fixtures)
        .output();
    if !built.is_ok_and(|o| o.status.success()) {
        eprintln!("docker build of {TOOLS} failed; is Docker running?");
        return ExitCode::FAILURE;
    }
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("{}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    let files: Vec<String> =
        FILES.iter().map(|f| format!("{MUSL_DIR}/{f}")).collect();
    let script = format!("cp {} /out/", files.join(" "));
    let copied = Command::new("docker")
        .args(["run", "--rm", "--platform", "linux/amd64", "--network", "none"])
        .arg("--user")
        .arg(user())
        .arg("-v")
        .arg(format!("{}:/out", out.display()))
        .args([TOOLS, "sh", "-c", &script])
        .status();
    if !copied.is_ok_and(|s| s.success()) {
        eprintln!("copying musl's files out of {TOOLS} failed");
        return ExitCode::FAILURE;
    }
    println!("copied {} into {}", FILES.join(", "), out.display());
    copy_glibc(&fixtures)
}

/// glibc's files, from Debian's libc6-dev and GCC 12, by path in the image.
const GLIBC_FILES: [&str; 12] = [
    "/usr/lib/x86_64-linux-gnu/crt1.o",
    "/usr/lib/x86_64-linux-gnu/Scrt1.o",
    "/usr/lib/x86_64-linux-gnu/crti.o",
    "/usr/lib/x86_64-linux-gnu/crtn.o",
    "/usr/lib/x86_64-linux-gnu/libc.so",
    "/usr/lib/x86_64-linux-gnu/libc_nonshared.a",
    "/lib/x86_64-linux-gnu/libc.so.6",
    "/lib64/ld-linux-x86-64.so.2",
    "/usr/lib/gcc/x86_64-linux-gnu/12/crtbeginS.o",
    "/usr/lib/gcc/x86_64-linux-gnu/12/crtendS.o",
    "/usr/lib/gcc/x86_64-linux-gnu/12/crtbegin.o",
    "/usr/lib/gcc/x86_64-linux-gnu/12/crtend.o",
];

/// Copies `GLIBC_FILES` into `fixtures/glibc/` (Chapter 25).
fn copy_glibc(fixtures: &Path) -> ExitCode {
    let out = fixtures.join("glibc");
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("{}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    let script = format!("cp -L {} /out/", GLIBC_FILES.join(" "));
    let copied = Command::new("docker")
        .args(["run", "--rm", "--platform", "linux/amd64", "--network", "none"])
        .arg("--user")
        .arg(user())
        .arg("-v")
        .arg(format!("{}:/out", out.display()))
        .args([TOOLS, "sh", "-c", &script])
        .status();
    if !copied.is_ok_and(|s| s.success()) {
        eprintln!("copying glibc's files out of {TOOLS} failed");
        return ExitCode::FAILURE;
    }
    println!("copied glibc's files into {}", out.display());
    ExitCode::SUCCESS
}

/// The user and group to write the files as, so that they belong to
/// whoever ran the command, from `id`.
fn user() -> String {
    let id = |flag: &str| {
        let out = Command::new("id").arg(flag).output().ok();
        out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "0".into())
    };
    format!("{}:{}", id("-u"), id("-g"))
}
