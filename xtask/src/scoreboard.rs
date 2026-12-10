//! `cargo xtask scoreboard`: Chapter 20's comparison of dowel with GNU ld and
//! LLVM's lld on real programs, Lua 5.4 and zlib's minigzip, built against
//! musl. Downloads the sources (checked against the SHA-256 hashes below),
//! builds dowel for Linux in Rust's image, then runs `xtask/scoreboard.sh`
//! in the fixture image, which builds the programs, links each with each
//! linker, and runs the results. Everything lands in `target/scoreboard/`;
//! nothing is committed. Sizes and times are printed, never checked.

use std::path::Path;
use std::process::{Command, ExitCode};

// @listing scoreboard-sources
/// The image `dowel/fixtures/build.sh` builds, with binutils, musl and lld.
const TOOLS: &str = "dowel-tools:1";
/// Rust's image for Debian 12, pinned, to build dowel for linux/amd64.
const RUST: &str = "rust:1.99.0-slim-bookworm@sha256:\
    2c3a22f0a5533ea2dd5a16627bc841228151faa2d4de2644ac9987e4a2f1f2fa";

/// Each source: its URL and its SHA-256 hash. Lua's is the one lua.org
/// publishes; zlib's is that of zlib.net's and GitHub's copies, which agree.
const SOURCES: [(&str, &str); 2] = [
    (
        "https://www.lua.org/ftp/lua-5.4.7.tar.gz",
        "9fbf5e28ef86c69858f6d3d34eccc32e911c1a28b4120ff3e84aaa70cfbf1e30",
    ),
    (
        "https://zlib.net/fossils/zlib-1.3.1.tar.gz",
        "9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23",
    ),
];
// @end

pub fn run() -> ExitCode {
    match scoreboard() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("scoreboard: {e}");
            ExitCode::FAILURE
        }
    }
}

// @listing scoreboard
fn scoreboard() -> Result<(), String> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = workspace.join("target/scoreboard");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).map_err(|e| e.to_string())?;
    docker(&["build", "--quiet", "--platform", "linux/amd64", "-t", TOOLS])
        .arg(workspace.join("dowel/fixtures"))
        .output()
        .ok()
        .filter(|o| o.status.success())
        .ok_or(format!("docker build of {TOOLS} failed; is Docker running?"))?;
    for (url, hash) in SOURCES {
        let file = src.join(url.rsplit('/').next().unwrap());
        if !file.exists() {
            let got = Command::new("curl")
                .args(["-sSfL", "-o"])
                .arg(&file)
                .arg(url)
                .status();
            check(got, &format!("downloading {url}"))?;
        }
        let name = file.file_name().unwrap().to_string_lossy();
        let sum = docker(&["run", "--rm", "--platform", "linux/amd64", "--network"])
            .args(["none", "-v"])
            .arg(format!("{}:/src:ro", src.display()))
            .args([TOOLS, "sha256sum", &format!("/src/{name}")])
            .output()
            .map_err(|e| e.to_string())?;
        let sum = String::from_utf8_lossy(&sum.stdout);
        if !sum.starts_with(hash) {
            let _ = std::fs::remove_file(&file);
            return Err(format!("{name}: SHA-256 is not {hash}; removed it"));
        }
    }
    // dowel for Linux, built with the workspace's toolchain version.
    let build = "cargo build --release --locked --package dowel --bin dowel \
        && cp target/scoreboard/linux/release/dowel target/scoreboard/dowel";
    let built = docker(&["run", "--rm", "--platform", "linux/amd64", "-v"])
        .arg(format!("{}:/w", workspace.display()))
        .args(["-w", "/w", "-e", "CARGO_TARGET_DIR=target/scoreboard/linux"])
        .args(["-e", "RUSTUP_TOOLCHAIN=1.99.0", RUST, "sh", "-c", build])
        .status();
    check(built, "building dowel for Linux")?;
    let script = workspace.join("xtask/scoreboard.sh");
    let ran = docker(&["run", "--rm", "--platform", "linux/amd64", "--network"])
        .args(["none", "-v"])
        .arg(format!("{}:/sb", dir.display()))
        .arg("-v")
        .arg(format!("{}:/scoreboard.sh:ro", script.display()))
        .args([TOOLS, "sh", "/scoreboard.sh"])
        .output()
        .map_err(|e| e.to_string())?;
    if !ran.status.success() {
        return Err(String::from_utf8_lossy(&ran.stderr).into_owned());
    }
    let results = std::fs::read_to_string(dir.join("results.txt"))
        .map_err(|e| e.to_string())?;
    let table = table(&results);
    print!("{table}");
    std::fs::write(dir.join("scoreboard.txt"), table).map_err(|e| e.to_string())
}
// @end

// @listing scoreboard-table
/// The results as a table, with each size and time also given relative to
/// GNU ld's for the same program.
fn table(results: &str) -> String {
    let rows: Vec<Vec<&str>> =
        results.lines().map(|l| l.split(' ').collect()).collect();
    let mut out = format!(
        "{:<10} {:<6} {:<8} {:>10} {:>7} {:>11} {:>7}  {}\n",
        "program",
        "linker",
        "result",
        "bytes",
        "vs ld",
        "median µs",
        "vs ld",
        "sha256"
    );
    for row in &rows {
        let [program, linker, status, size, time, sum, _runs] = row[..] else {
            continue;
        };
        let ld = rows.iter().find(|r| r[0] == program && r[1] == "ld");
        let ratio = |i: usize, value: &str| {
            let base = ld.and_then(|r| r[i].parse::<f64>().ok());
            match (value.parse::<f64>(), base) {
                (Ok(v), Some(b)) if b > 0.0 => format!("{:.2}", v / b),
                _ => "-".into(),
            }
        };
        let (size_ratio, time_ratio) = (ratio(3, size), ratio(4, time));
        out += &format!("{program:<10} {linker:<6} {status:<8} {size:>10} ");
        out += &format!("{size_ratio:>7} {time:>11} {time_ratio:>7}  {sum}\n");
    }
    out
}
// @end

fn docker(args: &[&str]) -> Command {
    let mut command = Command::new("docker");
    command.args(args);
    command
}

fn check(
    status: std::io::Result<std::process::ExitStatus>,
    what: &str,
) -> Result<(), String> {
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err(format!("{what} failed")),
    }
}
