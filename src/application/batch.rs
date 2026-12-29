//! Batch use case: compress many in-memory inputs in parallel.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::domain::DomainError;
use crate::{Options, Output, compress};

/// Upper bound on the number of worker threads one batch may use, however
/// large the requested worker count is.
pub const MAX_BATCH_WORKERS: usize = 256;

/// Compresses every input with [`crate::compress`], using up to `workers`
/// threads (the calling thread counts as one).
///
/// Results keep the input order. Each item is compressed on its own, so a
/// failure, or even a panic, on one item is reported in that item's slot and
/// does not stop the others.
pub fn compress_batch<T: AsRef<[u8]> + Sync>(
    inputs: &[T],
    options: &Options,
    workers: usize,
) -> Vec<Result<Output, DomainError>> {
    let count = inputs.len();
    if count == 0 {
        return Vec::new();
    }

    // 0 means "one worker"; never more workers than inputs, and never more
    // than the hard cap.
    let workers = workers.max(1).min(count).min(MAX_BATCH_WORKERS);

    let slots: Vec<Mutex<Option<Result<Output, DomainError>>>> =
        (0..count).map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);

    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break;
            }
            let input = inputs[index].as_ref();
            let result = catch_unwind(AssertUnwindSafe(|| compress(input, options)))
                .unwrap_or_else(|_| {
                    Err(DomainError::CompressionFailed(
                        "compression panicked".to_string(),
                    ))
                });
            let mut slot = slots[index]
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(result);
        }
    };

    if workers == 1 {
        work();
    } else {
        thread::scope(|scope| {
            // The calling thread also works, so spawn at most workers - 1.
            for _ in 1..workers {
                // If the OS refuses a thread, the calling thread and the
                // threads already spawned still finish every item.
                let _ = thread::Builder::new()
                    .name("filecompact-batch".to_string())
                    .spawn_scoped(scope, work);
            }
            work();
        });
    }

    slots
        .into_iter()
        .map(|slot| {
            slot.into_inner()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .unwrap_or_else(|| {
                    // Not reached in normal operation; report it per item
                    // instead of failing the whole batch.
                    Err(DomainError::CompressionFailed(
                        "batch item was not processed".to_string(),
                    ))
                })
        })
        .collect()
}
