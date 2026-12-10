//! The examples in Chapter 9: `cargo test --test book_ch09`.
mod common;
use common::*;
use dowel::x86_64::*;
use dowel::{Link, Object, Options, Rela, Relaxation, Target, link, relaxation_of};

#[test]
fn which_instructions_relax() {
    // @listing relaxable
    let rela = |kind, offset| Rela { offset, symbol: 1, kind, addend: -4 };
    // mov counter@GOTPCREL(%rip), %rax: 48 8b 05, then the field.
    let mov = [0x48, 0x8b, 0x05, 0, 0, 0, 0];
    assert_eq!(
        relaxation_of(&rela(R_X86_64_REX_GOTPCRELX, 3), &mov),
        Some(Relaxation::Mov)
    );
    assert_eq!(relaxation_of(&rela(R_X86_64_GOTPCREL, 3), &mov), None);
    // call *bump@GOTPCREL(%rip) and jmp *finish@GOTPCREL(%rip).
    let call = [0xff, 0x15, 0, 0, 0, 0];
    let jmp = [0xff, 0x25, 0, 0, 0, 0];
    assert_eq!(
        relaxation_of(&rela(R_X86_64_GOTPCRELX, 2), &call),
        Some(Relaxation::Call)
    );
    assert_eq!(
        relaxation_of(&rela(R_X86_64_GOTPCRELX, 2), &jmp),
        Some(Relaxation::Jump)
    );
    // cmp counter@GOTPCREL(%rip), %rax: 48 3b 05. Not one dowel relaxes.
    let cmp = [0x48, 0x3b, 0x05, 0, 0, 0, 0];
    assert_eq!(relaxation_of(&rela(R_X86_64_REX_GOTPCRELX, 3), &cmp), None);
    // A field at offset 1 has no room for an opcode before it.
    assert_eq!(relaxation_of(&rela(R_X86_64_GOTPCRELX, 1), &call), None);
    // @end
}

// @listing contents
/// The bytes of output section `name` in executable `exe`.
fn contents<'a>(exe: &'a Object, name: &str) -> &'a [u8] {
    exe.data(exe.section(name).unwrap().0)
}
// @end

#[test]
fn clang_reads_counter_without_the_got() {
    // @listing clang
    let objects = program("extern_clang"); // start.o extern_data.clang.o lib.o
    let link_ = Link::new(&objects, Options::default()).unwrap();
    assert!(link_.got.entries.is_empty());
    let exe = Object::parse("x", link_.write().unwrap()).unwrap();
    let main = (link_.address("main").unwrap() - 0x401000) as usize;
    let counter = link_.address("counter").unwrap() as u32;
    // mov counter@GOTPCREL(%rip), %rax became mov $counter, %rax.
    let text = contents(&exe, ".text");
    assert_eq!(text[main + 0xb..main + 0xe], [0x48, 0xc7, 0xc0]);
    assert_eq!(text[main + 0xe..main + 0x12], counter.to_le_bytes());
    // @end
}

#[test]
fn every_kind_of_got_access() {
    // @listing got
    let objects = program("got");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let counter = link_.symbols.globals.iter().position(|g| g.name == "counter");
    // Only the cmp kept its GOT entry.
    assert_eq!(link_.got.entries, [Target::Global(counter.unwrap())]);
    let exe = Object::parse("got", link_.write().unwrap()).unwrap();
    let got = contents(&exe, ".got");
    assert_eq!(got, link_.address("counter").unwrap().to_le_bytes());

    let main = (link_.address("main").unwrap() - 0x401000) as usize;
    let text = &contents(&exe, ".text")[main..];
    assert_eq!(text[..3], [0x48, 0xc7, 0xc0]); // mov $counter, %rax
    assert_eq!(text[9..12], [0x48, 0x3b, 0x05]); // cmp counter@GOT(%rip), %rax
    assert_eq!(text[0x16..0x18], [0x67, 0xe8]); // addr32 call bump
    assert_eq!(text[0x1f], 0xe9); // jmp finish
    assert_eq!(text[0x24], 0x90); // nop
    if let Some(run) = run("got", &link_.write().unwrap()) {
        assert_eq!(run.status, 20);
    }
    // @end
}

