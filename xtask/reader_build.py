#!/usr/bin/env python3
"""The builder's check: does the code the book has printed by the end of
chapter N build, and do chapters 1..N's tests pass, with nothing from a
later chapter?

    python3 xtask/reader_build.py 7          # one chapter
    python3 xtask/reader_build.py 1-25       # a range, stopping at the first failure

For chapter N it writes target/reader/chNN/, a copy of the dowel crate as a
reader who has typed in chapters 1..N has it, and runs `cargo test` there
on tests/book_ch01.rs .. book_chNN.rs. The copy keeps, from each source file:

  - every `// @listing` region that a chapter <= N prints (`code: file#name`
    in book/NN-*.md); a region no chapter prints belongs to the chapter of
    its test file (tests/book_chNN.rs), or else to the latest chapter it
    names in a "Chapter K" comment, or else to chapter 1;
  - inside the regions it keeps, each `// @hide` block whose chapter is <= N:
    the latest "Chapter K" the block names, or else the chapter the block's
    "(Chapter K)" tag line gives. A block that names no chapter is an error
    of the source, reported as one;
  - code outside any region (imports, `impl` lines around listings, glue the
    book doesn't print): the latest "Chapter K" it names, or else the
    earliest chapter of the regions on either side of it.

`src/lib.rs` is the repository's, less the modules with nothing in them yet.
A `use` of a name that doesn't exist yet is dropped (the reader writes the
imports as they need them), by asking the compiler which ones fail.

What passing proves: the printed code of chapters 1..N, plus the repository's
unprinted glue, builds with no code from a later chapter, and the tests of
chapters 1..N pass on it. What it doesn't: that the prose tells the reader
to write each hidden line in its chapter (a block is placed by its "Chapter
K" comment, not by the prose), or that the reader can write the unprinted
glue without the repository.
"""

import os
import re
import shutil
import subprocess
import sys

CODE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CRATE = os.path.join(CODE, "dowel")
BOOK = os.path.join(os.path.dirname(CODE), "book")
OUT = os.environ.get("READER_OUT", os.path.join(CODE, "target", "reader"))

LISTING = re.compile(r"^\s*// @listing ([\w-]+)\s*$")
END = re.compile(r"^\s*// @end\s*$")
HIDE = re.compile(r"^\s*// @hide\s*$")
SHOW = re.compile(r"^\s*// @show\s*$")
MARKER = re.compile(r"^\s*// @(listing|end|hide|show|unprinted)\b")
CHAPTER = re.compile(r"\bChapters? (\d+)(?: and (\d+))?")


def printed_chapters():
    """Each `file#name` a chapter prints, with the first chapter to print it."""
    first = {}
    for name in sorted(os.listdir(BOOK)):
        m = re.match(r"(\d\d)-.*\.md$", name)
        if not m:
            continue
        with open(os.path.join(BOOK, name)) as f:
            for ref in re.findall(r"^code:\s*dowel/(\S+)", f.read(), re.M):
                first.setdefault(ref, int(m.group(1)))
    return first


def norm(line):
    """A line of code without its comment, its indentation or doubled spaces."""
    line = re.sub(r"\s//.*$", "", line).strip()
    return re.sub(r"\s+", " ", line).rstrip(",;")


def prose_code():
    """For each chapter, the lines of code its prose shows outside the
    `code:` listings: fenced blocks and `inline code` spans."""
    shown = {}
    for name in sorted(os.listdir(BOOK)):
        m = re.match(r"(\d\d)-.*\.md$", name)
        if not m:
            continue
        text = open(os.path.join(BOOK, name)).read()
        PROSE[int(m.group(1))] = text
        lines = set()
        at = AT.setdefault(int(m.group(1)), {})
        for block in re.finditer(r"^```\w*\n(.*?)^```", text, re.M | re.S):
            offset = block.start(1)
            for l in block.group(1).split("\n"):
                at.setdefault(norm(l), offset)
                lines.add(norm(l))
                offset += len(l) + 1
        spans = re.sub(r"^```\w*\n.*?^```", "", text, flags=re.M | re.S)
        lines |= {norm(c) for c in re.findall(r"`([^`\n]+)`", spans)}
        shown[int(m.group(1))] = {l for l in lines if l}
    return shown


