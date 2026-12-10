//! The examples in Chapter 5: `cargo test --test book_ch05`.
mod common;
use common::*;
use dowel::{Definition, SymbolRef, Symbols};

#[test]
fn every_name_once() {
    // @listing main-lib
    let objects = program("main_lib"); // start.o main.o lib.o
    let symbols = Symbols::resolve(&objects).unwrap();
    let names: Vec<&str> = symbols.globals.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "_start",
            "main",
            "sys_write",
            "sys_exit",
            "bump",
            "counter",
            "table",
            "sum"
        ]
    );
    let bump = symbols.get("bump").unwrap();
    assert_eq!(bump.definition, Definition::Strong(SymbolRef { file: 2, index: 3 }));
    assert_eq!(objects[2].symbols[3].name, "bump");
    assert!(bump.strong_reference);
    // main.o's undefined `bump` and lib.o's definition bind to the same global.
    let main_o = objects[1].symbols.iter().position(|s| s.name == "bump").unwrap();
    assert_eq!(symbols.bindings[1][main_o], symbols.bindings[2][3]);
    assert!(symbols.check_undefined(&objects).is_ok());
    // @end
}

#[test]
fn weak_and_strong() {
    // @listing weak-strong
    let winner = |program_name: &str| {
        let objects = program(program_name);
        let symbols = Symbols::resolve(&objects).unwrap();
        match symbols.get("value").unwrap().definition {
            Definition::Weak(s) => format!("weak in {}", objects[s.file].name),
            Definition::Strong(s) => format!("strong in {}", objects[s.file].name),
            other => format!("{other:?}"),
        }
    };
    assert_eq!(winner("weak_only"), "weak in weak_default.o");
    assert_eq!(winner("weak_then_strong"), "strong in strong.o");
    assert_eq!(winner("strong_then_weak"), "strong in strong.o");
    // GNU ld's executables return what `value` returned:
    assert_eq!(oracle("weak_only.ld.exit"), "1\n");
    assert_eq!(oracle("weak_then_strong.ld.exit"), "2\n");
    assert_eq!(oracle("strong_then_weak.ld.exit"), "2\n");
    // @end
}

#[test]
fn an_undefined_weak_reference() {
    // @listing undefined-weak
    let objects = program("undef_weak");
    let symbols = Symbols::resolve(&objects).unwrap();
    let maybe = symbols.get("maybe").unwrap();
    assert_eq!(maybe.definition, Definition::Undefined);
    assert!(!maybe.strong_reference);
    // `maybe` is no error. The one undefined name is the linker's to define.
    assert_eq!(
        symbols.check_undefined(&objects).unwrap_err().to_string(),
        "undef_weak.o: undefined reference to `_GLOBAL_OFFSET_TABLE_'"
    );
    // @end
}

#[test]
fn duplicate_definitions() {
    // @listing duplicate
    let error = Symbols::resolve(&program("duplicate")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "dup2.o: multiple definition of `dup'; dup1.o: first defined here"
    );
    assert_eq!(
        oracle("duplicate.ld.stderr"),
        "ld: dup2.o:(.data+0x0): multiple definition of `dup'; \
         dup1.o:(.data+0x0): first defined here\n"
    );
    // @end
}

#[test]
fn undefined_references() {
    // @listing undefined
    let objects = program("undefined"); // start.o main.o, without lib.o
    let symbols = Symbols::resolve(&objects).unwrap();
    let error = symbols.check_undefined(&objects).unwrap_err();
    assert_eq!(
        error.to_string(),
        "main.o: undefined reference to `bump'\n\
         main.o: undefined reference to `counter'\n\
         main.o: undefined reference to `table'"
    );
    // @end
}

#[test]
fn common_symbols_merge() {
    // @listing commons
    let objects = program("common_sizes"); // common1.o common3.o common2.o
    let symbols = Symbols::resolve(&objects).unwrap();
    let Definition::Common { first, size, align } =
        symbols.get("wide").unwrap().definition
    else {
        panic!("wide is not COMMON");
    };
    // int wide[2] in common3.o, long wide[4] in common2.o: the larger wins.
    assert_eq!(
        (objects[first.file].name.as_str(), size, align),
        ("common2.common.o", 32, 32)
    );
    let shared = symbols.get("shared").unwrap().definition;
    assert!(matches!(shared, Definition::Common { size: 4, align: 4, .. }));
    // @end
}

#[test]
fn common_beats_weak() {
    // @listing common-weak
    for program_name in ["weak_then_common", "common_then_weak"] {
        let symbols = Symbols::resolve(&program(program_name)).unwrap();
        let x = symbols.get("x").unwrap().definition;
        assert!(matches!(x, Definition::Common { size: 4, .. }), "{program_name}");
        // getx() returned 0, the COMMON x, not 5, the weak one: 0 + 10.
        assert_eq!(oracle(&format!("{program_name}.ld.exit")), "10\n");
    }
    // @end
}
