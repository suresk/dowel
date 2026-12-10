//! Chapter 25: glibc's `libc.so` is not a library but a linker script, a
//! line of GNU ld's command language that names the files to use instead:
//!
//! ```text
//! GROUP ( /lib/x86_64-linux-gnu/libc.so.6 /usr/lib/x86_64-linux-gnu/libc_nonshared.a
//!         AS_NEEDED ( /lib64/ld-linux-x86-64.so.2 ) )
//! ```
//!
//! dowel reads only that much of the language: `GROUP`, `INPUT` and
//! `AS_NEEDED`, and comments.

// @listing script
/// A file a linker script names, and whether it is needed only if it
/// defines something that nothing before it did (`AS_NEEDED`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptInput {
    pub path: String,
    pub as_needed: bool,
}

/// The files that the `GROUP` or `INPUT` commands of linker script `text`
/// name, in order, or `None` if it has anything else but `OUTPUT_FORMAT`.
pub fn script_inputs(text: &str) -> Option<Vec<ScriptInput>> {
    let mut words = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        words.extend(tokens(&rest[..start]));
        rest = &rest[start + rest[start..].find("*/")? + 2..];
    }
    words.extend(tokens(rest));
    let mut inputs = Vec::new();
    let mut words = words.into_iter().peekable();
    let mut depth = 0;
    let mut as_needed_at = None;
    while let Some(word) = words.next() {
        match word {
            "GROUP" | "INPUT" | "OUTPUT_FORMAT" | "AS_NEEDED" => {
                if words.next() != Some("(") {
                    return None;
                }
                depth += 1;
                if word == "AS_NEEDED" {
                    as_needed_at = Some(depth);
                }
                if word == "OUTPUT_FORMAT" {
                    words.next()?; // the format's name
                }
            }
            ")" => {
                if as_needed_at == Some(depth) {
                    as_needed_at = None;
                }
                depth -= 1;
            }
            path if depth > 0 => inputs.push(ScriptInput {
                path: path.to_string(),
                as_needed: as_needed_at.is_some(),
            }),
            _ => return None,
        }
    }
    (depth == 0).then_some(inputs)
}

/// The words and parentheses of `text`.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let mut word = word;
        while !word.is_empty() {
            let cut = word.find(['(', ')']).unwrap_or(word.len());
            if cut == 0 {
                out.push(&word[..1]);
                word = &word[1..];
            } else {
                out.push(&word[..cut]);
                word = &word[cut..];
            }
        }
    }
    out
}
// @end
