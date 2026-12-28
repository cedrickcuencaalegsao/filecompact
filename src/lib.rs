//! Lossless file compression. Currently supports PNG.

use std::fmt;

pub struct Options {
    pub max_input_bytes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_input_bytes: 20 * 1024 * 1024,
        }
    }
}

pub struct Output {
    pub data: Vec<u8>,
    pub changed: bool,
}

#[derive(Debug)]
pub enum Error {
    UnsupportedFormat,
    TooLarge,
    Png(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => f.write_str("unsupported file format"),
            Self::TooLarge => f.write_str("input is too large"),
            Self::Png(e) => write!(f, "PNG error: {e}"),
        }
    }
}

impl std::error::Error for Error {}

pub fn compress(input: &[u8], options: &Options) -> Result<Output, Error> {
    if input.len() > options.max_input_bytes {
        return Err(Error::TooLarge);
    }
    if !input.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(Error::UnsupportedFormat);
    }

    let optimized = oxipng::optimize_from_memory(input, &oxipng::Options::default())
        .map_err(|e| Error::Png(e.to_string()))?;

    let changed = optimized.len() < input.len();
    let data = if changed { optimized } else { input.to_vec() };
    Ok(Output { data, changed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_format() {
        let result = compress(b"hello", &Options::default());
        assert!(matches!(result, Err(Error::UnsupportedFormat)));
    }

    #[test]
    fn rejects_large_input() {
        let options = Options { max_input_bytes: 1 };
        let result = compress(b"hello", &options);
        assert!(matches!(result, Err(Error::TooLarge)));
    }
}