def distinctive(line):
    """Whether a line says enough to be looked for in the prose."""
    words = set(re.findall(r"[A-Za-z_]\w{2,}", norm(line))) - KEYWORDS
    return bool(words)


# Hidden lines the prose describes in words rather than shows as code, with
# the chapter that describes them: (file, the line's start) -> chapter.
IN_WORDS = {
    # Chapter 15 shows this, but Chapter 12's data_unaligned needs it.
    ("tests/book_ch06.rs", "if s.flags & SHF_WRITE != 0 {"): 12,
    ("src/layout.rs", "made: HashMap::new()"): 22,
    ("src/link.rs", "gc_sections: false"): 18,
    ("src/link.rs", "print_gc_sections: false"): 18,
    ("src/link.rs", "undefined: Vec::new()"): 18,
    ("src/link.rs", "shared: Vec::new()"): 22,
    ("src/link.rs", "interpreter: None"): 22,
    ("src/load.rs", "Input::Shared(library) => self.add_shared(library)"): 22,
    ("src/main.rs", "static_only: false"): 22,
    ("src/main.rs", "let shared = magic.starts_with"): 22,
    ("src/main.rs", "let bytes = std::fs::read(path).unwrap_or_default()"): 22,
    ("src/main.rs", "|| shared"): 22,
    ("src/resolve.rs", "libraries: Vec::new()"): 22,
    ("src/resolve.rs", "regular: 0"): 22,
    ("tests/common/mod.rs", 'list + &std::fs::read_to_string(fixture("programs_apart'): 15,
    ("tests/common/mod.rs", 'let list = list + &std::fs::read_to_string(fixture("programs_pie'): 21,
    ("tests/common/mod.rs", '"-static" | "--no-dynamic-linker" | "-ztext" => {}'): 21,
}


# Hidden lines that a later chapter changes: before it, the reader has the
# form an earlier chapter's prose shows. (file, the line's start) ->
# [(chapter, the line as of that chapter, or None for the line as it is)],
# earliest first.
EARLIER = {
    ("src/link.rs", "Some(got_plt.or(self.layout.output_section(\".got\"))?.addr)"): [
        (9, '                Some(self.layout.output_section(".got")?.addr)'),
        (12, None),
    ],
    ("src/resolve.rs", "(Linker(_) | Shared(_), _) | (_, Linker(_) | Shared(_))"): [
        (9, '        (Linker(_), _) | (_, Linker(_)) => unreachable!("defined after resolution"),'),
        (22, None),
    ],
    ("src/layout.rs", "let merged = Merged::new(objects, &symbols.discarded)"): [
        (11, "        let merged = Merged::new(objects);"),
        (18, None),
    ],
    ("src/got.rs", "relaxed || mov && is_undefined_weak(symbols, target) && !pie"): [
        (17, "                        relaxed || mov && is_undefined_weak(symbols, target);"),
        (21, None),
    ],
    # Chapter 22 adds Definition::Shared; Chapter 23 gives it an address and
    # a .symtab entry.
    ("src/link.rs", "Definition::Shared(_) => self.shared_address(g)"): [
        (22, "            Definition::Shared(_) => None,"),
        (23, None),
    ],
    ("src/symtab.rs", "Definition::Shared(_) => return self.shared_symtab_entry"): [
        (22, "            Definition::Shared(_) => return None,"),
        (23, None),
    ],
    # Chapter 22 adds the field; Chapter 23 computes it.
    ("src/link.rs", "imports,"): [
        (22, "            imports: Imports::default(),"),
        (23, None),
    ],
    ("src/link.rs", "if options.pie || dynamic {"): [(21, "        if options.pie {"), (23, None)],
    ("src/link.rs", "let got = Got::scan(objects, &symbols, options.pie)"): [
        (9, "        let got = Got::scan(objects, &symbols);"),
        (21, None),
    ],
    ("src/link.rs", "section.entsize = if options.pie || dynamic"): [
        (21, "        section.entsize = if options.pie { 8 } else { 0 };"),
        (23, None),
    ],
}


def earlier_forms(rel, line):
    for (f, start), forms in EARLIER.items():
        if f == rel and line.strip().startswith(start):
            return forms
    return None


