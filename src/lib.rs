//! Make images and documents smaller without changing their format.
//!
//! `filecompact` inspects the input bytes, detects the file format, enforces
//! configurable size and dimension limits, and returns bytes in the **same
//! format** that are **never larger than the input**.
//!
//! # Supported formats
//!
//! | Format | Cargo feature | Lossless (default) | Lossy (opt-in) |
//! | --- | --- | --- | --- |
//! | PNG | `png` | Optimize encoding | Palette color reduction + optimization |
//! | JPEG | `jpeg` | Optimize entropy coding | Lower quality, preserving EXIF & ICC |
//! | WebP | `webp` | Re-encode lossless WebP | Lower quality, preserving ICC/EXIF/XMP |
//! | PDF | `pdf` | Recompress streams, drop unused objects | Also downsample embedded images |
//! | DOCX, XLSX, PPTX | `office` | Safely re-zip and optimize embedded PNG/JPEG | Also lower embedded image quality |
//!
//! All five Cargo features are enabled by default.
//!
//! # Guarantees
//!
//! - **Format preservation:** a PNG stays a PNG, a DOCX stays a DOCX.
//! - **Never larger:** if optimization cannot reduce the byte size, the
//!   original input is returned verbatim with `Output::changed == false`.
//! - **Lossless by default:** [`Options::default()`] uses [`Mode::Lossless`].
//! - **Safety limits:** inputs exceeding [`Options::max_input_bytes`],
//!   [`Options::max_decompressed_bytes`], or image dimension limits are
//!   rejected. Signed and encrypted documents return
//!   [`Error::SignedOrEncryptedDocument`].
//!
//! # Examples
//!
//! Compress a file on disk using lossless defaults:
//!
//! ```no_run
//! use filecompact::{compress, Mode, Options};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let input = std::fs::read("report.pdf")?;
//!
//!     let output = compress(&input, &Options::default())?;
//!     // For smaller files with some quality loss:
//!     let _lossy = Options {
//!         mode: Mode::Lossy { quality: 75 },
//!         ..Options::default()
//!     };
//!
//!     std::fs::write("report.min.pdf", &output.data)?;
//!     println!(
//!         "{}: {} -> {} bytes (changed: {})",
//!         output.format, output.original_size, output.compressed_size, output.changed
//!     );
//!     Ok(())
//! }
//! ```
//!
//! Reject unsupported inputs or invalid options cleanly:
//!
//! ```
//! use filecompact::{compress, Error, Mode, Options};
//!
//! assert_eq!(
//!     compress(b"not a supported file", &Options::default()),
//!     Err(Error::UnsupportedFormat)
//! );
//!
//! let bad = Options {
//!     mode: Mode::Lossy { quality: 0 },
//!     ..Options::default()
//! };
//! assert!(matches!(compress(b"anything", &bad), Err(Error::InvalidOptions(_))));
//! ```

#![deny(missing_docs)]

mod application;
mod domain;
mod infrastructure;

use application::CompressFile;
use domain::Compressor;
use infrastructure::MagicByteDetector;

pub use domain::{DomainError as Error, Format, Mode};

/// Settings for [`compress`].
///
/// Lossless by default. Override only the fields you need:
///
/// ```
/// use filecompact::{Mode, Options};
///
/// let options = Options {
///     mode: Mode::Lossy { quality: 75 },
///     max_input_bytes: 10 * 1024 * 1024,
///     ..Options::default()
/// };
/// assert_eq!(options.mode, Mode::Lossy { quality: 75 });
/// assert_eq!(options.max_input_bytes, 10 * 1024 * 1024);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Lossless (default) or lossy with a quality from `1` to `100`.
    pub mode: Mode,
    /// Largest accepted input, in bytes. Default: 20 MiB.
    pub max_input_bytes: u64,
    /// Largest accepted expanded size, in bytes: the declared or observed
    /// uncompressed size of ZIP (Office) or PDF streams, or the decoded size
    /// of an image. Default: 512 MiB.
    pub max_decompressed_bytes: u64,
    /// Largest accepted image width, in pixels. Default: 32,768.
    pub max_width: u32,
    /// Largest accepted image height, in pixels. Default: 32,768.
    pub max_height: u32,
    /// Largest accepted image area (`width * height`), in pixels. Default: 100,000,000.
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

