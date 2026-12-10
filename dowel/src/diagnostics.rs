//! Messages as GNU ld words them, with locations: the file and section and
//! offset of the problem, the function it is in (from the enclosing
//! `STT_FUNC` symbol) and the source file (from `STT_FILE`); `-y`
//! (`--trace-symbol`); and a link map (`-Map`).

use crate::elf::*;
use crate::error::{Error, Result};
use crate::layout::Piece;
use crate::link::Link;
use crate::load::Reason;
use crate::object::{Object, Rela};
use crate::resolve::{Definition, Symbols};
use crate::tls::tls_calls;
use std::collections::HashMap;
use std::fmt::Write;

// @listing location
/// Where something is in an input file, as ld describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// The object's name: `main.o`, or `libc.a(printf.lo)`.
    pub object: String,
    /// The source file, from the `STT_FILE` symbol before the function, if
    /// a function was found and there is one.
    pub source: Option<String>,
    pub section: String,
    pub offset: u64,
    /// The function whose code holds the offset: an `STT_FUNC` symbol, or
    /// an `STT_NOTYPE` one, as an assembler's label is.
    pub function: Option<String>,
}

/// The location of byte `offset` of section `index` of `object`.
pub fn locate(object: &Object, index: usize, offset: u64) -> Location {
    let mut function: Option<usize> = None;
    for (i, s) in object.symbols.iter().enumerate() {
        let inside = s.value <= offset && (s.size == 0 || offset < s.value + s.size);
        let closer = function.is_none_or(|f| object.symbols[f].value <= s.value);
        let code = s.kind == STT_FUNC || s.kind == STT_NOTYPE;
        if code && s.section() == Some(index) && inside && closer {
            function = Some(i);
        }
    }
    let source = function.and_then(|f| {
        let mut files = object.symbols[..f].iter().filter(|s| s.kind == STT_FILE);
        files.next_back().map(|s| s.name.clone()).filter(|n| !n.is_empty())
    });
    Location {
        object: object.name.clone(),
        source,
        section: object.sections.get(index).map_or(String::new(), |s| s.name.clone()),
        offset,
        function: function.map(|f| object.symbols[f].name.clone()),
    }
}
// @end

// @listing reporter
/// Formats locations as ld's messages do, remembering the function it
/// last named, so that a run of messages about one function names it once
/// (`%H` and `%D` in ld's `vfinfo`).
#[derive(Debug, Default)]
pub struct Reporter {
    last: Option<(String, String)>,
}

impl Reporter {
    /// A location where the problem is: "file: in function `f':" on a line
    /// of its own when the function changes, then "f.c:(.text+0x4)"; or,
    /// outside any function, "file.o:(.data+0x0)".
    pub fn here(&mut self, at: &Location) -> String {
        let place = format!("({}+{:#x})", at.section, at.offset);
        let Some(function) = &at.function else {
            self.last = None;
            return format!("{}:{place}", at.object);
        };
        let mut out = String::new();
        let now = (at.object.clone(), function.clone());
        if self.last.as_ref() != Some(&now) {
            out += &format!("{}: in function `{function}':\n", at.object);
            self.last = Some(now);
        }
        if let Some(source) = &at.source {
            out += &format!("{source}:");
        }
        out + &place
    }

    /// A location that something else refers to, such as a first
    /// definition: "file.o:f.c:(.text+0x0)", or "file.o:(.data+0x0)".
    pub fn there(at: &Location) -> String {
        let source = at.source.as_ref().map_or(String::new(), |s| format!("{s}:"));
        format!("{}:{source}({}+{:#x})", at.object, at.section, at.offset)
    }
}
// @end

