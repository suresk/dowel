//! dowel, the static linker for x86-64 Linux built in *Build a Linker in Rust*.

mod archive;
mod diagnostics;
mod dump;
mod dynamic;
mod dynlink;
mod eh_frame;
pub mod elf;
mod error;
mod gc;
mod got;
mod layout;
mod link;
mod load;
mod merge;
mod notes;
mod object;
mod plt;
mod reader;
mod relocate;
mod resolve;
mod runner;
mod script;
mod shared;
mod startup;
mod symtab;
mod tls;
mod write;
pub mod x86_64;

pub use archive::{AR_MAGIC, Archive, Member, member_of};
pub use diagnostics::{
    Location, Reporter, duplicates, locate, trace_symbols, undefined_references,
};
pub use dump::program_headers;
pub use dynlink::{Copy, Imports, Made, bucket_count, elf_hash, gnu_hash};
pub use eh_frame::{EhFrames, EhSection, Entry, Kind, is_eh_frame};
pub use error::{Error, Result};
pub use gc::{collect, kept_by_script};
pub use got::{
    Got, Relaxation, Target, has_address, is_undefined_weak, relaxation_of,
};
pub use layout::{
    BASE, Class, LIMIT, Layout, OutputSection, PAGE, Piece, is_kept, output_name,
};
pub use link::{Link, Options, build_id, link};
pub use load::{Input, Reason, load, load_dynamic, load_explained};
pub use merge::{Merged, MergedSection};
pub use notes::{
    discarded_sections, executable_stack, merged_properties, note, properties_of,
    sha1,
};
pub use object::{Header, Object, Rela, Section, Segment, Symbol, string_at};
pub use plt::{plt_entry, plt_header};
pub use reader::{Reader, slice};
pub use relocate::{Field, Place, RelocError, apply};
pub use resolve::{Definition, Global, LinkerSymbol, SymbolRef, Symbols};
pub use runner::{DOCKER_IMAGE, Run, Runner, TOOLS_IMAGE, write_executable};
pub use script::{ScriptInput, script_inputs};
pub use shared::SharedLibrary;
pub use startup::{
    Provide, SCRIPT_SYMBOLS, ScriptSymbol, define_script_symbols, is_c_identifier,
};
pub use symtab::{StringTable, bfd_hash, hash_order};
pub use tls::{TlsRelaxation, TlsSegment, is_tls_bss, tls_calls, tls_relaxation};
pub use write::align_up;