def as_of(rel, x, line, n):
    """Line `x` of `rel` as the reader has it in chapter `n`."""
    forms = earlier_forms(rel, line)
    if not forms:
        return line
    text = [t for c, t in forms if c <= n][-1]
    return line if text is None else text


def in_words(rel, line):
    for (f, start), c in IN_WORDS.items():
        if f == rel and line.strip().startswith(start):
            return c
    return None


KEYWORDS = {
    "continue", "break", "return", "else", "None", "Some", "true", "false",
    "self", "Self", "let", "mut", "match", "for", "while", "loop", "unreachable",
}


PROSE = {}
AT = {}  # chapter -> line of code its prose shows -> where, as an offset
POS = {}  # file -> where in its chapter's prose each line arrives


SUBS = {}
COUNTS = {}


def all_counts():
    """How many times each line (normalized) occurs in the crate."""
    if not COUNTS:
        for path in sources():
            for l in open(path).read().split("\n"):
                COUNTS[norm(l)] = COUNTS.get(norm(l), 0) + 1
    return COUNTS


def drafted(body, printed):
    """An earlier chapter's version of the function a region defines, when
    the prose of a chapter before the one that prints the region shows the
    whole function: (chapter, its lines), or None."""
    for l in body:
        m = re.match(r"\s*(?:pub(?:\([^)]*\))? )?fn (\w+)", l)
        if m:
            break
    else:
        return None
    if m.group(1) == "main":
        return None  # xtask's is in the prose too
    for c in sorted(PROSE):
        if c >= printed:
            return None
        text = PROSE[c].split("\n## Challenges")[0]
        for block in re.findall(r"^```rust\n(.*?)^```", text, re.M | re.S):
            if re.search(r"^(?:pub(?:\([^)]*\))? )?fn " + m.group(1) + r"\b", block, re.M):
                return c, block.rstrip("\n").split("\n")
    return None


def mentioned(body):
    """The first chapter whose prose names, in `code`, the first item an
    unprinted region defines (a region the reader copies)."""
    for l in body:
        m = re.match(r"\s*(?:pub(?:\([^)]*\))? )?(?:fn|const|struct|enum) (\w+)", l)
        if m:
            for c in sorted(PROSE):
                if re.search(r"`[^`\n]*\b" + m.group(1) + r"\b[^`\n]*`", PROSE[c]):
                    return c
            return None
    return None


def latest_chapter(lines):
    found = [int(n) for l in lines for m in CHAPTER.finditer(l) for n in m.groups() if n]
    return max(found) if found else None


def sources():
    files = []
    for top in ("src", "tests"):
        for root, _, names in os.walk(os.path.join(CRATE, top)):
            files += [os.path.join(root, n) for n in names if n.endswith(".rs")]
    return sorted(files)