/// The result of a successful [`compress`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// The output bytes, in the same format as the input and never larger.
    pub data: Vec<u8>,
    /// The format detected from the input bytes.
    pub format: Format,
    /// Size of the original input, in bytes.
    pub original_size: usize,
    /// Size of `data`, in bytes. Always `<= original_size`.
    pub compressed_size: usize,
    /// `true` if `data` is strictly smaller than the input; `false` if the
    /// original bytes were returned unchanged.
    pub changed: bool,
}

/// Compresses `input`, keeping its format and never returning more bytes than it was given.
///
/// The format is detected from the contents, not from a file name.
///
/// # Examples
///
/// ```no_run
/// use filecompact::{compress, Options};
///
/// let input = std::fs::read("photo.jpg")?;
/// let output = compress(&input, &Options::default())?;
/// assert!(output.compressed_size <= output.original_size);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// Returns an [`Error`] if:
/// - `options` has an out-of-range quality or a zero limit ([`Error::InvalidOptions`]),
/// - `input` exceeds [`Options::max_input_bytes`] ([`Error::InputTooLarge`]),
/// - the format is unrecognized ([`Error::UnsupportedFormat`]) or its Cargo feature is disabled ([`Error::FormatDisabled`]),
/// - the expanded contents or image dimensions exceed the configured limits ([`Error::DecompressedSizeTooLarge`], [`Error::ImageDimensionsTooLarge`]),
/// - a document is signed or encrypted ([`Error::SignedOrEncryptedDocument`]), or
/// - the file is corrupt or cannot be compressed ([`Error::InvalidFile`], [`Error::CompressionFailed`]).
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

/// Bytes written to the writer in one step.
const WRITE_CHUNK: usize = 64 * 1024;

/// The result of a successful [`compress_stream`] call.
///
/// Unlike [`Output`], it does not hold the bytes: they were written to the
/// writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamOutput {
    /// The format detected from the input bytes.
    pub format: Format,
    /// Size of the original input, in bytes.
    pub original_size: usize,
    /// Number of bytes written to the writer. Always `<= original_size`.
    pub compressed_size: usize,
    /// `true` if the written bytes are strictly smaller than the input;
    /// `false` if the original bytes were written unchanged.
    pub changed: bool,
}

/// An error from [`compress_stream`].
#[derive(Debug)]
#[non_exhaustive]
pub enum StreamError {
    /// The input was rejected or could not be compressed, for the same
    /// reasons as [`compress`].
    Compression(Error),
    /// Reading the input or writing the output failed.
    Io(std::io::Error),
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Compression(err) => err.fmt(f),
            Self::Io(err) => write!(f, "stream I/O failed: {err}"),
        }
    }
}

impl std::error::Error for StreamError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Compression(err) => Some(err),
            Self::Io(err) => Some(err),
        }
    }
}

impl From<Error> for StreamError {
    fn from(err: Error) -> Self {
        Self::Compression(err)
    }
}

