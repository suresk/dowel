//! Garbage collection of sections (`--gc-sections`): starting from the
//! sections that must stay, follow relocations to every section they
//! reach; the loaded sections nothing reaches are left out of the output.

use crate::eh_frame::is_eh_frame;
use crate::elf::*;
use crate::layout::is_kept;
use crate::object::Object;
use crate::resolve::{Definition, LinkerSymbol, Symbols};
use crate::startup::ScriptSymbol;

// @listing keep
/// Whether GNU ld's default script keeps input section `name` whether or
/// not anything refers to it (`KEEP` in the script): the code that runs
/// before and after `main`, and the arrays of pointers to it.
pub fn kept_by_script(name: &str) -> bool {
    const KEEP: [&str; 8] = [
        ".init",
        ".fini",
        ".preinit_array",
        ".init_array",
        ".fini_array",
        ".ctors",
        ".dtors",
        ".jcr",
    ];
    KEEP.iter().any(|k| {
        name == *k || name.strip_prefix(k).is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Whether input section `s` can be collected at all: it is loaded, it
/// has something in it, and it isn't `.eh_frame` (whose entries are
/// dropped one by one, Chapter 18) or a note.
fn collectable(s: &crate::object::Section) -> bool {
    is_kept(s) && s.size > 0 && !is_eh_frame(s) && s.kind != SHT_NOTE
}
// @end

// @listing collect
/// The sections of `objects` that nothing reachable from the roots refers
/// to, file by file in link-line order, as (file, index). The roots are
/// the sections that define the symbols `roots` names (the entry symbol,
/// and any `-u`), the sections the script keeps, and those marked
/// `SHF_GNU_RETAIN`.
pub fn collect(
    objects: &[Object],
    symbols: &Symbols,
    roots: &[&str],
) -> Vec<(usize, usize)> {
    let mut marked: Vec<Vec<bool>> =
        objects.iter().map(|o| vec![false; o.sections.len()]).collect();
    let mut work = Vec::new();
    let mut mark = |at: (usize, usize), work: &mut Vec<(usize, usize)>| {
        if !marked[at.0][at.1] {
            marked[at.0][at.1] = true;
            work.push(at);
        }
    };
    for name in roots {
        let defined = symbols.get(name).map(|g| g.definition);
        if let Some(Definition::Strong(s) | Definition::Weak(s)) = defined
            && let Some(i) = objects[s.file].symbols[s.index].section()
        {
            mark((s.file, i), &mut work);
        }
    }
    for (file, object) in objects.iter().enumerate() {
        for (index, s) in object.sections.iter().enumerate() {
            let retained = s.flags & SHF_GNU_RETAIN != 0;
            if is_kept(s) && (kept_by_script(&s.name) || retained) {
                mark((file, index), &mut work);
            }
        }
    }
    while let Some((file, index)) = work.pop() {
        for r in &objects[file].sections[index].relocs {
            for target in targets(objects, symbols, file, r.symbol as usize) {
                mark(target, &mut work);
            }
        }
    }
    let mut collected = Vec::new();
    for (file, object) in objects.iter().enumerate() {
        for (index, s) in object.sections.iter().enumerate() {
            if collectable(s)
                && !marked[file][index]
                && !symbols.is_discarded(file, index)
            {
                collected.push((file, index));
            }
        }
    }
    collected
}
// @end

// @listing targets
/// The sections a reference to symbol `symbol` of `file` keeps: the one
/// that defines it, or for `__start_SEC` and `__stop_SEC`, every section
/// called SEC.
fn targets(
    objects: &[Object],
    symbols: &Symbols,
    file: usize,
    symbol: usize,
) -> Vec<(usize, usize)> {
    let local = |file: usize, symbol: usize| {
        let s = objects[file].symbols.get(symbol)?;
        Some((file, s.section()?))
    };
    let Some(g) = symbols.bindings[file].get(symbol).copied().flatten() else {
        return local(file, symbol).into_iter().collect();
    };
    let global = &symbols.globals[g];
    match global.definition {
        Definition::Strong(s) | Definition::Weak(s) => {
            local(s.file, s.index).into_iter().collect()
        }
        Definition::Linker(LinkerSymbol::Script(
            ScriptSymbol::SectionStart | ScriptSymbol::SectionStop,
        )) => {
            let name = global.name.strip_prefix("__start_");
            let name = name.or(global.name.strip_prefix("__stop_")).unwrap_or("");
            let mut all = Vec::new();
            for (file, object) in objects.iter().enumerate() {
                for (index, s) in object.sections.iter().enumerate() {
                    if s.name == name {
                        all.push((file, index));
                    }
                }
            }
            all
        }
        _ => Vec::new(),
    }
}
// @end

impl crate::link::Link<'_> {
    // @listing gc-report
    /// What `--print-gc-sections` prints, a line per section collected, in
    /// GNU ld's words.
    pub fn gc_report(&self) -> Vec<String> {
        let line = |&(file, index): &(usize, usize)| {
            let object = &self.objects[file];
            let name = &object.sections[index].name;
            format!("removing unused section '{name}' in file '{}'", object.name)
        };
        self.collected.iter().map(line).collect()
    }
    // @end
}
