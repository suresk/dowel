//! Symbol resolution: deciding, for every global name in the link, which
//! input file's symbol it refers to.

use crate::elf::*;
use crate::error::{Error, Result};
use crate::notes::discarded_sections;
use crate::object::{Object, Section};
use crate::shared::SharedLibrary;
use crate::startup::ScriptSymbol;
use crate::tls::only_tls_calls;
use std::collections::HashMap;
use std::sync::Arc; // Chapter 22

// @listing symbol-ref
/// A symbol of one input file: the file's position on the link line and the
/// symbol's index in its symbol table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SymbolRef {
    pub file: usize,
    pub index: usize,
}
// @end

// @listing definition
/// The definition a global name resolves to, so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Definition {
    /// No file has defined it yet.
    Undefined,
    /// A weak definition, which a strong one or a COMMON symbol replaces.
    Weak(SymbolRef),
    /// A COMMON symbol: the linker allocates it in `.bss`, with the largest
    /// size and alignment of all the files that have it. `first` is the
    /// first file's symbol with that size.
    Common { first: SymbolRef, size: u64, align: u64 },
    /// A strong definition, in a section or absolute. There can be one.
    Strong(SymbolRef),
    // @hide
    /// A symbol the linker defines itself (Chapter 9).
    Linker(LinkerSymbol),
    /// A definition in a shared library: symbol `index` of library
    /// `library`'s dynamic symbol table (Chapter 22).
    Shared(SymbolRef),
    // @show
}
// @end

// @listing linker-symbol
/// The symbols the linker defines when an input refers to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkerSymbol {
    /// `_GLOBAL_OFFSET_TABLE_`, the address of the GOT.
    GlobalOffsetTable,
    // @hide
    /// A symbol from GNU ld's default script, such as `_end` (Chapter 15).
    Script(ScriptSymbol),
    /// `_DYNAMIC`, the address of `.dynamic` (Chapter 21).
    Dynamic,
    // @show
}
// @end

// @listing combine
/// The definition that wins when a file brings `new` to a name that has
/// `old` so far, or the two symbols that clash if both are strong.
fn combine(
    old: Definition,
    new: Definition,
) -> std::result::Result<Definition, [SymbolRef; 2]> {
    use Definition::*;
    Ok(match (old, new) {
        (_, Undefined) => old,
        (Undefined, _) => new,
        (Strong(a), Strong(b)) => return Err([a, b]),
        (Strong(_), _) => old,
        (_, Strong(_)) => new,
        (Common { first, size, align }, Common { first: f, size: s, align: a }) => {
            let first = if s > size { f } else { first };
            Common { first, size: size.max(s), align: align.max(a) }
        }
        (Common { .. }, Weak(_)) => old, // GNU ld: COMMON beats a weak definition
        (Weak(_), Common { .. }) => new,
        (Weak(_), Weak(_)) => old, // the first weak definition stays
        // @hide
        (Linker(_) | Shared(_), _) | (_, Linker(_) | Shared(_)) => unreachable!(),
        // @show
    })
}
// @end

// @listing global
/// A global name and what it resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Global {
    pub name: String,
    pub definition: Definition,
    /// Whether some file refers to it with an undefined symbol that isn't
    /// weak. Only such a reference makes it an error for nothing to define
    /// the name; a weak reference to nothing resolves to address 0.
    pub strong_reference: bool,
}

/// Every global name in a link, in the order the link line first mentions
/// each, and for every symbol of every file, the global it binds to.
#[derive(Debug)]
pub struct Symbols {
    pub globals: Vec<Global>,
    by_name: HashMap<String, usize>,
    /// `bindings[file][index]`: the index in `globals` that symbol `index` of
    /// input `file` binds to, or `None` for a local symbol.
    pub bindings: Vec<Vec<Option<usize>>>,
    // @hide
    /// `discarded[file][index]`: whether section `index` of `file` belongs
    /// to a COMDAT group another file already has (Chapter 12).
    pub discarded: Vec<Vec<bool>>,
    /// The shared libraries of the link, and how many of `globals` the
    /// input files mention; those after are names only a library has
    /// (Chapter 22).
    pub libraries: Vec<Arc<SharedLibrary>>,
    pub regular: usize,
    // @show
}
// @end

