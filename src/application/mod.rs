//! Application layer: use cases. Depends on the domain only.

pub mod batch;
pub mod compress_file;
pub mod read_stream;

pub use compress_file::CompressFile;