// @listing duplicates
/// Each strong definition of a name that an earlier file already defines
/// strongly, in ld's words, with both locations.
pub fn duplicates(objects: &[Object]) -> Result<()> {
    let mut first: HashMap<&str, (usize, usize)> = HashMap::new();
    let mut reporter = Reporter::default();
    let mut problems = Vec::new();
    for (file, object) in objects.iter().enumerate() {
        let globals = object.first_global.min(object.symbols.len());
        for (index, s) in object.symbols.iter().enumerate().skip(globals) {
            if s.bind != STB_GLOBAL || s.is_undefined() || s.is_common() {
                continue;
            }
            let at = |file: usize, index: usize| {
                let s = &objects[file].symbols[index];
                locate(&objects[file], s.section().unwrap_or(0), s.value)
            };
            match first.get(s.name.as_str()) {
                None => {
                    first.insert(&s.name, (file, index));
                }
                Some(&(f, i)) => problems.push(format!(
                    "{}: multiple definition of `{}'; {}: first defined here",
                    reporter.here(&at(file, index)),
                    s.name,
                    Reporter::there(&at(f, i))
                )),
            }
        }
    }
    if problems.is_empty() { Ok(()) } else { Err(Error::Link(problems)) }
}
// @end

// @listing undefined-references
/// An error for each relocation, in a section the link keeps, that refers
/// to a global nothing defines and that isn't weak, as ld reports them:
/// one per relocation, not one per name.
pub fn undefined_references(objects: &[Object], symbols: &Symbols) -> Result<()> {
    let mut reporter = Reporter::default();
    let mut problems = Vec::new();
    for (file, object) in objects.iter().enumerate() {
        for (index, section) in object.sections.iter().enumerate() {
            if !crate::layout::is_kept(section) || symbols.is_discarded(file, index) {
                continue;
            }
            let calls = tls_calls(&section.relocs);
            for r in section.relocs.iter().filter(|r| !calls.contains(&r.offset)) {
                let Some(s) = object.symbols.get(r.symbol as usize) else { continue };
                let Some(g) = symbols.bindings[file][r.symbol as usize] else {
                    continue;
                };
                let undefined =
                    symbols.globals[g].definition == Definition::Undefined;
                if undefined && s.bind != STB_WEAK {
                    let at = reporter.here(&locate(object, index, r.offset));
                    problems
                        .push(format!("{at}: undefined reference to `{}'", s.name));
                }
            }
        }
    }
    if problems.is_empty() { Ok(()) } else { Err(Error::Link(problems)) }
}
// @end

// @listing trace
/// What `-y name` (`--trace-symbol`) prints: each file, in the order the
/// link loaded them, that defines or refers to one of `names`.
pub fn trace_symbols(objects: &[Object], names: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    for object in objects {
        let globals = object.first_global.min(object.symbols.len());
        for s in &object.symbols[globals..] {
            if names.contains(&s.name) {
                let what =
                    if s.is_undefined() { "reference to" } else { "definition of" };
                lines.push(format!("{}: {what} {}", object.name, s.name));
            }
        }
    }
    lines
}
// @end