// @listing definition-of
/// What symbol `index` of input `file` offers to its name.
fn definition_of(object: &Object, file: usize, index: usize) -> Definition {
    let s = &object.symbols[index];
    let at = SymbolRef { file, index };
    if s.is_undefined() {
        Definition::Undefined
    } else if s.is_common() {
        Definition::Common { first: at, size: s.size, align: s.value }
    } else if s.bind == STB_WEAK {
        Definition::Weak(at)
    } else {
        Definition::Strong(at)
    }
}
// @end

impl Symbols {
    // @listing new
    /// No symbols yet.
    pub fn new() -> Symbols {
        Symbols {
            globals: Vec::new(),
            by_name: HashMap::new(),
            bindings: Vec::new(),
            // @hide
            discarded: Vec::new(),
            libraries: Vec::new(),
            regular: 0,
            // @show
        }
    }

    /// The global called `name`.
    pub fn get(&self, name: &str) -> Option<&Global> {
        self.by_name.get(name).map(|&i| &self.globals[i])
    }

    /// The index in `globals` of `name`, added as undefined if it is new.
    fn intern(&mut self, name: &str) -> usize {
        if let Some(&i) = self.by_name.get(name) {
            return i;
        }
        self.globals.push(Global {
            name: name.to_string(),
            definition: Definition::Undefined,
            strong_reference: false,
        });
        self.by_name.insert(name.to_string(), self.globals.len() - 1);
        self.globals.len() - 1
    }
    // @end

    // @listing add
    /// Adds the global symbols of `object`, the next file on the link line.
    /// Each clash of two strong definitions is described in `clashes`.
    pub fn add(&mut self, objects: &[Object], clashes: &mut Vec<String>) {
        let file = self.bindings.len();
        let object = &objects[file];
        let mut bindings = vec![None; object.symbols.len()];
        for (index, s) in object.symbols.iter().enumerate().skip(object.first_global)
        {
            let g = self.intern(&s.name);
            bindings[index] = Some(g);
            if s.is_undefined() && s.bind != STB_WEAK {
                self.globals[g].strong_reference = true;
            }
            let new = definition_of(object, file, index);
            // @hide
            // A definition in a discarded group's section is no definition.
            let in_discarded =
                s.section().is_some_and(|i| self.is_discarded(file, i));
            let new = if in_discarded { Definition::Undefined } else { new };
            // @show
            match combine(self.globals[g].definition, new) {
                Ok(d) => self.globals[g].definition = d,
                Err([first, again]) => clashes.push(format!(
                    "{}: multiple definition of `{}'; {}: first defined here",
                    objects[again.file].name, s.name, objects[first.file].name
                )),
            }
        }
        self.bindings.push(bindings);
    }
    // @end

    // @listing resolve
    /// Resolves the global symbols of `objects`, in link-line order.
    pub fn resolve(objects: &[Object]) -> Result<Symbols> {
        let mut symbols = Symbols::new();
        // @hide
        symbols.discarded = discarded_sections(objects);
        // @show
        let mut clashes = Vec::new();
        for _ in objects {
            symbols.add(objects, &mut clashes);
        }
        if !clashes.is_empty() {
            return Err(Error::Link(clashes));
        }
        Ok(symbols)
    }
    // @end

    // @listing is-discarded
    /// Whether section `index` of input `file` was discarded with its
    /// COMDAT group.
    pub fn is_discarded(&self, file: usize, index: usize) -> bool {
        self.discarded.get(file).and_then(|d| d.get(index)).copied().unwrap_or(false)
    }
    // @end