#[test]
fn the_unrelaxable_kinds() {
    // @listing unrelaxable
    // GOTPCREL from as -mrelax-relocations=no: the load stays a load.
    let objects = program("got_norelax");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    assert_eq!(link_.got.entries.len(), 1);
    let exe = Object::parse("x", link_.write().unwrap()).unwrap();
    let main = (link_.address("main").unwrap() - 0x401000) as usize;
    assert_eq!(contents(&exe, ".text")[main..main + 3], [0x48, 0x8b, 0x05]);

    // An undefined weak symbol's GOT entry holds 0, and
    // _GLOBAL_OFFSET_TABLE_ is the GOT's address.
    let objects = program("undef_weak");
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let exe = Object::parse("x", link_.write().unwrap()).unwrap();
    assert_eq!(contents(&exe, ".got"), [0; 8]);
    let got = exe.section(".got").unwrap().1.addr;
    // @hide
    // Chapter 12 moves _GLOBAL_OFFSET_TABLE_ to .got.plt, just after it.
    let got = got + 8;
    // @show
    assert_eq!(link_.address("_GLOBAL_OFFSET_TABLE_"), Some(got));
    // @end
}

#[test]
fn the_same_code_as_ld() {
    // @listing same-code
    let mut differ = Vec::new();
    for name in programs() {
        let Ok(exe) = link(&program(&name), Options::default()) else { continue };
        let exe = Object::parse(&name, exe).unwrap();
        if Some(contents(&exe, ".text").to_vec()) != ld_contents(&name, ".text") {
            differ.push(name);
        }
    }
    // got: ld also relaxes the cmp, to cmp $counter, %rax. got_norelax: ld
    // relaxes the mov even though the relocation is GOTPCREL. undef_weak
    // and got_addend load from a GOT that ld puts elsewhere.
    let expected = ["undef_weak", "got", "got_norelax", "got_addend"];
    // @hide
    // Chapter 12 puts the GOT where ld does.
    let expected = &expected[1..3];
    // @show
    assert_eq!(differ, expected);
    assert_eq!(ld_contents("got_norelax", ".text").unwrap()[0x20], 0x8d); // lea
    // @end
}

#[test]
fn dowel_refuses_only_what_ld_refuses() {
    // With the GOT, dowel links every program GNU ld links: the rest are
    // those ld refuses too (a duplicate, an undefined symbol, a symbol out
    // of reach, and from Chapter 14, archives in the wrong order).
    let mut linked = 0;
    for name in programs() {
        let ld_refused = fixture(&format!("oracle/{name}.ld.status")).exists();
        let ours = link(&program(&name), Options::default());
        assert_eq!(ours.is_err(), ld_refused, "{name}");
        linked += ours.is_ok() as usize;
    }
    assert_eq!(linked, programs().len() - ld_refusals());
}

#[test]
fn only_the_entry_itself_relaxes() {
    // counter@GOTPCREL+4(%rip) reads from 4 bytes into counter's GOT entry:
    // its addend is 0, not -4, so the mov stays a load, as GNU ld leaves it,
    // and the program's code is ld's.
    let object = object("got_addend");
    let (text, _) = object.section(".text").unwrap();
    let r = &object.sections[text].relocs[0];
    assert_eq!((r.kind, r.addend), (R_X86_64_REX_GOTPCRELX, 0));
    assert_eq!(relaxation_of(r, object.data(text)), None);
    let exe =
        Object::parse("x", link(&program("got_addend"), Options::default()).unwrap());
    let exe = exe.unwrap();
    if written(12) {
        // Once Chapter 12 puts the GOT where ld does.
        assert_eq!(
            Some(contents(&exe, ".text").to_vec()),
            ld_contents("got_addend", ".text")
        );
    }
    assert_eq!(oracle("got_addend.ld.exit"), "0\n");
}
