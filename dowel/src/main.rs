//! The `dowel` command: `dowel [-o output] [-e entry] file.o...`, a static
//! linker with the command line of a small subset of GNU ld's. From Chapter
//! 14 the inputs can be archives too, `-L dir` and `-l name` find libraries,
//! and `--start-group` ... `--end-group` searches archives repeatedly.

use dowel::{Link, Object, Options, link, write_executable};
// @hide
use dowel::elf::{ELFMAG, ET_DYN};
use dowel::{
    AR_MAGIC, Archive, Input, SharedLibrary, load, load_dynamic, load_explained,
    trace_symbols,
};
// @show
use std::path::{Path, PathBuf};
use std::process::ExitCode;

// @listing args
/// What the command line asks for.
struct Args {
    output: PathBuf,
    options: Options,
    inputs: Vec<PathBuf>,
    // @hide
    /// The whole link line, in order: files, libraries and groups.
    line: Vec<Item>,
    /// The directories `-L` names, searched in order for `-l`.
    dirs: Vec<PathBuf>,
    /// The names `-y` traces, and where `-Map` writes (Chapter 19).
    trace: Vec<String>,
    map: Option<PathBuf>,
    /// `-static`: `-l` finds only archives, not shared libraries
    /// (Chapter 22).
    static_only: bool,
    // @show
}

/// Parses the arguments after the command's name.
fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        output: "a.out".into(),
        options: Options::default(),
        inputs: Vec::new(),
        // @hide
        line: Vec::new(),
        dirs: Vec::new(),
        trace: Vec::new(),
        map: None,
        static_only: false,
        // @show
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next().cloned().ok_or_else(|| format!("{flag} needs an argument"))
        };
        match arg.as_str() {
            "-o" => parsed.output = value("-o")?.into(),
            "-e" => parsed.options.entry = value("-e")?,
            // @hide
            "--build-id" => parsed.options.build_id = true,
            "--gc-sections" => parsed.options.gc_sections = true,
            "--print-gc-sections" => parsed.options.print_gc_sections = true,
            "-u" => parsed.options.undefined.push(value("-u")?),
            "--ld-messages" => parsed.options.diagnostics = true,
            "-static" | "-Bstatic" => parsed.static_only = true, // Chapter 22
            "-Bdynamic" => parsed.static_only = false,
            "-dynamic-linker" => {
                parsed.options.interpreter = Some(value("-dynamic-linker")?)
            }
            "-m" => match value("-m")?.as_str() {
                "elf_x86_64" => {}
                m => return Err(format!("unknown emulation {m}")),
            },
            "-pie" => parsed.options.pie = true, // Chapter 21
            "--no-dynamic-linker" | "-ztext" => {}
            "-z" => match value("-z")?.as_str() {
                "text" | "relro" => {}
                z => return Err(format!("unknown option -z {z}")),
            },
            "-y" | "--trace-symbol" => parsed.trace.push(value("-y")?),
            "-Map" => parsed.map = Some(value("-Map")?.into()),
            a if let Some(name) = a.strip_prefix("--trace-symbol=") => {
                parsed.trace.push(name.into())
            }
            a if let Some(map) = a.strip_prefix("-Map=") => {
                parsed.map = Some(map.into())
            }
            "-L" => parsed.dirs.push(value("-L")?.into()),
            "-l" => parsed.line.push(Item::Library(value("-l")?)),
            a if let Some(dir) = a.strip_prefix("-L") => parsed.dirs.push(dir.into()),
            a if let Some(lib) = a.strip_prefix("-l") => {
                parsed.line.push(Item::Library(lib.into()))
            }
            "--start-group" | "-(" => parsed.line.push(Item::StartGroup),
            "--end-group" | "-)" => parsed.line.push(Item::EndGroup),
            // @show
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option {flag}"));
            }
            input => {
                // @hide
                parsed.line.push(Item::File(input.into()));
                // @show
                parsed.inputs.push(input.into());
            }
        }
    }
    // @hide
    let libraries = parsed.line.iter().any(|i| matches!(i, Item::Library(_)));
    if libraries && parsed.inputs.is_empty() {
        return Ok(parsed);
    }
    // @show
    if parsed.inputs.is_empty() {
        return Err("no input files".into());
    }
    Ok(parsed)
}
// @end

