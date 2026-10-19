//! `ParseError.ts`.

use crate::lexer::Loc;

/// A KaTeX error. `message` is KaTeX's `rawMessage`; `loc` is where in the
/// source it happened, when known. `internal` marks KaTeX's plain `Error`s
/// (failed assertions, unsupported symbols), which escape `throwOnError:
/// false`: the Electron app shows those as `.math-error` source.
#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub loc: Option<Loc>,
    pub internal: bool,
}

impl ParseError {
    pub fn new(message: impl Into<String>) -> Self {
        ParseError { message: message.into(), loc: None, internal: false }
    }

    pub fn at(message: impl Into<String>, loc: Option<Loc>) -> Self {
        ParseError { message: message.into(), loc, internal: false }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        ParseError { message: message.into(), loc: None, internal: true }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.internal { write!(f, "{}", self.message) } else { write!(f, "KaTeX parse error: {}", self.message) }
    }
}

impl std::error::Error for ParseError {}

pub type Result<T> = std::result::Result<T, ParseError>;
