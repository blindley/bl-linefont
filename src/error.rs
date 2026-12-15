use std::fmt;

/// Everything that can go wrong while loading, converting, saving or validating a font.
#[derive(Debug)]
pub enum Error {
    /// Reading or writing a file failed.
    Io(std::io::Error),
    /// The TrueType data could not be parsed.
    Font(ttf_parser::FaceParsingError),
    /// A JSON file is not valid JSON, or has the wrong shape.
    Json(serde_json::Error),
    /// The input is well-formed but unusable: bad options, a font without the required
    /// tables, or a line-font file that fails validation. The message says why.
    Invalid(String),
}

impl Error {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Error::Invalid(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "i/o error: {e}"),
            Error::Font(e) => write!(f, "could not read font: {e}"),
            Error::Json(e) => write!(f, "invalid JSON: {e}"),
            Error::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Font(e) => Some(e),
            Error::Json(e) => Some(e),
            Error::Invalid(_) => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<ttf_parser::FaceParsingError> for Error {
    fn from(e: ttf_parser::FaceParsingError) -> Self {
        Error::Font(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
