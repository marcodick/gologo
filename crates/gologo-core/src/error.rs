//! One error type shared by the lexer, parser and interpreter.

use std::fmt;

/// A syntax or runtime error, with the (1-based) source line it belongs to.
/// `line == 0` means "no particular line".
#[derive(Clone, Debug, PartialEq)]
pub struct LogoError {
    pub line: usize,
    pub message: String,
}

impl LogoError {
    pub fn new(message: impl Into<String>, line: usize) -> Self {
        LogoError {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for LogoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}", self.line, self.message)
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl std::error::Error for LogoError {}

pub type Result<T> = std::result::Result<T, LogoError>;
