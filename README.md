# dowel

dowel is a static linker for x86-64 Linux, written in safe Rust with no dependencies beyond
the standard library. It reads the relocatable object files that `cc -c` writes (GCC and
Clang), resolves their symbols, lays out their sections, applies their relocations, and
writes an ELF executable that runs.

It is the code for the book *Build a Linker in Rust*. The book builds dowel
one chapter at a time, and every listing in it is printed from this repository, so the code
here is the code on the page.

dowel is for learning. It links what the book's chapters cover so far and checks what it
links against GNU ld: the tests compare its executables with ld's, byte for byte where the
two should agree.

## What is here

| Chapter | | Main files |
|---|---|---|
| 1 | An object file is a table of sections | `src/reader.rs`, `src/elf.rs`, `src/object.rs`, `src/dump.rs`, `src/error.rs` |
| 2 | Symbols and string tables | `src/object.rs`, `src/dump.rs` |
| 3 | Relocations | `src/object.rs`, `src/x86_64.rs`, `src/dump.rs` |
| 4 | An executable from nothing | `src/write.rs`, `src/runner.rs` |
| 5 | Resolving symbols | `src/resolve.rs` |
| 6 | Laying out memory | `src/layout.rs` |
| 7 | Applying relocations | `src/link.rs`, `src/relocate.rs` |
| 8 | Writing the executable | `src/link.rs`, `src/main.rs` |
| 9 | The GOT and relaxation | `src/got.rs`, `src/link.rs` |
| 10 | The symbol table | `src/symtab.rs`, `src/link.rs` |
| 11 | Merging strings and constants | `src/merge.rs`, `src/layout.rs` |
| 12 | Notes, groups, the stack and RELRO | `src/notes.rs`, `src/layout.rs` |
| 13 | Static archives | `src/archive.rs`, `src/load.rs` |
| 14 | The order of the link line | `src/load.rs`, `src/main.rs` |
| 15 | Startup: crt1.o, crti.o and crtn.o | `src/startup.rs`, `src/layout.rs` |
| 16 | Thread-local storage (optional) | `src/tls.rs` |
| 17 | Hello, musl | `src/got.rs`, `xtask/src/musl.rs` (run `cargo xtask musl` first) |
| 18 | Garbage collection of sections | `src/gc.rs` |
| 19 | Diagnostics | `src/diagnostics.rs` |
| 20 | The scoreboard | `xtask/src/scoreboard.rs`, `xtask/scoreboard.sh` |
| 21 | Position-independent executables | `src/dynamic.rs` |
| 22 | Linking against a shared library | `src/shared.rs`, `src/dynlink.rs`, `src/load.rs` |
| 23 | The dynamic sections | `src/dynlink.rs`, `src/dynamic.rs` |
| 24 | The PLT | `src/plt.rs`, `src/dynlink.rs` |
| 25 | glibc and symbol versions | `src/script.rs`, `src/shared.rs` |

Paths are inside `dowel/`.

## What you need

- Rust 1.99 or later (`rust-toolchain.toml` pins it).
- To run what dowel links: x86-64 Linux, or Docker. The output is an x86-64 Linux
  executable, so on macOS (Intel or Apple silicon) or Windows the tests that run programs
  use a linux/amd64 container. On an ARM Mac, Docker runs it under emulation.

Nothing else. The test inputs are committed: the C and assembly sources in
`dowel/fixtures/src`, the objects GCC, Clang and GNU as made from them in
`dowel/fixtures/obj`, and what GNU binutils said about each in `dowel/fixtures/oracle`. So
`cargo test` needs neither a C compiler nor Docker.

## Commands

```text
$ cargo test                           # everything that needs no x86-64 Linux
$ DOWEL_RUN=docker cargo test          # and run every linked program in Docker
$ cargo xtask docker                   # that, then GNU readelf on every executable
$ cargo run --bin dowel -- -o hello dowel/fixtures/obj/start.o dowel/fixtures/obj/hello.o
$ cargo xtask sections file.o          # section headers, as readelf -S -W prints them
$ cargo xtask symbols file.o           # the symbol table, as readelf -s -W
$ cargo xtask relocs file.o            # the relocations, as readelf -r -W
```

On x86-64 Linux, `cargo test` runs the linked programs natively. `DOWEL_RUN` overrides the
choice: `native`, `docker`, or `off` to check bytes only.

## Following the book

The repository is a Cargo workspace with two crates. `dowel/` is the library and the
`dowel` command, and `xtask/` holds the tools above. Each chapter has a test file,
`dowel/tests/book_chNN.rs`, which holds the examples the chapter prints: every number the
text quotes is an assertion there. Helpers shared by the test files are in
`dowel/tests/common/mod.rs`.

The `// @listing` comments mark the regions the book prints. They are how the book's build
finds its listings, and they have no effect on the code.

## The fixtures

`dowel/fixtures/build.sh` rebuilds the objects and the oracle in a linux/amd64 Debian 12
container (`dowel/fixtures/Dockerfile`: GCC 12, Clang 14, binutils 2.40), working in
`/src`, so no path from the machine that ran it ends up in a file. It also links each
program in `dowel/fixtures/programs.txt` with GNU ld and records what ld's executable did
(`*.ld.exit`, `*.ld.stdout`), what readelf says about it (`*.ld.readelf`), and the contents
of its `.text`, `.rodata` and `.data` (`*.ld.*.hex`). The tests compare dowel with those
records. Rebuilding is only needed after changing a source in `fixtures/src`; the build is
deterministic, so an unchanged source gives the same bytes.

## License

Licensed under the MIT license (see `LICENSE`). The
license covers the code in this repository. The text of the book is not part of it.
