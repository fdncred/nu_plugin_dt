//! Running per-item work on a pool of threads while keeping input order,
//! ported from bttf's `parallel.rs` (MIT OR Unlicense).
//!
//! The work of the tag commands (running a process, reading a file, querying
//! metadata) is dominated by I/O, so each item gets its own unit of work. Unlike
//! bttf, which prints results as they complete, the results here are a lazy
//! iterator that backs a Nushell list stream: nothing runs ahead of the consumer
//! by more than a few items, and dropping the iterator (e.g. after `| first 3`)
//! stops the workers.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::num::NonZeroUsize;
use std::sync::atomic::{self, AtomicBool};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};

use nu_plugin::EvaluatedCall;
use nu_protocol::{LabeledError, Signature, Spanned, SyntaxShape};

/// Adds bttf's `-j/--threads <number>` flag.
pub fn add_threads_flag(signature: Signature) -> Signature {
    signature.named(
        "threads",
        SyntaxShape::Int,
        "The number of threads to use (default: the number of available CPUs)",
        Some('j'),
    )
}

/// Reads `-j/--threads`, defaulting to the available parallelism (or 1 if that
/// cannot be determined).
///
/// # Errors
///
/// Returns a `LabeledError` if the value is not a positive integer.
pub fn threads(call: &EvaluatedCall) -> Result<NonZeroUsize, LabeledError> {
    let Some(count) = call.get_flag::<Spanned<i64>>("threads")? else {
        return Ok(std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN));
    };
    usize::try_from(count.item)
        .ok()
        .and_then(NonZeroUsize::new)
        .ok_or_else(|| {
            LabeledError::new("-j/--threads: number of threads must be greater than 0")
                .with_label("invalid thread count", count.span)
        })
}

/// Lazily maps `f` over `inputs` on `threads` threads, yielding results in
/// input order.
///
/// With one thread, `f` runs inline as the result is iterated, with no
/// synchronization at all. With more, worker threads take inputs as they become
/// free; results that finish early wait in a min-heap until their turn.
///
/// The trait bounds say that inputs, outputs and `f` may move to other threads
/// (`Send`) and that `f` may be called from several threads at once (`Sync`).
/// `'static` means they borrow nothing that could go away while workers run.
///
/// # Errors
///
/// Returns an error if no worker thread could be started.
pub fn ordered_map<It, I, O, F>(
    inputs: It,
    threads: NonZeroUsize,
    f: F,
) -> std::io::Result<Box<dyn Iterator<Item = O> + Send>>
where
    It: Iterator<Item = I> + Send + 'static,
    I: Send + 'static,
    O: Send + 'static,
    F: Fn(I) -> O + Send + Sync + 'static,
{
    if threads.get() == 1 {
        return Ok(Box::new(inputs.map(f)));
    }
    let shared = Arc::new(Shared {
        feed: Mutex::new(Feed {
            inputs,
            sequence: 0,
        }),
        cancelled: AtomicBool::new(false),
    });
    // A bounded channel makes workers wait when the consumer falls behind.
    let (results, receiver) = sync_channel(threads.get());
    let f = Arc::new(f);
    let mut started = 0;
    for _ in 0..threads.get() {
        // `Arc::clone` gives each thread its own handle to the same shared data.
        let shared = Arc::clone(&shared);
        let results = results.clone();
        let f = Arc::clone(&f);
        let spawned = std::thread::Builder::new()
            .name("dt-tag-worker".to_string())
            .spawn(move || work(&shared, &results, &*f));
        match spawned {
            Ok(_) => started += 1,
            // Running with fewer workers is fine; only having none is an error.
            Err(error) if started == 0 => return Err(error),
            Err(_) => break,
        }
    }
    // The original `results` sender is dropped when this function returns, so
    // the channel closes once every worker has finished.
    Ok(Box::new(Ordered {
        receiver,
        pending: BinaryHeap::new(),
        next: 0,
        shared,
    }))
}

/// State shared by the workers and the consumer.
struct Shared<It> {
    feed: Mutex<Feed<It>>,
    /// Set when the consumer goes away, so idle workers stop taking new inputs.
    cancelled: AtomicBool,
}

/// The input iterator together with the sequence number of its next item.
struct Feed<It> {
    inputs: It,
    sequence: u64,
}

