/// A file type that `filecompact` knows about, detected from its contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    Png,
    Jpeg,
    Webp,
    Pdf,
    Docx,
    Xlsx,
    Pptx,
}

impl Format {
    /// Every known format.
    pub const ALL: [Format; 7] = [
        Format::Png,
        Format::Jpeg,
        Format::Webp,
        Format::Pdf,
        Format::Docx,
        Format::Xlsx,
        Format::Pptx,
    ];

    /// Whether this is an image format.
    pub fn is_image(self) -> bool {
        matches!(self, Format::Png | Format::Jpeg | Format::Webp)
    }

    /// Whether this is an Office Open XML document (a ZIP container).
    pub fn is_office(self) -> bool {
        matches!(self, Format::Docx | Format::Xlsx | Format::Pptx)
    }

    /// Whether this format is compiled in, according to the Cargo features.
    pub fn is_enabled(self) -> bool {
        match self {
            Format::Png => cfg!(feature = "png"),
            Format::Jpeg => cfg!(feature = "jpeg"),
            Format::Webp => cfg!(feature = "webp"),
            Format::Pdf => cfg!(feature = "pdf"),
            Format::Docx | Format::Xlsx | Format::Pptx => cfg!(feature = "office"),
        }
    }

    /// Lowercase name of the format, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Webp => "WebP",
            Format::Pdf => "PDF",
            Format::Docx => "DOCX",
            Format::Xlsx => "XLSX",
            Format::Pptx => "PPTX",
        }
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
