/// A file type that `filecompact` recognizes from its contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// Portable Network Graphics image (`.png`).
    Png,
    /// JPEG image (`.jpg`, `.jpeg`).
    Jpeg,
    /// WebP image (`.webp`).
    Webp,
    /// Portable Document Format (`.pdf`).
    Pdf,
    /// Office Open XML Word document (`.docx`).
    Docx,
    /// Office Open XML Excel workbook (`.xlsx`).
    Xlsx,
    /// Office Open XML PowerPoint presentation (`.pptx`).
    Pptx,
}

impl Format {
    /// Every format known to `filecompact`.
    pub const ALL: [Format; 7] = [
        Format::Png,
        Format::Jpeg,
        Format::Webp,
        Format::Pdf,
        Format::Docx,
        Format::Xlsx,
        Format::Pptx,
    ];

    /// Returns `true` if this format is a standalone image (PNG, JPEG, or WebP).
    pub fn is_image(self) -> bool {
        matches!(self, Format::Png | Format::Jpeg | Format::Webp)
    }

    /// Returns `true` if this format is an Office Open XML ZIP container (DOCX, XLSX, or PPTX).
    pub fn is_office(self) -> bool {
        matches!(self, Format::Docx | Format::Xlsx | Format::Pptx)
    }

    /// Returns `true` if support for this format was compiled in via Cargo features.
    pub fn is_enabled(self) -> bool {
        match self {
            Format::Png => cfg!(feature = "png"),
            Format::Jpeg => cfg!(feature = "jpeg"),
            Format::Webp => cfg!(feature = "webp"),
            Format::Pdf => cfg!(feature = "pdf"),
            Format::Docx | Format::Xlsx | Format::Pptx => cfg!(feature = "office"),
        }
    }

    /// Human-readable name of the format, for display and error messages.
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
