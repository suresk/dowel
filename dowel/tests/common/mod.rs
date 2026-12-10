//! Helpers shared by the test files: `mod common;` at the top of each.
#![allow(dead_code)] // each test file uses some of them

use dowel::{Archive, Input, Object, Run, Runner, write_executable};
use std::path::{Path, PathBuf};

// @listing fixtures
/// The path of `fixtures/<rest>`, in the dowel crate.
pub fn fixture(rest: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(rest)
}

/// The fixture object `fixtures/obj/<name>.o`, parsed.
pub fn object(name: &str) -> Object {
    Object::read(&fixture(&format!("obj/{name}.o"))).unwrap()
}

/// What binutils recorded about a fixture, from `fixtures/oracle/<file>`.
pub fn oracle(file: &str) -> String {
    std::fs::read_to_string(fixture(&format!("oracle/{file}"))).unwrap()
}

/// `text` with each run of spaces made one space, and blank lines and
/// spaces at the ends of lines removed, so that two tables can be compared
/// without depending on the widths of their columns.
pub fn squeeze(text: &str) -> String {
    let lines =
        text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// The names of every fixture object, `hello` for `obj/hello.o`, sorted.
pub fn all_objects() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixture("obj"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter_map(|f| f.strip_suffix(".o").map(String::from))
        .collect();
    names.sort();
    names
}
// @end

// @listing run
/// Writes `bytes` as the executable `<target>/tmp/exe/<name>` and runs it, if
/// this machine can run x86-64 Linux programs (see `Runner::find`). Returns
/// `None`, after saying so, if it can't.
pub fn run(name: &str, bytes: &[u8]) -> Option<Run> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("exe");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    write_executable(&path, bytes).unwrap();
    let Some(runner) = Runner::find() else {
        eprintln!("not running {name}: set DOWEL_RUN=docker to run it in Docker");
        return None;
    };
    Some(runner.run(&path).unwrap())
}
// @end

// @listing program
/// The objects of program `name` in `fixtures/programs.txt`, in the order
/// of its link line, which is the order GNU ld was given them in.
pub fn program(name: &str) -> Vec<Object> {
    let list = std::fs::read_to_string(fixture("programs.txt")).unwrap();
    // @hide
    let list = list + &std::fs::read_to_string(fixture("programs_gc.txt")).unwrap();
    let list =
        list + &std::fs::read_to_string(fixture("programs_apart.txt")).unwrap();
    let list = list + &std::fs::read_to_string(fixture("programs_pie.txt")).unwrap();
    // @show
    let line = list.lines().find_map(|l| l.strip_prefix(&format!("{name}:")));
    let objects = line.unwrap_or_else(|| panic!("no program {name}"));
    // @hide
    if objects.contains(".a") || objects.contains(" -l") {
        return dowel::load(inputs(objects)).unwrap(); // Chapters 13 and 14
    }
    // @show
    let objects = objects.split_whitespace();
    // @hide
    let objects = objects.filter(|f| !f.starts_with('-')); // ld's options
    // @show
    let objects = objects.map(|f| f.strip_suffix(".o").unwrap());
    objects.map(object).collect()
}
// @end

// @listing inputs
/// The inputs of a link line from `programs.txt`, such as "start.o main.o
/// libmath.a", as dowel's `Input`s: objects and archives from `obj/`,
/// libraries found by `-l` in the directories given by `-L`, and groups.
pub fn inputs(line: &str) -> Vec<Input> {
    let mut groups: Vec<Vec<Input>> = vec![Vec::new()];
    let mut dirs: Vec<&str> = Vec::new();
    for word in line.split_whitespace() {
        let archive = |path: &str| {
            let bytes = std::fs::read(fixture(&format!("obj/{path}"))).unwrap();
            Input::Archive(Archive::parse(path, &bytes).unwrap())
        };
        let input = if let Some(dir) = word.strip_prefix("-L") {
            dirs.push(dir);
            continue;
        } else if let Some(library) = word.strip_prefix("-l") {
            let paths = dirs.iter().map(|d| format!("{d}/lib{library}.a"));
            let mut found = paths.filter(|p| fixture(&format!("obj/{p}")).exists());
            archive(&found.next().unwrap_or_else(|| panic!("no library {library}")))
        } else if word == "--start-group" {
            groups.push(Vec::new());
            continue;
        } else if word == "--end-group" {
            Input::Group(groups.pop().unwrap())
        } else if word.starts_with('-') {
            continue; // an option, not an input
        } else if word.ends_with(".a") {
            archive(word)
        } else {
            Input::Object(object(word.strip_suffix(".o").unwrap()))
        };
        groups.last_mut().unwrap().push(input);
    }
    groups.pop().unwrap()
}
// @end

