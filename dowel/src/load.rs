//! Deciding which archive members a link needs, as GNU ld does: an archive
//! member is loaded only if it defines a symbol that is undefined when the
//! archive is reached on the link line.

use crate::archive::Archive;
use crate::elf::*;
use crate::error::Result;
use crate::object::Object;
use crate::shared::SharedLibrary;
use std::collections::HashMap;
use std::sync::Arc; // Chapter 22

// @listing input
/// One input on the link line.
pub enum Input {
    Object(Object),
    Archive(Archive),
    // @hide
    /// `--start-group` ... `--end-group`: archives searched again and again
    /// until none of them has a member to add (Chapter 14).
    Group(Vec<Input>),
    /// A shared library, such as `libc.so` (Chapter 22).
    Shared(SharedLibrary),
    // @show
}
// @end

// @listing state
/// What the objects loaded so far say about a global symbol's name.
#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// Referred to, and not defined.
    Undefined,
    /// Referred to only weakly: no reason to load a member.
    UndefinedWeak,
    /// A common symbol: a member that really defines it is loaded.
    Common,
    Defined,
}

/// The objects loaded so far, in the order they were loaded, which is the
/// order the link uses them in, and the state of every global name.
#[derive(Default)]
struct Loader {
    objects: Vec<Object>,
    states: HashMap<String, State>,
    // @hide
    /// The object that first referred to each name (Chapter 19).
    referrer: HashMap<String, usize>,
    /// Why each member was loaded, for the link map (Chapter 19).
    reasons: Vec<Reason>,
    /// The shared libraries, in link-line order (Chapter 22).
    shared: Vec<Arc<SharedLibrary>>,
    // @show
}
// @end

// @listing reason
/// Why an archive member is in the link: `objects[member]` defines `name`,
/// which `objects[by]` referred to (what ld's map prints as "Archive member
/// included to satisfy reference by file (symbol)").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    pub member: usize,
    pub by: usize,
    pub name: String,
}

/// As `load`, with the reason each archive member was loaded.
pub fn load_explained(inputs: Vec<Input>) -> Result<(Vec<Object>, Vec<Reason>)> {
    let mut loader = Loader::default();
    for input in inputs {
        match input {
            Input::Object(object) => {
                loader.add(object);
            }
            Input::Archive(archive) => {
                loader.search(&archive, &mut vec![false; archive.members.len()])?;
            }
            Input::Group(inputs) => loader.group(inputs)?,
            // @hide
            // A shared library (Chapter 22).
            Input::Shared(library) => loader.add_shared(library),
            // @show
        }
    }
    Ok((loader.objects, loader.reasons))
}
// @end

// @listing load
/// The objects of the link: each object on the link line, and each archive
/// member it needs, in place of the archive, in the order loaded.
pub fn load(inputs: Vec<Input>) -> Result<Vec<Object>> {
    let mut loader = Loader::default();
    for input in inputs {
        match input {
            Input::Object(object) => {
                loader.add(object);
            }
            Input::Archive(archive) => {
                loader.search(&archive, &mut vec![false; archive.members.len()])?;
            }
            // @hide
            Input::Group(inputs) => loader.group(inputs)?,
            Input::Shared(library) => loader.add_shared(library),
            // @show
        }
    }
    Ok(loader.objects)
}
// @end

// @listing load-dynamic
/// As `load_explained`, with the shared libraries on the link line, each
/// knowing how many objects came before it.
pub fn load_dynamic(
    inputs: Vec<Input>,
) -> Result<(Vec<Object>, Vec<Arc<SharedLibrary>>, Vec<Reason>)> {
    let mut loader = Loader::default();
    loader.group_once(inputs)?;
    Ok((loader.objects, loader.shared, loader.reasons))
}
// @end

