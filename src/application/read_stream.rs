use std::io::{self, Read};

use crate::domain::{CompressionPolicy, DomainError};

/// Bytes read from the reader in one step.
const READ_CHUNK: usize = 64 * 1024;

/// Reads `reader` in chunks into memory, stopping as soon as more than
/// `policy.max_input_bytes` bytes have been read.
///
/// The policy must already be validated. At most `max_input_bytes + 1` bytes
/// are ever read, so memory stays bounded by the configured limit even when
/// the reader never ends.
pub fn read_limited<R: Read>(
    mut reader: R,
    policy: &CompressionPolicy,
) -> Result<Vec<u8>, ReadLimitedError> {
    let limit = policy.max_input_bytes;
    let mut input: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; READ_CHUNK];
    let mut total: u64 = 0;

    loop {
        // Never read more than one byte past the limit.
        let remaining = limit.saturating_sub(total).saturating_add(1);
        let want = usize::try_from(remaining)
            .unwrap_or(usize::MAX)
            .min(chunk.len());
        let n = match reader.read(&mut chunk[..want]) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(ReadLimitedError::Io(e)),
        };
        if n == 0 {
            return Ok(input);
        }
        total = total.saturating_add(n as u64);
        if total > limit {
            return Err(ReadLimitedError::Rejected(DomainError::InputTooLarge {
                size: total,
                limit,
            }));
        }
        input.extend_from_slice(&chunk[..n]);
    }
}

/// Why reading a stream failed.
#[derive(Debug)]
pub enum ReadLimitedError {
    /// The reader itself failed.
    Io(io::Error),
    /// The input broke a limit.
    Rejected(DomainError),
}
