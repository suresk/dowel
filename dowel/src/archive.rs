//! Static archives (`.a` files), as `ar` writes them: the members, and the
//! index of the symbols they define that a linker reads to decide which
//! members to load.

use crate::error::{Error, Result};
use crate::object::Object;
use crate::reader::slice;
use std::path::Path;

// @listing archive
/// The magic string an archive starts with.
pub const AR_MAGIC: &[u8] = b"!<arch>\n";
/// The size of a member header.
const HEADER_SIZE: usize = 60;

/// A static archive: its members, in order, and its symbol index.
pub struct Archive {
    /// The name the archive is reported under, such as "libmath.a".
    pub name: String,
    pub members: Vec<Member>,
    /// The symbol index: each global symbol a member defines, with the
    /// index in `members` of the member that defines it, in the index's
    /// order, which is the order of the members.
    pub index: Vec<(String, usize)>,
}

/// One file in an archive.
pub struct Member {
    pub name: String,
    /// Where the member's header is in the archive, which is how the
    /// symbol index refers to it.
    pub offset: usize,
    pub data: Vec<u8>,
}
// @end

// @listing header
/// A member header: the name in 16 bytes, then the date, owner, group and
/// mode, which a linker ignores, then the size in decimal and "`\n". Every
/// field is ASCII, padded with spaces.
struct Header<'a> {
    name: &'a str,
    size: usize,
}

fn parse_header(bytes: &[u8], at: usize) -> Result<Header<'_>> {
    let malformed = |what: &str| Error::Malformed(format!("{what} at offset {at}"));
    let header = bytes
        .get(at..at + HEADER_SIZE)
        .ok_or_else(|| malformed("truncated header"))?;
    if &header[58..60] != b"`\n" {
        return Err(malformed("no member header"));
    }
    let text = |range: std::ops::Range<usize>| {
        std::str::from_utf8(&header[range])
            .map(str::trim_end)
            .map_err(|_| malformed("bad header"))
    };
    let size = text(48..58)?.parse().map_err(|_| malformed("bad member size"))?;
    Ok(Header { name: text(0..16)?, size })
}
// @end

impl Archive {
    // @listing parse
    /// Parses the archive in `bytes`. `name` is used in error messages.
    pub fn parse(name: &str, bytes: &[u8]) -> Result<Archive> {
        Archive::parse_members(name, bytes).map_err(|e| e.in_file(name))
    }

    fn parse_members(name: &str, bytes: &[u8]) -> Result<Archive> {
        if !bytes.starts_with(AR_MAGIC) {
            let thin = bytes.starts_with(b"!<thin>\n");
            let what = if thin { "a thin archive" } else { "not an archive" };
            return Err(Error::Unsupported(what.into()));
        }
        let mut archive =
            Archive { name: name.into(), members: Vec::new(), index: Vec::new() };
        let mut symbols: &[u8] = &[];
        let mut long_names: &[u8] = &[];
        let mut at = AR_MAGIC.len();
        while at < bytes.len() {
            let header = parse_header(bytes, at)?;
            let data = slice(bytes, (at + HEADER_SIZE) as u64, header.size as u64)
                .ok_or_else(|| {
                    Error::Malformed(format!("member at {at} runs past the end"))
                })?;
            match header.name {
                "/" => symbols = data,
                "/SYM64/" => {
                    return Err(Error::Unsupported("a 64-bit symbol index".into()));
                }
                "//" => long_names = data,
                short => {
                    let name = member_name(short, long_names)?;
                    archive.members.push(Member {
                        name,
                        offset: at,
                        data: data.to_vec(),
                    });
                }
            }
            // Each member starts at an even offset.
            at += HEADER_SIZE + header.size + header.size % 2;
        }
        archive.index = archive.parse_index(symbols)?;
        Ok(archive)
    }
    // @end

    // @listing index
    /// Reads the symbol index: a count, that many offsets of member
    /// headers, and that many names, each ending in a 0 byte. Unlike
    /// everything else in an ELF link, the numbers are big-endian.
    fn parse_index(&self, symbols: &[u8]) -> Result<Vec<(String, usize)>> {
        if symbols.is_empty() {
            return Ok(Vec::new());
        }
        let malformed = || Error::Malformed("truncated symbol index".into());
        let word = |i: usize| -> Result<usize> {
            let bytes = symbols.get(4 * i..4 * i + 4).ok_or_else(malformed)?;
            Ok(u32::from_be_bytes(bytes.try_into().expect("4 bytes")) as usize)
        };
        let count = word(0)?;
        let mut names =
            symbols.get(4 + 4 * count..).ok_or_else(malformed)?.split(|&b| b == 0);
        let mut index = Vec::new();
        for i in 0..count {
            let offset = word(1 + i)?;
            let member = self.members.iter().position(|m| m.offset == offset);
            let member = member.ok_or_else(|| {
                Error::Malformed(format!(
                    "the index names a member at {offset}, but none is"
                ))
            })?;
            let name = names.next().ok_or_else(malformed)?;
            index.push((String::from_utf8_lossy(name).into_owned(), member));
        }
        Ok(index)
    }
    // @end

    // @listing read
    /// Reads and parses the archive at `path`.
    pub fn read(path: &Path) -> Result<Archive> {
        let name = path.to_string_lossy();
        Archive::parse(&name, &std::fs::read(path)?)
    }

    /// Parses member `member` as an object file. It is named as GNU ld
    /// names it in messages: "libmath.a(cube.o)".
    pub fn object(&self, member: usize) -> Result<Object> {
        let m = &self.members[member];
        Object::parse(&format!("{}({})", self.name, m.name), m.data.clone())
    }
    // @end
}

// @listing member-name
/// The name of a member from its header's name field: GNU `ar` ends a name
/// with "/", and writes a name too long for the field in the long names
/// member, "//", as "/" and the offset there. Each long name ends with
/// "/\n".
fn member_name(field: &str, long_names: &[u8]) -> Result<String> {
    let Some(offset) = field.strip_prefix('/') else {
        return Ok(field.strip_suffix('/').unwrap_or(field).to_string());
    };
    let bad = || Error::Malformed(format!("bad long name {field}"));
    let offset: usize = offset.parse().map_err(|_| bad())?;
    let rest = long_names.get(offset..).ok_or_else(bad)?;
    let end = rest.windows(2).position(|w| w == b"/\n").ok_or_else(bad)?;
    Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
}
// @end

// @listing member-of
/// The member's own name from a name such as "libmath.a(cube.o)", which
/// GNU ld uses for an `STT_FILE` symbol: "cube.o". Any other name is
/// returned as it is.
pub fn member_of(name: &str) -> &str {
    match name.strip_suffix(')').and_then(|n| n.rsplit_once('(')) {
        Some((_, member)) => member,
        None => name,
    }
}
// @end