    // @listing check-undefined
    /// An error naming each reference, file by file, to a global that is
    /// still undefined, unless every reference to it is weak.
    pub fn check_undefined(&self, objects: &[Object]) -> Result<()> {
        let mut problems = Vec::new();
        for (file, object) in objects.iter().enumerate() {
            for (index, s) in object.symbols.iter().enumerate() {
                let Some(g) = self.bindings[file][index] else { continue };
                let global = &self.globals[g];
                if s.is_undefined()
                    && s.bind != STB_WEAK
                    && global.definition == Definition::Undefined
                {
                    // @hide
                    if only_tls_calls(object, index) {
                        continue; // relaxed away, as ld does (Chapter 16)
                    }
                    if self.only_in_discarded(object, file, index) {
                        continue; // in collected code (Chapter 18)
                    }
                    // @show
                    problems.push(format!(
                        "{}: undefined reference to `{}'",
                        object.name, s.name
                    ));
                }
            }
        }
        if problems.is_empty() { Ok(()) } else { Err(Error::Link(problems)) }
    }
    // @end

    // @listing only-in-discarded
    /// Whether symbol `index` of `object` (input `file`) is used, but only
    /// by relocations in sections the link leaves out (Chapter 18).
    fn only_in_discarded(&self, object: &Object, file: usize, index: usize) -> bool {
        let refers =
            |s: &Section| s.relocs.iter().any(|r| r.symbol as usize == index);
        let users: Vec<usize> = (0..object.sections.len())
            .filter(|&i| refers(&object.sections[i]))
            .collect();
        !users.is_empty() && users.iter().all(|&i| self.is_discarded(file, i))
    }
    // @end

    // @listing define-always
    /// Makes the linker the definer of `name` unless a file defines it,
    /// whether or not any file refers to it.
    pub fn define_always(&mut self, name: &str, symbol: LinkerSymbol) {
        let g = self.intern(name);
        if self.globals[g].definition == Definition::Undefined {
            self.globals[g].definition = Definition::Linker(symbol);
        }
    }
    // @end

    // @listing define
    /// Makes the linker the definer of `name`, if some file refers to it
    /// and none defines it.
    pub fn define(&mut self, name: &str, symbol: LinkerSymbol) {
        if let Some(&g) = self.by_name.get(name)
            && self.globals[g].definition == Definition::Undefined
        {
            self.globals[g].definition = Definition::Linker(symbol);
        }
    }
    // @end
}

impl Symbols {
    // @listing resolve-shared
    /// Adds what `libraries` define, in link-line order: each name no
    /// input file defines takes the first library definition of it. Names
    /// only a library has are added too, after the others, for the copies
    /// of variables that bring their aliases along (`copies`).
    pub fn add_shared(&mut self, libraries: Vec<Arc<SharedLibrary>>) {
        self.regular = self.globals.len();
        for (library, l) in libraries.iter().enumerate() {
            for (index, s) in l.symbols.iter().enumerate().skip(l.first_global) {
                if s.is_undefined() {
                    continue;
                }
                // @hide
                if l.is_hidden(index) {
                    continue; // an old version, not what a name means (Chapter 25)
                }
                // @show
                let g = self.intern(&s.name);
                if self.globals[g].definition == Definition::Undefined {
                    let at = SymbolRef { file: library, index };
                    self.globals[g].definition = Definition::Shared(at);
                }
            }
        }
        self.libraries = libraries;
    }

    /// The index in `globals` of `name`.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    // @hide
    /// Whether library `l` is needed: `DT_NEEDED`. One `--as-needed`, or in
    /// `AS_NEEDED`, is only if something binds to it (Chapter 25), though
    /// GNU ld still reads its names.
    pub fn needs(&self, l: usize) -> bool {
        !self.libraries[l].as_needed
            || self.globals[..self.regular].iter().any(
                |g| matches!(g.definition, Definition::Shared(at) if at.file == l),
            )
    }
    // @show

    /// The library symbol a `Definition::Shared` refers to.
    pub fn shared_symbol(&self, at: SymbolRef) -> &crate::object::Symbol {
        &self.libraries[at.file].symbols[at.index]
    }
    // @end
}

impl Default for Symbols {
    fn default() -> Symbols {
        Symbols::new()
    }
}
