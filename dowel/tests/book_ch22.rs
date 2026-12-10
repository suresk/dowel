//! The examples in Chapter 22: `cargo test --test book_ch22`, reading
//! musl's shared C library. It needs `cargo xtask musl`; without it, it
//! says so and passes.
mod common;
use common::*;
use dowel::*;

/// musl's `libc.so`, or `None`, after saying so.
fn libc_so() -> Option<SharedLibrary> {
    let path = fixture("musl/libc.so");
    if !path.exists() {
        eprintln!("skipped: no libc.so in fixtures/musl; run `cargo xtask musl`");
        return None;
    }
    Some(SharedLibrary::parse("libc.so", std::fs::read(path).unwrap()).unwrap())
}

// @listing what-libc-offers
#[test]
fn what_libc_so_offers() {
    let Some(libc) = libc_so() else { return };
    // Every dynamic symbol readelf lists, with its value, size and name.
    let ld = squeeze(&oracle("libc.so.readelf"));
    let is_symbol = |l: &&str| {
        let (number, rest) = l.split_once(": ").unwrap_or(("x", ""));
        number.parse::<usize>().is_ok() && rest.len() > 16
    };
    let ld: Vec<&str> = ld.lines().filter(is_symbol).collect();
    assert_eq!(ld.len(), libc.symbols.len());
    for (s, line) in libc.symbols.iter().zip(&ld) {
        let ours = format!("{:016x} {}", s.value, s.size);
        assert!(line.contains(&ours) && line.ends_with(&s.name), "{line}");
    }
    // It has no DT_SONAME, so a link records the name it was given.
    assert_eq!(libc.soname, None);
    assert_eq!(libc.needed_name(), "libc.so");
    let defined: Vec<&str> = libc.definitions().map(|s| s.name.as_str()).collect();
    for name in ["puts", "printf", "__libc_start_main", "environ", "__environ"] {
        assert!(defined.contains(&name), "{name}");
    }
    assert!(oracle("dyn_musl.ld.readelf").contains(
        "(NEEDED)             Shared library: [/usr/lib/x86_64-linux-musl/libc.so]"
    ));
}
// @end
