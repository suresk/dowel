//! The examples in Chapter 4: `cargo test --test book_ch04`.
mod common;
use common::*;
use dowel::elf::*;
use dowel::{Header, Object, Segment};

// @listing executable
/// An executable whose one segment maps the whole file, headers included,
/// at 0x400000, and starts running at `code`, which follows the headers.
fn executable(code: &[u8]) -> Vec<u8> {
    let headers = EHDR_SIZE + PHDR_SIZE;
    let size = headers + code.len() as u64;
    let header = Header {
        kind: ET_EXEC,
        entry: 0x40_0000 + headers,
        phoff: EHDR_SIZE,
        phnum: 1,
        shoff: 0,
        shnum: 0,
        shstrndx: 0,
    };
    let segment = Segment {
        kind: PT_LOAD,
        flags: PF_R | PF_X,
        offset: 0,
        vaddr: 0x40_0000,
        filesz: size,
        memsz: size,
        align: 0x1000,
    };
    [header.to_bytes(), segment.to_bytes(), code.to_vec()].concat()
}

/// mov $60, %eax; mov $42, %edi; syscall: exit(42).
const EXIT_42: [u8; 12] = [
    0xb8, 0x3c, 0, 0, 0, // mov $60, %eax   (60 is exit)
    0xbf, 0x2a, 0, 0, 0, // mov $42, %edi   (the status)
    0x0f, 0x05, //          syscall
];
// @end

#[test]
fn an_executable_from_nothing() {
    // @listing exit-42
    let exe = executable(&EXIT_42);
    assert_eq!(exe.len(), 132);
    let parsed = Object::parse("exit42", exe.clone()).unwrap();
    assert_eq!(parsed.header.entry, 0x40_0078);
    assert_eq!(parsed.segments[0].filesz, 132);
    assert!(parsed.sections.is_empty());

    if let Some(run) = run("exit42", &exe) {
        assert_eq!(run.status, 42);
    }
    // @end
}

#[test]
fn hello_from_nothing() {
    // @listing hi
    let mut code = vec![
        0xb8, 1, 0, 0, 0, //                 mov $1, %eax    (write)
        0xbf, 1, 0, 0, 0, //                 mov $1, %edi    (stdout)
        0x48, 0x8d, 0x35, 16, 0, 0, 0, //   lea 16(%rip), %rsi
        0xba, 3, 0, 0, 0, //                 mov $3, %edx    (the length)
        0x0f, 0x05, //                       syscall
        0xb8, 0x3c, 0, 0, 0, //              mov $60, %eax   (exit)
        0x31, 0xff, //                       xor %edi, %edi
        0x0f, 0x05, //                       syscall
    ];
    // lea's displacement counts from the end of the lea, at offset 17.
    assert_eq!(code.len() - 17, 16);
    code.extend_from_slice(b"Hi\n");
    assert_eq!(executable(&code).len(), 156);

    if let Some(run) = run("hi", &executable(&code)) {
        assert_eq!((run.status, run.stdout.as_slice()), (0, &b"Hi\n"[..]));
    }
    // @end
}

#[test]
fn a_bad_entry_point() {
    // @listing bad-entry
    let mut exe = executable(&EXIT_42);
    // e_entry is 24 bytes into the header. Address 0 is not mapped.
    exe[24..32].copy_from_slice(&0u64.to_le_bytes());
    if let Some(run) = run("bad_entry", &exe) {
        assert_eq!(run.status, 128 + 11); // SIGSEGV
    }
    // @end
}

#[test]
fn ld_puts_code_on_its_own_page() {
    // @listing ld-layout
    let answer = oracle("answer.ld.readelf");
    assert!(answer.contains("Entry point address:               0x401006"));
    let loads: Vec<String> =
        answer.lines().filter(|l| l.contains("LOAD")).map(squeeze).collect();
    assert_eq!(loads.len(), 3);
    // Type, Offset, VirtAddr, PhysAddr, FileSiz, MemSiz, Flg, Align:
    assert!(loads[0].starts_with("LOAD 0x000000 0x0000000000400000"));
    assert!(loads[0].ends_with("0x000120 0x000120 R 0x1000"));
    assert!(loads[1].starts_with("LOAD 0x001000 0x0000000000401000"));
    assert!(loads[1].ends_with("0x000025 0x000025 R E 0x1000"));
    // @end
}