def plan(path, first, shown):
    """The lines of `path`, each with the chapter it arrives in (None for a
    marker line), and the problems found."""
    rel = os.path.relpath(path, CRATE)
    lines = open(path).read().split("\n")
    test_chapter = None
    m = re.match(r"tests/book_ch(\d\d)\.rs$", rel)
    if m:
        test_chapter = int(m.group(1))
    problems = []
    # Regions: (start, end) line indices of `// @listing` .. `// @end`.
    regions, i = [], 0
    while i < len(lines):
        m = LISTING.match(lines[i])
        if m:
            j = i + 1
            while not END.match(lines[j]):
                j += 1
            ref = f"{rel}#{m.group(1)}"
            body = lines[i + 1 : j]
            if ref in first:
                ch = first[ref]
            elif test_chapter:
                ch = test_chapter
            else:
                ch = mentioned(body) or 1
            earlier_version = drafted(body, ch)
            if earlier_version:
                drafted_in, text = earlier_version
                SUBS[(rel, i)] = (drafted_in, ch, j, text)
                problems.append(f"{ref}: chapter {drafted_in}'s prose has an earlier "
                                f"version, used until chapter {ch}")
                ch = drafted_in
            regions.append((i, j, ch, ref))
            i = j
        i += 1
    chapter = [None] * len(lines)
    # Outside the regions.
    bounds = [(-1, -1, None, None)] + regions + [(len(lines), len(lines), None, None)]
    for (_, prev_end, prev_ch, _), (next_start, _, next_ch, _) in zip(bounds, bounds[1:]):
        seg = range(prev_end + 1, next_start)
        text = [lines[k] for k in seg]
        named = latest_chapter(text)
        around = [c for c in (prev_ch, next_ch) if c is not None]
        base = test_chapter or (min(around) if around else 1)
        ch = base
        for k in seg:
            chapter[k] = ch
    # A function outside the regions arrives in the first chapter whose
    # prose names it (the prose describes it, and the reader writes or
    # copies it), if that is after the code around it.
    covered, glue_at = set(), {}
    for start, end, _, _ in regions:
        covered.update(range(start, end + 1))
    x = 0
    while x < len(lines):
        m = re.match(r"(\s*)(?:pub(?:\([^)]*\))? )?fn (\w+)", lines[x])
        if not m or x in covered or test_chapter:
            x += 1
            continue
        top = x
        while top > 0 and re.match(r"\s*(///|#\[)", lines[top - 1]) and top - 1 not in covered:
            top -= 1
        depth, y, opened = 0, x, False
        while y < len(lines):
            code = lines[y].split("//")[0]
            depth += code.count("{") - code.count("}")
            opened |= "{" in code
            if opened and depth <= 0:
                break
            y += 1
        if y >= len(lines) or any(k in covered for k in range(top, y + 1)):
            x += 1
            continue
        named, where = None, 0
        for c in sorted(PROSE):
            hit = re.search(r"`[^`\n]*\b" + m.group(2) + r"\b[^`\n]*`", PROSE[c]) or re.search(
                r"\bfn " + m.group(2) + r"\b", PROSE[c]
            )
            if hit:
                named, where = c, hit.start()
                break
        if named and named > (chapter[x] or 1):
            for k in range(top, y + 1):
                chapter[k] = named
                glue_at[k] = where
        x = y + 1
    # Inside them, and the hidden blocks anywhere.
    for start, end, ch, ref in regions:
        for k in range(start + 1, end):
            chapter[k] = ch
    hidden, found_all = {}, set()
    counts = all_counts()
    k = 0
    while k < len(lines):
        if not HIDE.match(lines[k]):
            k += 1
            continue
        j = k + 1
        while not SHOW.match(lines[j]):
            j += 1
        base = chapter[k] or 1
        where = f"{rel}:{k + 1}"
        named = latest_chapter(lines[k + 1 : j])
        found = {}
        for x in range(k + 1, j):
            if not distinctive(lines[x]):
                continue
            seen = [c for c in sorted(shown) if c >= base and norm(lines[x]) in shown[c]]
            forms = earlier_forms(rel, lines[x])
            if forms:
                found[x] = forms[0][0]
            elif in_words(rel, lines[x]):
                found[x] = in_words(rel, lines[x])
            elif seen:
                found[x] = seen[0]
            else:
                problems.append(f"{rel}:{x + 1}: hidden line no chapter's prose shows: "
                                f"{lines[x].strip()[:60]}")
        if named and found and max(found.values()) != named and named > base:
            problems.append(f"{where}: hidden block says Chapter {named}; "
                            f"the prose shows it in {sorted(set(found.values()))}")
        fallback = named if named and named >= base else None
        if not found and fallback is None:
            problems.append(f"{where}: hidden block the prose doesn't show and that "
                            f"names no chapter; taken as chapter {base}")
        # A line that closes a bracket a line of the block opened arrives
        # with that line.
        opener, inside, stack = {}, {}, []
        for x in range(k + 1, j):
            if stack:
                inside[x] = stack[-1]
            code = re.sub(r'"(\\.|[^"\\])*"', '""', lines[x].split("//")[0])
            code = re.sub(r"'(\\.|[^'\\])'", "''", code)
            for c in code:
                if c in "([{":
                    stack.append(x)
                elif c in ")]}" and stack:
                    o = stack.pop()
                    if o != x and code.strip()[:1] in ")]}":
                        opener.setdefault(x, o)
        # The line each statement starts on: a line that continues the one
        # before it (`&& more`, `.method()`, a `{` alone) is part of it.
        stmt = {}
        for x in range(k + 1, j):
            prev = lines[x - 1].split("//")[0].rstrip()
            this = lines[x].split("//")[0].strip()
            goes_on = this.startswith((".", "as ", "&&", "||", "?", "+ ", "- ", "| "))
            goes_on |= this == "{" or prev.endswith(("=", "(", "&&", "||", "+"))
            stmt[x] = stmt[x - 1] if x - 1 > k and prev.strip() and goes_on else x
        for x in range(k + 1, j):
            start = stmt[x]
            if x in found and (start == x or found[x] >= chapter[start]):
                chapter[x] = found[x]
            elif start != x:
                chapter[x] = chapter[start]
            elif x in opener and chapter[opener[x]] is not None and opener[x] > k:
                chapter[x] = chapter[opener[x]]
            elif x in inside and chapter[inside[x]] is not None:
                chapter[x] = chapter[inside[x]]
            else:
                after = [found[y] for y in range(x + 1, j) if y in found]
                before = [found[y] for y in range(k + 1, x) if y in found]
                chapter[x] = (after or before or [fallback or base])[0]
            # A line said elsewhere in the file too may have been found in
            # the prose about the other place: it is no earlier than its block.
            if counts[norm(lines[x])] > 1 and x in inside and chapter[inside[x]]:
                chapter[x] = max(chapter[x], chapter[inside[x]])
        for x in range(k + 1, j):
            hidden[x] = base
        found_all |= set(found)
        # Imports: the names that exist yet are kept (see `build`).
        if re.match(r"\s*(pub )?use ", lines[k + 1]):
            for x in range(k + 1, j):
                chapter[x] = base
        chapter[k] = chapter[j] = None
        k = j + 1
    # A field in a struct expression arrives with the field: `merged,`.
    declared = {}
    for x, l in enumerate(lines):
        m = re.match(r"\s*pub(?:\([^)]*\))? (\w+): ", l)
        if m and chapter[x] is not None:
            declared[m.group(1)] = min(declared.get(m.group(1), 99), chapter[x])
    for x, base in hidden.items():
        m = re.match(r"\s*(\w+),\s*$", lines[x])
        if not m and x not in found_all:
            m = re.match(r"\s*(\w+): [^:].*,\s*$", lines[x])
        if m and m.group(1) in declared and not re.match(r"\s*pub", lines[x]):
            chapter[x] = max(declared[m.group(1)], base)

    # A closing line of glue (the `}` of an `impl` around listings) arrives
    # with the line that opened it.
    in_region = set()
    for start, end, _, _ in regions:
        in_region.update(range(start, end + 1))
    stack, closes = [], {}
    for x, l in enumerate(lines):
        code = re.sub(r'"(\\.|[^"\\])*"', '""', l.split("//")[0])
        code = re.sub(r"'(\\.|[^'\\])'", "''", code)
        for c in code:
            if c in "([{":
                stack.append(x)
            elif c in ")]}" and stack:
                o = stack.pop()
                if (x not in in_region and code.strip()[:1] in ")]}" and o != x
                        and chapter[o] is not None and chapter[x] is not None):
                    chapter[x] = chapter[o]
                    closes[x] = o
    # Where in its chapter's prose each line arrives, for --steps.
    pos = [0] * len(lines)
    for start, end, ch, ref in regions:
        at = PROSE.get(ch, "").find(f"code: dowel/{ref}")
        for x in range(start, end + 1):
            pos[x] = max(at, 0)
    for x, g in glue_at.items():
        pos[x] = g
    for x in hidden:
        c = chapter[x]
        pos[x] = AT.get(c, {}).get(norm(lines[x]), -1)
    for x in hidden:  # a line the prose doesn't show: with its neighbors
        if pos[x] == -1:
            near = [pos[y] for y in range(x - 3, x + 4)
                    if y in hidden and chapter[y] == chapter[x] and pos[y] >= 0]
            pos[x] = min(near) if near else len(PROSE.get(chapter[x] or 0, ""))
    for x, o in sorted(closes.items()):  # glue's `}` comes with its `{`
        pos[x] = max(pos[x], pos[o])
    POS[rel] = pos
    return rel, lines, chapter, problems


