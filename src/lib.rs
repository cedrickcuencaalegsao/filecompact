//! Make images and documents smaller without changing their format.
//!
//! ```no_run
//! use filecompact::{compress, Mode, Options};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let input = std::fs::read("image.png")?;
//!
//!     let output = compress(&input, &Options::default())?;
//!     // For smaller files with some quality loss:
//!     // Options { mode: Mode::Lossy { quality: 75 }, ..Default::default() }
//!
//!     std::fs::write("image.min.png", &output.data)?;
//!     println!("{} -> {} bytes", input.len(), output.data.len());
//!     let _ = Mode::Lossless;
//!     Ok(())
//! }
//! ```

mod application;
mod domain;
mod infrastructure;

use application::CompressFile;
use domain::Compressor;
use infrastructure::MagicByteDetector;

pub use domain::{DomainError as Error, Format, Mode};

/// Settings for [`compress`].
///
/// Lossless by default. Use `Options { mode: Mode::Lossy { quality: 75 }, ..Default::default() }`
/// to opt in to lossy compression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Lossless (default) or lossy with a quality from 1 to 100.
    pub mode: Mode,
    /// Largest accepted input, in bytes. Default: 20 MiB.
    pub max_input_bytes: u64,
    /// Largest accepted expanded size, in bytes: the declared uncompressed size
    /// of ZIP (Office) contents, or the decoded size of an image. Default: 512 MiB.
    pub max_decompressed_bytes: u64,
    /// Largest accepted image width, in pixels. Default: 32,768.
    pub max_width: u32,
    /// Largest accepted image height, in pixels. Default: 32,768.
    pub max_height: u32,
    /// Largest accepted image area, in pixels. Default: 100,000,000.
    pub max_pixels: u64,
}

impl Default for Options {
    fn default() -> Self {
        let policy = domain::CompressionPolicy::default();
        Self {
            mode: policy.mode,
            max_input_bytes: policy.max_input_bytes,
            max_decompressed_bytes: policy.max_decompressed_bytes,
            max_width: policy.max_width,
            max_height: policy.max_height,
            max_pixels: policy.max_pixels,
        }
    }
}

impl From<&Options> for domain::CompressionPolicy {
    fn from(options: &Options) -> Self {
        Self {
            mode: options.mode,
            max_input_bytes: options.max_input_bytes,
            max_decompressed_bytes: options.max_decompressed_bytes,
            max_width: options.max_width,
            max_height: options.max_height,
            max_pixels: options.max_pixels,
        }
    }
}

/// The result of [`compress`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// The output bytes, in the same format as the input and never larger.
    pub data: Vec<u8>,
    /// The detected format.
    pub format: Format,
    /// Size of the input, in bytes.
    pub original_size: usize,
    /// Size of `data`, in bytes.
    pub compressed_size: usize,
    /// Whether `data` differs from the input (that is, whether it got smaller).
    pub changed: bool,
}

/// Compresses `input`, keeping its format and never returning more bytes than it was given.
///
/// The format is detected from the contents, not from a file name.
///
/// # Errors
///
/// Returns an [`Error`] if the input is not a supported format, exceeds a size
/// or dimension limit, is signed or encrypted, is corrupt, or if `options`
/// are invalid.
pub fn compress(input: &[u8], options: &Options) -> Result<Output, Error> {
    let policy = domain::CompressionPolicy::from(options);

    let detector = MagicByteDetector;
    #[cfg(feature = "png")]
    let png = infrastructure::image::png::PngCompressor;
    #[cfg(feature = "jpeg")]
    let jpeg = infrastructure::image::jpeg::JpegCompressor;
    #[cfg(feature = "webp")]
    let webp = infrastructure::image::webp::WebpCompressor;
    #[cfg(feature = "office")]
    let office_images: [&dyn Compressor; 2] = [&png, &jpeg];
    #[cfg(feature = "office")]
    let office = infrastructure::document::office::OfficeCompressor::new(&office_images);
    #[cfg(feature = "pdf")]
    let pdf_images: [&dyn Compressor; 2] = [&png, &jpeg];
    #[cfg(feature = "pdf")]
    let pdf = infrastructure::document::pdf::PdfCompressor::new(&pdf_images);

    let compressors: [&dyn Compressor;
        cfg!(feature = "png") as usize
            + cfg!(feature = "jpeg") as usize
            + cfg!(feature = "webp") as usize
            + cfg!(feature = "office") as usize
            + cfg!(feature = "pdf") as usize] = [
        #[cfg(feature = "png")]
        &png,
        #[cfg(feature = "jpeg")]
        &jpeg,
        #[cfg(feature = "webp")]
        &webp,
        #[cfg(feature = "office")]
        &office,
        #[cfg(feature = "pdf")]
        &pdf,
    ];

    let result = CompressFile::new(&detector, &compressors).execute(input, &policy)?;
    Ok(Output {
        data: result.data,
        format: result.format,
        original_size: result.original_size,
        compressed_size: result.compressed_size,
        changed: result.changed,
    })
}
