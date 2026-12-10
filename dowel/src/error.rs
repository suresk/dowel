use std::fmt;
use std::io;

// @listing error
/// Everything that can go wrong in dowel.
#[derive(Debug)]
pub enum Error {
    /// Reading or writing a file failed.
    Io(io::Error),
    /// An input is not a well-formed ELF file. The message says what was
    /// found and where.
    Malformed(String),
    /// A well-formed input uses something dowel doesn't implement.
    Unsupported(String),
    /// The inputs can't be linked: an undefined or duplicate symbol, or a
    /// relocation whose value doesn't fit its field. One line per problem.
    Link(Vec<String>),
}

/// The result of anything in dowel that can fail.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Malformed(m) => write!(f, "malformed input: {m}"),
            Error::Unsupported(m) => write!(f, "unsupported: {m}"),
            Error::Link(problems) => write!(f, "{}", problems.join("\n")),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

impl Error {
    /// The same error, with the input file it came from in front of its
    /// message, as in "hello.o: section 7 ...".
    pub fn in_file(self, file: &str) -> Error {
        match self {
            Error::Malformed(m) => Error::Malformed(format!("{file}: {m}")),
            Error::Unsupported(m) => Error::Unsupported(format!("{file}: {m}")),
            other => other,
        }
    }
}
// @end
