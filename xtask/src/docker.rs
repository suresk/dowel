//! `cargo xtask docker`: the tests with every executable run in Docker, then
//! GNU readelf's opinion of each executable they wrote.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The image `dowel/fixtures/build.sh` builds, with binutils in it.
const TOOLS: &str = "dowel-tools:1";

pub fn check() -> ExitCode {
    let workspace =
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let fixtures = workspace.join("dowel/fixtures");
    let built = Command::new("docker")
        .args(["build", "--quiet", "--platform", "linux/amd64", "-t", TOOLS])
        .arg(&fixtures)
        .output();
    if !built.is_ok_and(|o| o.status.success()) {
        eprintln!("docker build of {TOOLS} failed; is Docker running?");
        return ExitCode::FAILURE;
    }
    let tests = Command::new("cargo")
        .args(["test", "--quiet", "--package", "dowel"])
        .env("DOWEL_RUN", "docker")
        .current_dir(&workspace)
        .status();
    if !tests.is_ok_and(|s| s.success()) {
        eprintln!("the tests failed with DOWEL_RUN=docker");
        return ExitCode::FAILURE;
    }
    let dir = workspace.join("target/tmp/exe");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|d| d.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    names.sort();
    // readelf reports what it can't make sense of on stderr, and exits 0.
    let script = "for f in /exe/*; do readelf -a -W \"$f\" >/dev/null; done";
    let readelf = Command::new("docker")
        .args(["run", "--rm", "--platform", "linux/amd64", "--network", "none", "-v"])
        .arg(format!("{}:/exe:ro", dir.display()))
        .args([TOOLS, "sh", "-c", script])
        .output();
    match readelf {
        Ok(o) if o.status.success() && o.stderr.is_empty() => {
            println!("readelf read {} executables without a warning", names.len());
        }
        Ok(o) => {
            eprint!("{}", String::from_utf8_lossy(&o.stderr));
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("docker run failed: {e}");
            return ExitCode::FAILURE;
        }
    }
    disassembly(&dir, &fixtures.join("oracle"))
}

/// Programs whose disassembly differs from GNU ld's, and why. Every other
/// program the tests link must disassemble exactly as ld's executable does.
const DIFFERENT_CODE: [&str; 3] = [
    "got",         // ld also relaxes cmp to an immediate (Chapter 9)
    "got_norelax", // ld relaxes a plain GOTPCREL mov (Chapter 9)
    "defines_end", // ld's script assigns _end over the input's (Chapter 15)
];

/// Compares `objdump -d` of each executable in `dir` that has a recorded
/// disassembly of GNU ld's in `oracle` (`<name>.ld.objdump`) with it.
fn disassembly(dir: &Path, oracle: &Path) -> ExitCode {
    let script = "for f in /exe/*; do n=$(basename $f); \
        [ -f /oracle/$n.ld.objdump ] || continue; \
        if objdump -d $f | tail -n +3 | cmp -s - /oracle/$n.ld.objdump; \
        then echo same $n; else echo differs $n; fi; done";
    let output = Command::new("docker")
        .args(["run", "--rm", "--platform", "linux/amd64", "--network", "none", "-v"])
        .arg(format!("{}:/exe:ro", dir.display()))
        .arg("-v")
        .arg(format!("{}:/oracle:ro", oracle.display()))
        .args([TOOLS, "sh", "-c", script])
        .output();
    let Ok(output) = output else {
        eprintln!("docker run failed");
        return ExitCode::FAILURE;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut same = 0;
    let mut wrong = Vec::new();
    for line in text.lines() {
        match line.split_once(' ') {
            Some(("same", _)) => same += 1,
            Some(("differs", n)) if !DIFFERENT_CODE.contains(&n) => wrong.push(n),
            _ => {}
        }
    }
    if !wrong.is_empty() {
        eprintln!("objdump -d differs from ld's for {}", wrong.join(", "));
        return ExitCode::FAILURE;
    }
    println!("objdump -d of {same} programs reads exactly as of ld's");
    ExitCode::SUCCESS
}