impl Link<'_> {
    // @listing truncated
    /// The message for relocation `r` of section `index` of `file`, whose
    /// value doesn't fit its field, as ld words it.
    pub(crate) fn truncated(
        &self,
        reporter: &mut Reporter,
        file: usize,
        index: usize,
        r: &Rela,
    ) -> String {
        let object = &self.objects[file];
        let symbol = &object.symbols[r.symbol as usize];
        let kind = crate::x86_64::name(r.kind).unwrap_or("?");
        let at = reporter.here(&locate(object, index, r.offset));
        if symbol.kind == STT_SECTION {
            let name = object.display_name(symbol);
            return format!(
                "{at}: relocation truncated to fit: {kind} against `{name}'"
            );
        }
        let (f, i) = match self.symbols.bindings[file][r.symbol as usize] {
            Some(g) => match self.symbols.globals[g].definition {
                Definition::Strong(s) | Definition::Weak(s) => (s.file, s.index),
                _ => (file, r.symbol as usize),
            },
            None => (file, r.symbol as usize),
        };
        let defined = &self.objects[f].symbols[i];
        let section = match defined.section() {
            _ if defined.is_absolute() => "*ABS*".to_string(),
            Some(si) => {
                let out = self.layout.output_of(f, si);
                out.map_or("*UND*".into(), |o| self.layout.sections[o].name.clone())
            }
            None => "*UND*".into(),
        };
        format!(
            "{at}: relocation truncated to fit: {kind} against symbol `{}' \
             defined in {section} section in {}",
            symbol.name, self.options.output
        )
    }
    // @end

    // @listing map
    /// A link map, as `-Map` writes it: first, as GNU ld's, why each archive
    /// member was loaded; then the output sections, their input sections,
    /// the gaps between them and the global symbols in them, in ld's line
    /// formats (ld also prints its whole linker script, which dowel has
    /// none of).
    pub fn map(&self, reasons: &[Reason]) -> String {
        let mut out = String::new();
        if !reasons.is_empty() {
            out +=
                "Archive member included to satisfy reference by file (symbol)\n\n";
            for reason in reasons {
                let member = &self.objects[reason.member].name;
                if member.len() >= 30 {
                    writeln!(out, "{member}").unwrap();
                    out += &" ".repeat(30);
                } else {
                    write!(out, "{member:<30}").unwrap();
                }
                writeln!(out, "{} ({})", self.objects[reason.by].name, reason.name)
                    .unwrap();
            }
            out += "\n";
        }
        out += "Memory map\n\n";
        let defined_in = self.symbols_by_section();
        for s in self.layout.sections.iter().filter(|s| s.size > 0) {
            writeln!(
                out,
                "{}0x{:016x} {:>10}",
                pad(&s.name, 16),
                s.addr,
                hex(s.size)
            )
            .unwrap();
            let mut end = s.addr;
            for &(piece, at) in &s.pieces {
                let Piece::Input { file, index } = piece else { continue };
                let addr = s.addr + at;
                if addr > end {
                    writeln!(
                        out,
                        " *fill*         0x{end:016x} {:>10} ",
                        hex(addr - end)
                    )
                    .unwrap();
                }
                let object = &self.objects[file];
                let input = &object.sections[index];
                // An edited .eh_frame's last entry fills the gap to the next.
                let next = s.pieces.iter().map(|&(_, a)| a).find(|&a| a > at);
                let size = match self.layout.eh_frames.section(file, index) {
                    Some(_) => next.unwrap_or(s.size) - at,
                    None => self
                        .layout
                        .merged
                        .section(file, index)
                        .map_or(input.size, |m| m.contents.len() as u64),
                };
                let name = format!(" {}", input.name);
                writeln!(
                    out,
                    "{}0x{addr:016x} {:>10} {}",
                    pad(&name, 16),
                    hex(size),
                    object.name
                )
                .unwrap();
                if size != input.size {
                    let raw = hex(input.size);
                    writeln!(
                        out,
                        "{}{raw:>11} (size before relaxing)",
                        " ".repeat(34)
                    )
                    .unwrap();
                }
                let mut names =
                    defined_in.get(&(file, index)).cloned().unwrap_or_default();
                names.sort();
                for (value, name) in names {
                    writeln!(
                        out,
                        "{}0x{value:016x}{}{name}",
                        " ".repeat(16),
                        " ".repeat(16)
                    )
                    .unwrap();
                }
                end = addr + size;
            }
            out += "\n";
        }
        out
    }

    /// The global symbols each input section defines, with their addresses.
    fn symbols_by_section(&self) -> HashMap<(usize, usize), Vec<(u64, String)>> {
        let mut by: HashMap<(usize, usize), Vec<(u64, String)>> = HashMap::new();
        for (g, global) in self.symbols.globals.iter().enumerate() {
            if let Definition::Strong(s) | Definition::Weak(s) = global.definition
                && let Some(i) = self.objects[s.file].symbols[s.index].section()
                && let Some(addr) = self.global_address(g)
            {
                by.entry((s.file, i)).or_default().push((addr, global.name.clone()));
            }
        }
        by
    }
    // @end
}

// @listing map-helpers
/// `name` padded to `width`, or on a line of its own and the next line
/// indented to `width`, if it doesn't fit with a space after it.
fn pad(name: &str, width: usize) -> String {
    if name.len() + 1 >= width {
        format!("{name}\n{}", " ".repeat(width))
    } else {
        format!("{name:<width$}")
    }
}

fn hex(n: u64) -> String {
    format!("{n:#x}")
}
// @end
