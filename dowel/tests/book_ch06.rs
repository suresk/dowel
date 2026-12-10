//! The examples in Chapter 6: `cargo test --test book_ch06`.
mod common;
use common::*;
use dowel::elf::*;
use dowel::{BASE, Layout, PAGE, Piece, Symbols, output_name, program_headers};

#[test]
fn output_section_names() {
    // @listing output-names
    // @unprinted Chapter 6 lists the mapping in prose
    assert_eq!(output_name(".text"), ".text");
    assert_eq!(output_name(".text.startup"), ".text");
    assert_eq!(output_name(".rodata.str1.1"), ".rodata");
    assert_eq!(output_name(".data.rel.local"), ".data");
    assert_eq!(output_name(".data.rel.ro.local"), ".data.rel.ro");
    assert_eq!(output_name(".bss.counter"), ".bss");
    assert_eq!(output_name(".textual"), ".textual"); // an orphan
    assert_eq!(output_name(".eh_frame"), ".eh_frame");
    // @end
}

// @listing lay-out
/// The layout of fixture program `name`, with addresses assigned.
fn lay_out(name: &str) -> (Vec<dowel::Object>, Layout) {
    let objects = program(name);
    let symbols = Symbols::resolve(&objects).unwrap();
    let mut layout = Layout::new(&objects, &symbols).unwrap();
    layout.assign_addresses().unwrap();
    (objects, layout)
}
// @end

#[test]
fn hello_layout() {
    // @listing hello-layout
    let (objects, layout) = lay_out("hello"); // start.o hello.o
    let sections: Vec<(&str, u64, u64)> = layout
        .sections
        .iter()
        .filter(|s| s.size > 0)
        .map(|s| (s.name.as_str(), s.addr, s.size))
        .collect();
    assert_eq!(
        sections,
        [
            (".text", 0x401000, 0x40),
            (".rodata", 0x402000, 0x12),
            (".eh_frame", 0x402018, 0x30)
        ]
    );
    // hello.o's .text.startup comes before start.o's .text, as in ld's.
    let text = layout.output_section(".text").unwrap();
    let first = text.pieces.iter().find(|(_, at)| *at == 0).unwrap().0;
    assert_eq!(first, Piece::Input { file: 1, index: 5 });
    assert_eq!(objects[1].sections[5].name, ".text.startup");
    assert_eq!(layout.input_address(0, 1), Some(0x401021)); // start.o's .text
    // @end
}

#[test]
fn hello_segments_are_lds() {
    // @listing hello-segments
    // @unprinted Chapter 6 shows ld's program headers for hello in Section 6.1
    let (_, layout) = lay_out("hello");
    let theirs = oracle("hello.ld.readelf");
    let ours = program_headers(&layout.segments);
    assert!(squeeze(&theirs).contains(&squeeze(&ours)), "{ours}");
    assert_eq!(layout.segments.len(), 4); // three PT_LOADs and PT_GNU_STACK
    // @end
}

#[test]
fn bss_takes_no_file_space() {
    // @listing bss
    // @unprinted Chapter 6 shows these numbers as ld's readelf output
    let (_, layout) = lay_out("data");
    let data = layout.output_section(".data").unwrap();
    let bss = layout.output_section(".bss").unwrap();
    assert_eq!((data.addr, data.size, data.align), (0x403000, 0x30, 16));
    assert_eq!((bss.addr, bss.size, bss.align), (0x403040, 0x2000, 32));
    assert_eq!(bss.kind, SHT_NOBITS);
    let rw = layout.segments[3];
    assert_eq!(
        (rw.offset, rw.vaddr, rw.filesz, rw.memsz),
        (0x3000, 0x403000, 0x30, 0x2040)
    );
    assert_eq!(rw.flags, PF_R | PF_W);
    assert_eq!(layout.file_size, 0x3030);
    // @end
}

#[test]
fn every_address_is_base_plus_offset() {
    // @listing congruent
    for name in programs() {
        let objects = program(&name);
        let Ok(symbols) = Symbols::resolve(&objects) else { continue };
        let Ok(mut layout) = Layout::new(&objects, &symbols) else { continue };
        layout.assign_addresses().unwrap();
        for s in layout.sections.iter().filter(|s| s.kind != SHT_NOBITS) {
            // @hide
            if s.flags & SHF_WRITE != 0 {
                continue; // RELRO sections move the data segment (Chapter 15)
            }
            // @show
            assert_eq!(s.addr, BASE + s.offset, "{name} {}", s.name);
        }
        for p in layout.segments.iter().filter(|p| p.kind == PT_LOAD) {
            assert_eq!(p.vaddr % PAGE, p.offset % PAGE, "{name}");
        }
    }
    // @end
}

#[test]
fn commons_go_at_the_end_of_bss() {
    // @listing commons
    let objects = program("common");
    let symbols = Symbols::resolve(&objects).unwrap();
    let mut layout = Layout::new(&objects, &symbols).unwrap();
    layout.assign_addresses().unwrap();
    let address = |name: &str| {
        let g = symbols.globals.iter().position(|g| g.name == name).unwrap();
        layout.common_address(g).unwrap()
    };
    assert_eq!(address("shared"), 0x403000);
    assert_eq!(address("wide"), 0x403020); // aligned to 32
    assert_eq!(address("shared"), ld_address("common", "shared"));
    assert_eq!(address("wide"), ld_address("common", "wide"));
    let bss = layout.output_section(".bss").unwrap();
    assert_eq!((bss.size, layout.segments.len()), (0x40, 5));
    // @end
}