// @listing main
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args).map_err(|e| e.to_string()).and_then(|a| run(&a)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            for line in e.lines() {
                eprintln!("dowel: {line}");
            }
            ExitCode::FAILURE
        }
    }
}

/// Reads the inputs, links them, and writes the executable.
fn run(args: &Args) -> Result<(), String> {
    // @hide
    let chapter_19 = !args.trace.is_empty() || args.map.is_some();
    if chapter_19 || args.line.iter().any(Item::is_more_than_an_object) {
        return run_line(args); // Chapter 14
    }
    // @show
    let objects = args
        .inputs
        .iter()
        .map(|path| Object::read(Path::new(path)))
        .collect::<dowel::Result<Vec<Object>>>()
        .map_err(|e| e.to_string())?;
    // @hide
    print_gc_sections(&objects, &args.options)?; // Chapter 18
    // @show
    let exe = link(&objects, args.options.clone()).map_err(|e| e.to_string())?;
    write_executable(&args.output, &exe).map_err(|e| e.to_string())
}
// @end

// @listing print-gc-sections
/// For `--print-gc-sections`, says which sections `--gc-sections` leaves
/// out, as GNU ld words it.
fn print_gc_sections(objects: &[Object], options: &Options) -> Result<(), String> {
    if !(options.gc_sections && options.print_gc_sections) {
        return Ok(());
    }
    let link_ = Link::new(objects, options.clone()).map_err(|e| e.to_string())?;
    for line in link_.gc_report() {
        eprintln!("dowel: {line}");
    }
    Ok(())
}
// @end

// @listing item
/// One entry of the link line that is not an option.
enum Item {
    File(PathBuf),
    /// `-l name`: `libname.a` in the first `-L` directory that has it.
    Library(String),
    StartGroup,
    EndGroup,
}
// @end

// @listing run-line
/// Like `run`, for a link line with archives, libraries or groups: opens
/// each input as an object or an archive, as its first bytes say, and
/// loads the archive members the link needs.
fn run_line(args: &Args) -> Result<(), String> {
    let mut groups: Vec<Vec<Input>> = vec![Vec::new()];
    for item in &args.line {
        let input = match item {
            Item::File(path) => open(path)?,
            Item::Library(name) => {
                // @hide
                if !args.static_only
                    && let Some(path) = find_shared(name, &args.dirs)
                {
                    groups.last_mut().expect("never empty").push(open(&path)?);
                    continue; // Chapter 22
                }
                // @show
                open(&find_library(name, &args.dirs)?)?
            }
            Item::StartGroup => {
                groups.push(Vec::new());
                continue;
            }
            Item::EndGroup if groups.len() > 1 => {
                Input::Group(groups.pop().expect("more than one"))
            }
            Item::EndGroup => return Err("--end-group without --start-group".into()),
        };
        groups.last_mut().expect("never empty").push(input);
    }
    if groups.len() > 1 {
        return Err("--start-group without --end-group".into());
    }
    let inputs = groups.pop().expect("one");
    // @hide
    let options = &args.options;
    fn shared(i: &Input) -> bool {
        match i {
            Input::Shared(_) => true,
            Input::Group(inputs) => inputs.iter().any(shared), // glibc's libc.so
            _ => false,
        }
    }
    if inputs.iter().any(shared) {
        return link_dynamic(args, inputs); // Chapter 22
    }
    let reports = !args.trace.is_empty() || args.map.is_some();
    if reports || options.print_gc_sections || options.diagnostics {
        return link_and_report(args, inputs); // Chapters 18 and 19
    }
    // @show
    let objects = load(inputs).map_err(|e| e.to_string())?;
    let exe = link(&objects, args.options.clone()).map_err(|e| e.to_string())?;
    write_executable(&args.output, &exe).map_err(|e| e.to_string())
}

