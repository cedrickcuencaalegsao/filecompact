use super::format::Format;

/// The bytes given to the library, together with the format detected from them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceFile<'a> {
    bytes: &'a [u8],
    format: Format,
}

impl<'a> SourceFile<'a> {
    pub fn new(bytes: &'a [u8], format: Format) -> Self {
        Self { bytes, format }
    }

    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn format(&self) -> Format {
        self.format
    }
}
