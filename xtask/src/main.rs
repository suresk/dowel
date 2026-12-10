//! Tools for working on dowel.
//!
//! `cargo xtask sections <file>` prints an ELF file's section headers,
//! `cargo xtask symbols <file>` its symbol table and `cargo xtask relocs <file>`
//! its relocations, each in the format of `readelf -W`.
//!
//! `cargo xtask docker` is the full check for a machine that isn't x86-64
//! Linux: it runs every test with `DOWEL_RUN=docker`, so the executables the
//! tests link are run in a linux/amd64 container, and then has GNU readelf
//! read every one of them and fails on any warning it prints.
//!
//! `cargo xtask musl` copies musl's `crt1.o`, `crti.o`, `crtn.o` and
//! `libc.a` out of the fixture image into `dowel/fixtures/musl/` (not
//! committed), for Chapter 17's tests.
//!
//! `cargo xtask scoreboard` links Lua and zlib's minigzip with GNU ld, lld
//! and dowel and prints their sizes and link times (Chapter 20).

mod docker;
mod musl;
mod scoreboard;

use dowel::Object;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["sections", path] => dump(path, Object::section_table),
        ["symbols", path] => dump(path, Object::symbol_table),
        ["relocs", path] => dump(path, Object::relocation_tables),
        ["docker"] => return docker::check(),
        ["musl"] => return musl::copy(),
        ["scoreboard"] => return scoreboard::run(),
        _ => {
            eprintln!("usage: cargo xtask sections|symbols|relocs <file>");
            eprintln!("       cargo xtask docker");
            eprintln!("       cargo xtask musl");
            eprintln!("       cargo xtask scoreboard");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

// @listing dump
/// Prints one of the tables of the ELF file at `path`.
fn dump(path: &str, table: fn(&Object) -> String) -> dowel::Result<()> {
    print!("{}", table(&Object::read(Path::new(path))?));
    Ok(())
}
// @end
