//! The examples in Chapter 7: `cargo test --test book_ch07`.
mod common;
use common::*;
use dowel::{Field, Link, Options, Place, apply};

#[test]
fn hello_by_hand() {
    // @listing by-hand
    let objects = program("hello");
    let link = Link::new(&objects, Options::default()).unwrap();
    let main = link.address("main").unwrap();
    let sys_write = link.address("sys_write").unwrap();
    assert_eq!((main, sys_write), (0x401000, 0x401031));

    // call sys_write: R_X86_64_PLT32 at main+0x16, S + A - P.
    let (s, a, p) = (sys_write as i64, -4, (main + 0x16) as i64);
    assert_eq!(s + a - p, 0x17);
    // lea .LC0(%rip), %rsi: R_X86_64_PC32 at main+0x11; .LC0 starts .rodata.
    let rodata = link.layout.output_section(".rodata").unwrap().addr;
    assert_eq!(rodata as i64 - 4 - (main + 0x11) as i64, 0xfeb);

    let image = link.image().unwrap();
    let code = &image[0x1000..];
    assert_eq!(code[0xe..0x15], [0x48, 0x8d, 0x35, 0xeb, 0x0f, 0, 0]);
    assert_eq!(code[0x15..0x1a], [0xe8, 0x17, 0, 0, 0]);
    // @end
}

#[test]
fn fields_and_their_ranges() {
    // @listing ranges
    let mut image = [0u8; 8];
    let at = Place { addr: 0x401000, offset: 0 };
    apply(Field::I32(-0x8000_0000), at, &mut image).unwrap();
    assert_eq!(image[..4], [0, 0, 0, 0x80]);
    apply(Field::U32(0xffff_ffff), at, &mut image).unwrap();
    assert_eq!(image[..4], [0xff; 4]);
    apply(Field::U64(-1), at, &mut image).unwrap();
    assert_eq!(image, [0xff; 8]);
    assert_eq!(
        apply(Field::U32(-1), at, &mut image).unwrap_err().to_string(),
        "out of range: -0x1 is not in [0, 0xffffffff]"
    );
    assert_eq!(
        apply(Field::I32(0x8000_0000), at, &mut image).unwrap_err().to_string(),
        "out of range: 0x80000000 is not in [-0x80000000, 0x7fffffff]"
    );
    // @end
}

#[test]
fn absolute_addresses() {
    // @listing absolute
    let objects = program("absolute"); // start.o absolute.nopic.o lib.nopic.o
    let link = Link::new(&objects, Options::default()).unwrap();
    let table = link.address("table").unwrap();
    assert_eq!(table, 0x403010);
    let image = link.image().unwrap();
    let main = (link.address("main").unwrap() - 0x40_0000) as usize;
    // mov $table, %edi (R_X86_64_32) and mov table(,%rax,4), %ebx (32S).
    assert_eq!(image[main + 6..main + 11], [0xbf, 0x10, 0x30, 0x40, 0x00]);
    assert_eq!(
        image[main + 0x12..main + 0x19],
        [0x8b, 0x1c, 0x85, 0x10, 0x30, 0x40, 0]
    );
    // @end
}

#[test]
fn pointers_in_data() {
    // @listing pointers
    let objects = program("data_nopic");
    let link = Link::new(&objects, Options::default()).unwrap();
    let image = link.image().unwrap();
    let pointers = (link.address("pointers").unwrap() - 0x40_0000) as usize;
    let word = |at: usize| u64::from_le_bytes(image[at..at + 8].try_into().unwrap());
    assert_eq!(word(pointers), link.address("a").unwrap());
    assert_eq!(word(pointers + 8), link.address("b").unwrap());
    // @end
}

#[test]
fn a_value_that_does_not_fit() {
    // @listing far
    let objects = program("far"); // start.o far.o far_def.o
    let link = Link::new(&objects, Options::default()).unwrap();
    assert_eq!(
        link.image().unwrap_err().to_string(),
        "far.o:(.text+0x1): relocation R_X86_64_32 against `far' out of range: \
         0x100000000 is not in [0, 0xffffffff]"
    );
    assert!(oracle("far.ld.stderr").contains(
        "relocation truncated to fit: R_X86_64_32 against symbol `far' \
         defined in *ABS* section"
    ));
    // @end
}
