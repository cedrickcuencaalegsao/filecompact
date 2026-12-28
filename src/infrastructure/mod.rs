//! Infrastructure layer: format detection and third-party library adapters.

pub mod detection;
pub mod document;
pub mod image;

pub use detection::MagicByteDetector;