/// One worker: take an input, process it, send the result, repeat.
fn work<It, I, O>(shared: &Shared<It>, results: &SyncSender<(u64, O)>, f: &impl Fn(I) -> O)
where
    It: Iterator<Item = I>,
{
    loop {
        if shared.cancelled.load(atomic::Ordering::Relaxed) {
            return;
        }
        let (sequence, input) = {
            // A poisoned lock means another worker panicked; stop quietly.
            let Ok(mut feed) = shared.feed.lock() else {
                return;
            };
            let Some(input) = feed.inputs.next() else {
                return;
            };
            let sequence = feed.sequence;
            feed.sequence += 1;
            (sequence, input)
            // The lock guard is dropped at the end of this block, before `f` runs.
        };
        // Waiting for the next input may have taken a while; check again
        // before starting potentially expensive work.
        if shared.cancelled.load(atomic::Ordering::Relaxed) {
            return;
        }
        if results.send((sequence, f(input))).is_err() {
            return;
        }
    }
}

/// The consumer side: receives results and releases them in input order.
struct Ordered<It, O> {
    receiver: Receiver<(u64, O)>,
    pending: BinaryHeap<Pending<O>>,
    next: u64,
    shared: Arc<Shared<It>>,
}

impl<It, O> Iterator for Ordered<It, O> {
    type Item = O;

    fn next(&mut self) -> Option<O> {
        loop {
            if self
                .pending
                .peek()
                .is_some_and(|pending| pending.sequence == self.next)
            {
                self.next += 1;
                return self.pending.pop().map(|pending| pending.value);
            }
            match self.receiver.recv() {
                Ok((sequence, value)) => self.pending.push(Pending { sequence, value }),
                // Every worker has finished. Anything left (only possible if a
                // worker panicked mid-item) is released in order.
                Err(_) => return self.pending.pop().map(|pending| pending.value),
            }
        }
    }
}

impl<It, O> Drop for Ordered<It, O> {
    fn drop(&mut self) {
        self.shared.cancelled.store(true, atomic::Ordering::Relaxed);
    }
}

/// A finished result waiting for its turn.
///
/// The ordering is reversed so that Rust's max-heap `BinaryHeap` pops the
/// smallest sequence number first.
struct Pending<O> {
    sequence: u64,
    value: O,
}

impl<O> PartialEq for Pending<O> {
    fn eq(&self, other: &Self) -> bool {
        self.sequence == other.sequence
    }
}

impl<O> Eq for Pending<O> {}

impl<O> PartialOrd for Pending<O> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<O> Ord for Pending<O> {
    fn cmp(&self, other: &Self) -> Ordering {
        other.sequence.cmp(&self.sequence)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use super::*;

    fn thread_count(count: usize) -> NonZeroUsize {
        NonZeroUsize::new(count).expect("test thread counts are positive")
    }

    #[test]
    fn results_keep_input_order_with_many_threads() {
        // Later items finish first, so ordering has to be restored.
        let results: Vec<u64> = ordered_map(0..32u64, thread_count(8), |n| {
            std::thread::sleep(Duration::from_millis(32 - n));
            n * 10
        })
        .expect("workers start")
        .collect();
        assert_eq!(results, (0..32).map(|n| n * 10).collect::<Vec<_>>());
    }

    #[test]
    fn one_thread_runs_lazily_inline() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let mut results = ordered_map(0..100, thread_count(1), move |n| {
            counter.fetch_add(1, atomic::Ordering::SeqCst);
            n
        })
        .expect("inline map");
        assert_eq!(results.next(), Some(0));
        assert_eq!(calls.load(atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn dropping_the_results_stops_the_workers() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let taken: Vec<u32> = ordered_map(0..10_000u32, thread_count(4), move |n| {
            counter.fetch_add(1, atomic::Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1));
            n
        })
        .expect("workers start")
        .take(3)
        .collect();
        assert_eq!(taken, vec![0, 1, 2]);
        std::thread::sleep(Duration::from_millis(50));
        // Only items already in flight or buffered may have run.
        assert!(calls.load(atomic::Ordering::SeqCst) < 100);
    }

    #[test]
    fn empty_inputs_give_empty_results() {
        let results: Vec<i32> = ordered_map(std::iter::empty(), thread_count(4), |n: i32| n)
            .expect("workers start")
            .collect();
        assert!(results.is_empty());
    }
}
