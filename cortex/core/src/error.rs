use std::fmt;
use std::io;

#[derive(Debug)]
pub enum CortexError {
	Io(io::Error),
	InvalidFormat(String),
	UnsupportedFormat(String),
	InvalidArg(String),
}

pub type Result<T> = std::result::Result<T, CortexError>;

impl fmt::Display for CortexError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Io(e) => write!(f, "io error: {e}"),
			Self::InvalidFormat(msg) => write!(f, "invalid format: {msg}"),
			Self::UnsupportedFormat(msg) => f.write_str(msg),
			Self::InvalidArg(msg) => write!(f, "invalid argument: {msg}"),
		}
	}
}

impl std::error::Error for CortexError {}

impl From<io::Error> for CortexError {
	fn from(e: io::Error) -> Self {
		Self::Io(e)
	}
}