/// The file at `path`, as an object or an archive.
fn open(path: &Path) -> Result<Input, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.to_string_lossy();
    let input = if bytes.starts_with(AR_MAGIC) {
        Archive::parse(&name, &bytes).map(Input::Archive)
    // @hide
    } else if is_shared_library(&bytes) {
        // A shared library, recorded by the name it was given.
        SharedLibrary::parse(&name, bytes).map(Input::Shared) // Chapter 22
    } else if let Some(inputs) =
        std::str::from_utf8(&bytes).ok().and_then(dowel::script_inputs)
    {
        return open_script(&inputs); // glibc's libc.so (Chapter 25)
    // @show
    } else {
        let name = path.file_name().map_or(name.clone(), |f| f.to_string_lossy());
        Object::parse(&name, bytes).map(Input::Object)
    };
    input.map_err(|e| e.to_string())
}

/// The path of `-l name`: `libname.a` in the first of `dirs` that has
/// one. (GNU ld would take `libname.so` first; dowel links statically.)
fn find_library(name: &str, dirs: &[PathBuf]) -> Result<PathBuf, String> {
    let file = format!("lib{name}.a");
    let mut found = dirs.iter().map(|d| d.join(&file)).filter(|p| p.is_file());
    found.next().ok_or_else(|| format!("cannot find -l{name}"))
}

// @hide
/// The files a linker script names, as a group (Chapter 25).
fn open_script(inputs: &[dowel::ScriptInput]) -> Result<Input, String> {
    let mut group = Vec::new();
    for input in inputs {
        let mut opened = open(Path::new(&input.path))?;
        if let Input::Shared(library) = &mut opened {
            library.as_needed = input.as_needed;
        }
        group.push(opened);
    }
    Ok(Input::Group(group))
}

/// The path of `-l name` as a shared library, `libname.so`, if a directory
/// has one before any has `libname.a`, which is where GNU ld looks first
/// (Chapter 22).
fn find_shared(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let so = dir.join(format!("lib{name}.so"));
        if so.is_file() {
            return Some(so);
        }
        if dir.join(format!("lib{name}.a")).is_file() {
            return None;
        }
    }
    None
}
// @show

impl Item {
    /// Whether this item needs `run_line`: anything but an object file.
    fn is_more_than_an_object(&self) -> bool {
        match self {
            Item::File(path) => {
                let mut magic = [0; 8];
                let read = std::fs::File::open(path)
                    .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic));
                // @hide
                let shared = magic.starts_with(&ELFMAG) // Chapter 22
                    && std::fs::read(path).is_ok_and(|b| is_shared_library(&b));
                // @show
                read.is_ok() && magic == AR_MAGIC
                // @hide
                || shared
                // @show
            }
            _ => true,
        }
    }
}
// @end

// @listing is-shared-library
/// Whether `bytes` is a shared library: an ELF file of type `ET_DYN`, the
/// 16-bit little-endian `e_type` at offset 16 (Chapter 22).
fn is_shared_library(bytes: &[u8]) -> bool {
    bytes.starts_with(&ELFMAG) && bytes.get(16..18) == Some(&ET_DYN.to_le_bytes()[..])
}
// @end

// @listing link-and-report
/// Like the end of `run_line`, with what `--print-gc-sections` (Chapter
/// 18), `-y`, `-Map` and `--ld-messages` (Chapter 19) ask for.
fn link_and_report(args: &Args, inputs: Vec<Input>) -> Result<(), String> {
    let (objects, reasons) = load_explained(inputs).map_err(|e| e.to_string())?;
    for line in trace_symbols(&objects, &args.trace) {
        eprintln!("dowel: {line}");
    }
    print_gc_sections(&objects, &args.options)?;
    let mut options = args.options.clone();
    options.output = args.output.to_string_lossy().into();
    let link_ = Link::new(&objects, options).map_err(|e| e.to_string())?;
    if let Some(path) = &args.map {
        let map = link_.map(&reasons);
        std::fs::write(path, map).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let exe = link_.write().map_err(|e| e.to_string())?;
    write_executable(&args.output, &exe).map_err(|e| e.to_string())
}
// @end

// @listing link-dynamic
/// Like the end of `run_line`, for a link line with shared libraries.
fn link_dynamic(args: &Args, inputs: Vec<Input>) -> Result<(), String> {
    let (objects, shared, _) = load_dynamic(inputs).map_err(|e| e.to_string())?;
    let options = Options { shared, ..args.options.clone() };
    let exe = link(&objects, options).map_err(|e| e.to_string())?;
    write_executable(&args.output, &exe).map_err(|e| e.to_string())
}
// @end