impl From<std::io::Error> for StreamError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// Compresses a file read from `reader` and writes the result to `writer`.
///
/// The caller works with [`std::io::Read`] and [`std::io::Write`] instead of
/// byte slices, so the input can come from a file, a network socket, or any
/// other stream, and the result can go straight to a file or socket.
///
/// The result follows the same rules as [`compress`]: it keeps the input's
/// format, it is never larger than the input, and compression is lossless
/// unless [`Options::mode`] is [`Mode::Lossy`]. For the same input and
/// options, the bytes written are exactly the bytes [`compress`] returns.
///
/// # Buffering
///
/// This is **not** incremental compression. Every supported format (PNG,
/// JPEG, WebP, PDF, DOCX, XLSX and PPTX) needs the whole file before it can
/// be compressed: images are decoded as a whole, and ZIP and PDF containers
/// are read through their directories at the end of the file. So the input is
/// read in 64 KiB chunks and buffered in memory, compressed with the same
/// pipeline as [`compress`], and the result is written in 64 KiB chunks.
///
/// | Format | Streaming behavior |
/// | --- | --- |
/// | PNG | Buffered: the whole file is needed |
/// | JPEG | Buffered: the whole file is needed |
/// | WebP | Buffered: the whole file is needed |
/// | PDF | Buffered: the whole file is needed |
/// | DOCX, XLSX, PPTX | Buffered: the whole file is needed |
///
/// Memory use is bounded by [`Options::max_input_bytes`]: the input is read
/// in chunks, and reading stops as soon as the input passes the limit, even
/// if the reader never ends. During compression the buffered input, the
/// decoded data and the candidate output exist at the same time, as they do
/// for [`compress`].
///
/// If compression fails, nothing is written to `writer`. If writing fails
/// partway, `writer` may already hold part of the result.
///
/// # Examples
///
/// ```no_run
/// use std::fs::File;
/// use std::io::BufWriter;
///
/// use filecompact::{compress_stream, Options};
///
/// let input = File::open("report.pdf")?;
/// let output = BufWriter::new(File::create("report.min.pdf")?);
/// let result = compress_stream(input, output, &Options::default())?;
/// println!("{} -> {} bytes", result.original_size, result.compressed_size);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// Returns [`StreamError::Compression`] with the same [`Error`] that
/// [`compress`] would return for the same bytes and options, including
/// [`Error::InputTooLarge`] when the input passes
/// [`Options::max_input_bytes`]. Because reading stops at the limit, the
/// reported `size` is the number of bytes read when the limit was passed,
/// which can be smaller than the full input size.
///
/// Returns [`StreamError::Io`] if reading `reader` or writing `writer` fails.
pub fn compress_stream<R: std::io::Read, W: std::io::Write>(
    reader: R,
    mut writer: W,
    options: &Options,
) -> Result<StreamOutput, StreamError> {
    use application::read_stream::{ReadLimitedError, read_limited};

    let policy = domain::CompressionPolicy::from(options);
    // Reject bad options before reading anything.
    policy.validate()?;

    let input = read_limited(reader, &policy).map_err(|err| match err {
        ReadLimitedError::Io(err) => StreamError::Io(err),
        ReadLimitedError::Rejected(err) => StreamError::Compression(err),
    })?;

    // Same pipeline, so the same format, limit and never-larger rules apply.
    let output = compress(&input, options)?;

    for chunk in output.data.chunks(WRITE_CHUNK) {
        writer.write_all(chunk)?;
    }
    writer.flush()?;

    Ok(StreamOutput {
        format: output.format,
        original_size: output.original_size,
        compressed_size: output.compressed_size,
        changed: output.changed,
    })
}

/// Largest number of worker threads [`compress_batch`] will use, however
/// large the requested worker count is.
pub const MAX_BATCH_WORKERS: usize = application::batch::MAX_BATCH_WORKERS;

/// Compresses many in-memory inputs in parallel.
///
/// Each input is compressed with [`compress`] and the same `options`, so
/// every successful result keeps that input's format, is never larger than
/// that input, and is lossless unless `options` selects [`Mode::Lossy`].
/// For the same bytes and options, each result equals what [`compress`]
/// returns.
///
/// # Results
///
/// The returned vector has one entry per input, in the same order. Each
/// entry is `Ok(Output)` or the [`Error`] that [`compress`] would return
/// for that input. A failure on one input never stops the others, and an
/// empty `inputs` returns an empty vector.
///
/// # Workers
///
/// `workers` is the number of threads that share the work, counting the
/// calling thread. `0` is treated as `1` (no extra threads). The count is
/// also capped at the number of inputs and at [`MAX_BATCH_WORKERS`], so a
/// batch never starts an unbounded number of threads. All worker threads
/// are joined before the function returns.
///
/// # Examples
///
/// ```
/// use filecompact::{compress_batch, Options};
///
/// let png = std::fs::read("photo.png").unwrap_or_default();
/// let inputs: Vec<&[u8]> = vec![&png, b"not a supported file"];
/// let results = compress_batch(&inputs, &Options::default(), 2);
///
/// assert_eq!(results.len(), 2);
/// assert!(results[1].is_err()); // the bad file does not stop the others
/// ```
pub fn compress_batch<T: AsRef<[u8]> + Sync>(
    inputs: &[T],
    options: &Options,
    workers: usize,
) -> Vec<Result<Output, Error>> {
    application::batch::compress_batch(inputs, options, workers)
}