def materialize(n, first, shown, upto=None):
    """Writes chapter `n`'s crate; with `upto`, only what chapter `n`'s
    prose has given by that offset in it."""
    dest = os.path.join(OUT, f"ch{n:02}")
    if os.path.exists(dest):
        for name in ("src", "tests"):
            shutil.rmtree(os.path.join(dest, name), ignore_errors=True)
    os.makedirs(dest, exist_ok=True)
    problems, kept_modules = [], set()
    for path in sources():
        rel, lines, chapter, found = plan(path, first, shown)
        problems += found
        if rel == "src/lib.rs":
            continue
        m = re.match(r"tests/book_ch(\d\d)\.rs$", rel)
        if rel.startswith("tests/") and not rel.startswith("tests/common") and not (
            m and int(m.group(1)) <= n
        ):
            continue
        replaced = {}
        for (f, start), (drafted_in, printed, end, text) in SUBS.items():
            if f == rel and drafted_in <= n < printed:
                replaced[start] = (end, text)
        out, x = [], 0
        while x < len(lines):
            if x in replaced:
                end, text = replaced[x]
                out += text
                x = end + 1
                continue
            l, c = lines[x], chapter[x]
            early = upto is None or c != n or POS[rel][x] <= upto
            if not MARKER.match(l) and c is not None and c <= n and early:
                out.append(as_of(rel, x, l, n))
            x += 1
        has_code = any(
            c is not None and c <= n and l.strip() and not l.strip().startswith(("//", "use "))
            for l, c in zip(lines, chapter)
        )
        if rel == "src/main.rs" and not has_code:
            continue
        if rel.startswith("src/") and any(
            c is not None and c <= n and l.strip() and not l.strip().startswith(("//", "use "))
            for l, c in zip(lines, chapter)
        ):
            kept_modules.add(os.path.basename(rel)[:-3])
        target = os.path.join(dest, rel)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(target, "w") as f:
            f.write("\n".join(out))
    lib = []
    for l in open(os.path.join(CRATE, "src", "lib.rs")).read().split("\n"):
        m = re.match(r"(pub )?mod (\w+);", l)
        if m and m.group(2) not in kept_modules:
            continue
        lib.append(l)
    lib = "\n".join(lib)
    # `pub use x::{..}` for a module that isn't there yet.
    lib = re.sub(
        r"pub use (\w+)::(\{[^}]*\}|\w+);\n",
        lambda m: m.group(0) if m.group(1) in kept_modules else "",
        lib,
    )
    with open(os.path.join(dest, "src", "lib.rs"), "w") as f:
        f.write(lib)
    with open(os.path.join(dest, "Cargo.toml"), "w") as f:
        f.write('[package]\nname = "dowel"\nversion = "0.1.0"\nedition = "2024"\n\n[workspace]\n')
    link = os.path.join(dest, "fixtures")
    if not os.path.exists(link):
        os.symlink(os.path.join(CRATE, "fixtures"), link)
    return dest, problems


