//! Domain layer: rules, types and ports. Standard library only.

pub mod error;
pub mod format;
pub mod policy;
pub mod ports;
pub mod result;
pub mod source_file;

pub use error::DomainError;
pub use format::Format;
pub use policy::{CompressionPolicy, Mode};
pub use ports::{Compressor, FormatDetector, Inspection};
pub use result::CompressionResult;
pub use source_file::SourceFile;
