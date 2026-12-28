//! Infrastructure layer: format detection and third-party library adapters.

pub mod detection;
pub mod image;

pub use detection::MagicByteDetector;
