use super::format::Format;

/// The output bytes and whether they changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressionResult {
    pub data: Vec<u8>,
    pub format: Format,
    pub original_size: usize,
    pub compressed_size: usize,
    pub changed: bool,
}

impl CompressionResult {
    /// Rule 2: the output is never larger than the input.
    ///
    /// Keeps `candidate` only if it is strictly smaller than `original`;
    /// otherwise the original bytes are returned unchanged. Every result goes
    /// through here, so no adapter can skip the rule.
    pub fn from_candidate(original: &[u8], candidate: Vec<u8>, format: Format) -> Self {
        let original_size = original.len();
        if candidate.len() < original_size {
            let compressed_size = candidate.len();
            Self {
                data: candidate,
                format,
                original_size,
                compressed_size,
                changed: true,
            }
        } else {
            Self::unchanged(original, format)
        }
    }

    /// A result that returns the original bytes as they are.
    pub fn unchanged(original: &[u8], format: Format) -> Self {
        Self {
            data: original.to_vec(),
            format,
            original_size: original.len(),
            compressed_size: original.len(),
            changed: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_smaller_candidate() {
        let r = CompressionResult::from_candidate(b"abcdef", b"abc".to_vec(), Format::Png);
        assert!(r.changed);
        assert_eq!(r.data, b"abc");
        assert_eq!(r.original_size, 6);
        assert_eq!(r.compressed_size, 3);
    }

    #[test]
    fn discards_larger_candidate() {
        let r = CompressionResult::from_candidate(b"abc", b"abcdef".to_vec(), Format::Png);
        assert!(!r.changed);
        assert_eq!(r.data, b"abc");
        assert_eq!(r.compressed_size, 3);
    }

    #[test]
    fn discards_equal_size_candidate() {
        let r = CompressionResult::from_candidate(b"abc", b"xyz".to_vec(), Format::Png);
        assert!(!r.changed);
        assert_eq!(r.data, b"abc");
    }
}