UNRESOLVED = re.compile(
    r"error\[E0432\]: unresolved imports? .*\n\s*--> ([^:]+):(\d+):(\d+)"
)


def drop_name(path, line, col):
    """Removes the imported name at `line`:`col` from its `use`."""
    lines = open(path).read().split("\n")
    l = lines[line - 1]
    m = re.match(r"[\w:]+", l[col - 1 :])
    if not m:
        return False
    word = m.group(0).split("::")[-1]
    start = col - 1
    stop = start + len(m.group(0))
    rest = l[stop:]
    rest = re.sub(r"^\s*,\s*", "", rest) if re.match(r"^\s*,", rest) else rest
    new = l[:start] + rest
    if new.strip() in ("use", "pub use") or re.match(r"^\s*(pub )?use\s*;", new) or re.match(
        r"^\s*(pub )?use [\w:]+::\s*;", new
    ):
        new = ""
    lines[line - 1] = new
    with open(path, "w") as f:
        f.write("\n".join(lines))
    return word


def cargo(dest, args, env=None):
    e = dict(os.environ)
    e["CARGO_TARGET_DIR"] = os.path.join(OUT, "target")
    e.update(env or {})
    return subprocess.run(
        ["cargo", *args], cwd=dest, env=e, capture_output=True, text=True
    )


