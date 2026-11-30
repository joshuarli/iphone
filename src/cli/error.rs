//! Usage errors: the command, the offending argument and the usage line.

use crate::cli::command::BIN;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub path: String,
    pub message: String,
    pub usage: String,
}

impl ParseError {
    pub fn new(path: String, usage: String, message: impl Into<String>) -> Self {
        Self {
            path,
            message: message.into(),
            usage,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "{}: {}", self.path, self.message)?;
        writeln!(formatter, "Usage: {}", self.usage)?;
        write!(formatter, "Try '{BIN} -h' for help.")
    }
}

impl std::error::Error for ParseError {}