// @listing options
/// The options for ld on program `name`'s line in `fixtures/programs.txt`,
/// as dowel's options (Chapter 12).
pub fn options(name: &str) -> dowel::Options {
    let list = std::fs::read_to_string(fixture("programs.txt")).unwrap();
    // @hide
    let list = list + &std::fs::read_to_string(fixture("programs_gc.txt")).unwrap();
    let list =
        list + &std::fs::read_to_string(fixture("programs_apart.txt")).unwrap();
    let list = list + &std::fs::read_to_string(fixture("programs_pie.txt")).unwrap();
    // @show
    let line = list.lines().find_map(|l| l.strip_prefix(&format!("{name}:")));
    let words =
        line.unwrap_or_else(|| panic!("no program {name}")).split_whitespace();
    let mut options = dowel::Options::default();
    for word in words.filter(|w| w.starts_with('-')) {
        match word {
            "--build-id" => options.build_id = true,
            // @hide
            "--gc-sections" => options.gc_sections = true, // Chapter 18
            "--print-gc-sections" => options.print_gc_sections = true,
            "-pie" => options.pie = true, // Chapter 21
            "-static" | "--no-dynamic-linker" | "-ztext" => {}
            // @show
            "--start-group" | "--end-group" => {} // see inputs
            w if w.starts_with("-L") || w.starts_with("-l") => {}
            _ => panic!("{name}: dowel has no option {word}"),
        }
    }
    options
}
// @end

/// How many programs in `fixtures/programs.txt` GNU ld refuses to link.
pub fn ld_refusals() -> usize {
    let refuses = |n: &&String| fixture(&format!("oracle/{n}.ld.status")).exists();
    programs().iter().filter(refuses).count()
}

// @listing programs
/// The names of the programs in `fixtures/programs.txt` that the chapters
/// written so far can link.
pub fn programs() -> Vec<String> {
    listed("programs.txt")
}

/// The names of the programs in `fixtures/<file>`, less those of chapters
/// not written yet. A line `# Chapter N` starts chapter N's programs.
pub fn listed(file: &str) -> Vec<String> {
    let list = std::fs::read_to_string(fixture(file)).unwrap();
    let mut chapter = 1;
    let mut names = Vec::new();
    for line in list.lines() {
        let heading = line.strip_prefix("# Chapter ").map(str::parse);
        if let Some(Ok(n)) = heading {
            chapter = n;
        } else if !line.is_empty() && !line.starts_with('#') && written(chapter) {
            names.push(line.split(':').next().unwrap().to_string());
        }
    }
    names
}

/// Whether chapter `n` is written: whether its test file,
/// `tests/book_chNN.rs`, exists.
pub fn written(n: u32) -> bool {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    tests.join(format!("book_ch{n:02}.rs")).exists()
}

/// The address GNU ld gave global symbol `name` in program `program`, from
/// the symbol table in `oracle/<program>.ld.readelf`.
pub fn ld_address(program: &str, name: &str) -> u64 {
    let text = oracle(&format!("{program}.ld.readelf"));
    let symtab = text.split("Symbol table '.symtab'").nth(1).unwrap();
    let line = symtab.lines().find(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() == 8 && f[4] != "LOCAL" && f[7] == name
    });
    let line = line.unwrap_or_else(|| panic!("{name} in {program}"));
    u64::from_str_radix(line.split_whitespace().nth(1).unwrap(), 16).unwrap()
}
// @end

// @listing ld-contents
/// The contents of `section` in GNU ld's executable for `program`, from
/// `oracle/<program>.ld<section>.hex`, or `None` if it has no such section.
pub fn ld_contents(program: &str, section: &str) -> Option<Vec<u8>> {
    let file = fixture(&format!("oracle/{program}.ld{section}.hex"));
    let hex = std::fs::read_to_string(file).ok()?;
    Some(hex.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect())
}
// @end