impl Loader {
    // @listing add
    /// Adds `object` to the link, and its global symbols to the states.
    /// Returns whether it added a name that is undefined or common, which
    /// may be in a member already passed over.
    fn add(&mut self, object: Object) -> bool {
        let mut new = false;
        for s in &object.symbols[object.first_global.min(object.symbols.len())..] {
            let old = self.states.get(&s.name).copied();
            let state = if s.is_undefined() && s.bind == STB_WEAK {
                old.unwrap_or(State::UndefinedWeak)
            } else if s.is_undefined() {
                match old {
                    None | Some(State::UndefinedWeak) => State::Undefined,
                    Some(state) => state,
                }
            } else if s.is_common() {
                match old {
                    Some(State::Defined) => State::Defined,
                    _ => State::Common,
                }
            } else {
                State::Defined
            };
            new |= old.is_none() && state != State::Defined;
            // @hide
            if state != State::Defined {
                self.referrer.entry(s.name.clone()).or_insert(self.objects.len());
            }
            // @show
            self.states.insert(s.name.clone(), state);
        }
        self.objects.push(object);
        new
    }
    // @end

    // @listing search
    /// Searches `archive`'s index, in order, for names still undefined,
    /// loading the members that define them. A member can need a symbol
    /// that an earlier member defines, or make a weak reference strong, so
    /// the search starts over after any pass that loaded a member, as GNU
    /// ld's does (`elf_link_add_archive_symbols`). `loaded[member]` says which
    /// members are in. Returns whether any member was loaded.
    fn search(&mut self, archive: &Archive, loaded: &mut [bool]) -> Result<bool> {
        let mut any = false;
        loop {
            let mut again = false;
            for (name, member) in &archive.index {
                if loaded[*member] {
                    continue;
                }
                let wanted = match self.states.get(name) {
                    Some(State::Undefined) => true,
                    // ar's index lists common symbols too: only a member
                    // that really defines the name replaces a common one.
                    Some(State::Common) => defines(&archive.object(*member)?, name),
                    _ => false,
                };
                if wanted {
                    loaded[*member] = true;
                    // @hide
                    let by = self.referrer.get(name).copied().unwrap_or(0);
                    let at = self.objects.len();
                    self.reasons.push(Reason { member: at, by, name: name.clone() });
                    // @show
                    self.add(archive.object(*member)?);
                    (again, any) = (true, true);
                }
            }
            if !again {
                return Ok(any);
            }
        }
    }
    // @end

    // @listing add-shared
    /// Adds a shared library: every name it defines is defined from now
    /// on, so no archive member is loaded for it.
    fn add_shared(&mut self, mut library: SharedLibrary) {
        for s in library.definitions() {
            self.states.insert(s.name.clone(), State::Defined);
        }
        library.position = self.objects.len();
        self.shared.push(Arc::new(library));
    }

    /// The inputs of a whole link line, in order.
    fn group_once(&mut self, inputs: Vec<Input>) -> Result<()> {
        for input in inputs {
            match input {
                Input::Object(object) => {
                    self.add(object);
                }
                Input::Archive(archive) => {
                    self.search(&archive, &mut vec![false; archive.members.len()])?;
                }
                Input::Group(inputs) => self.group(inputs)?,
                Input::Shared(library) => self.add_shared(library),
            }
        }
        Ok(())
    }
    // @end

    // @listing group
    /// Adds the objects of a group, then searches its archives in turn,
    /// over and over, until a round of them loads nothing.
    fn group(&mut self, inputs: Vec<Input>) -> Result<()> {
        let mut archives = Vec::new();
        for input in inputs {
            match input {
                Input::Object(object) => {
                    self.add(object);
                }
                Input::Archive(archive) => {
                    let loaded = vec![false; archive.members.len()];
                    archives.push((archive, loaded));
                }
                Input::Group(inner) => self.group(inner)?, // as ld allows
                // @hide
                Input::Shared(library) => self.add_shared(library),
                // @show
            }
        }
        loop {
            let mut any = false;
            for (archive, loaded) in archives.iter_mut() {
                any |= self.search(archive, loaded)?;
            }
            if !any {
                return Ok(());
            }
        }
    }
    // @end
}

// @listing defines
/// Whether `object` has a real definition of `name`: not a common one.
fn defines(object: &Object, name: &str) -> bool {
    let globals = &object.symbols[object.first_global.min(object.symbols.len())..];
    globals.iter().any(|s| s.name == name && !s.is_undefined() && !s.is_common())
}
// @end