def build(dest, n, check=False):
    tests = [f"--test=book_ch{k:02}" for k in range(1, n + 1)
             if os.path.exists(os.path.join(dest, "tests", f"book_ch{k:02}.rs"))]
    for _ in range(200):
        if check:  # the library and the command only
            r = cargo(dest, ["check", "--quiet", "--lib", "--bins"])
        else:
            r = cargo(dest, ["build", "--quiet", "--lib", "--bins", *tests])
        out = r.stderr
        fixed = False
        for path, line, col in UNRESOLVED.findall(out):
            if drop_name(os.path.join(dest, path), int(line), int(col)):
                fixed = True
                break
        if r.returncode == 0:
            return True, tests, ""
        if not fixed:
            # A `use` of a name with no definition yet, which E0432 calls
            # "no `x` in `y`" too.
            m = re.search(r"error\[E0432\]: unresolved import[^\n]*\n\s*--> ([^:]+):(\d+):(\d+)", out)
            if m and drop_name(os.path.join(dest, m.group(1)), int(m.group(2)), int(m.group(3))):
                continue
            errors = [b for b in out.split("\n\n") if b.startswith("error")]
            return False, tests, "\n\n".join(errors[:12])
    return False, tests, "gave up dropping imports"


def show(rel):
    """Prints `rel` with the chapter of each line: --show src/layout.rs."""
    first, shown = printed_chapters(), prose_code()
    _, lines, chapter, problems = plan(os.path.join(CRATE, rel), first, shown)
    for i, (l, c) in enumerate(zip(lines, chapter)):
        print(f"{i + 1:5} {'' if c is None else c:>3} {l}")
    for p in problems:
        print("problem:", p)


def steps(spec):
    """--steps 22: builds chapter 22's library and command after each
    listing of `src/` the chapter prints, in the order it prints them, and
    says after which ones it doesn't compile."""
    lo, _, hi = spec.partition("-")
    first, shown = printed_chapters(), prose_code()
    for n in range(int(lo), int(hi or lo) + 1):
        text = PROSE[n]
        marks = [(m.start(), m.group(1)) for m in
                 re.finditer(r"^code:\s*dowel/(src/\S+)", text, re.M)]
        marks = [(at, ref) for at, ref in marks if first.get(ref) == n]
        broken = []
        for at, ref in marks + [(len(text), "(end of chapter)")]:
            dest, _ = materialize(n, first, shown, upto=at + 1)
            ok, _, errors = build(dest, n, check=True)
            if not ok:
                first_error = next((l for l in errors.split("\n") if l.startswith("error")), "")
                broken.append(f"{ref}: {first_error[:90]}")
        print(f"chapter {n}: {len(marks)} listings of src/, "
              f"{len(broken)} points where it doesn't compile")
        for b in broken:
            print("   ", b)


def main():
    if sys.argv[1:2] == ["--show"]:
        return show(sys.argv[2])
    if sys.argv[1:2] == ["--steps"]:
        return steps(sys.argv[2])
    spec = sys.argv[1] if len(sys.argv) > 1 else "1-25"
    lo, _, hi = spec.partition("-")
    chapters = range(int(lo), int(hi or lo) + 1)
    first = printed_chapters()
    shown = prose_code()
    ok = True
    for n in chapters:
        dest, problems = materialize(n, first, shown)
        if n == chapters[0]:
            for p in sorted(set(problems)):
                print("problem:", p)
        built, tests, errors = build(dest, n)
        if not built:
            print(f"chapter {n}: does not build\n{errors}")
            ok = False
            break
        r = cargo(dest, ["test", "--no-fail-fast", *tests], {"DOWEL_RUN": os.environ.get("DOWEL_RUN", "off")})
        passed = sum(int(x) for x in re.findall(r"(\d+) passed", r.stdout))
        if r.returncode != 0:
            failed = re.findall(r"^    (\S+)$", r.stdout, re.M)
            panics = re.findall(r"^thread .*panicked at .*\n(?:.*\n){0,6}", r.stdout, re.M)
            print(f"chapter {n}: builds; tests fail: {failed}")
            for p in panics[:6]:
                print(p)
            if not failed:
                print(r.stderr[-3000:])
            ok = False
            break
        print(f"chapter {n}: builds; {passed} tests pass")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
