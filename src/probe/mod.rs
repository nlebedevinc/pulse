//! Single network probes and their round-trip times.

pub mod icmp;
pub mod tcp;

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// Why a probe got no reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// No reply arrived in time.
    Timeout,
    /// The probe socket is unavailable; callers should fall back to TCP.
    Permission,
}

/// The outcome of a single probe.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub seq: usize,
    /// Round-trip time, or `None` when the probe got no reply.
    pub rtt: Option<Duration>,
    pub failure: Option<Failure>,
}

impl Sample {
    /// A probe that got a reply in `rtt`.
    pub fn reply(seq: usize, rtt: Duration) -> Self {
        Self {
            seq,
            rtt: Some(rtt),
            failure: None,
        }
    }

    /// A probe that timed out.
    pub fn lost(seq: usize) -> Self {
        Self::failed(seq, Failure::Timeout)
    }

    /// A probe that failed for a specific reason.
    pub fn failed(seq: usize, failure: Failure) -> Self {
        Self {
            seq,
            rtt: None,
            failure: Some(failure),
        }
    }
}

/// Sends one probe per call. Probes run concurrently, so implementations
/// must tolerate overlapping calls.
pub trait Prober: Send + Sync {
    fn probe(&self, seq: usize) -> Sample;
    /// Describes the probe method, e.g. "icmp" or "tcp :443".
    fn kind(&self) -> String;
}

/// Probes at the given interval until `stop` is signalled (or its sender is
/// dropped) or `count` probes have been sent (`count == 0` means unlimited),
/// sending each result to `out`.
///
/// Each probe runs on its own thread, so a slow or lost reply never delays
/// the next probe: the schedule holds even when every probe waits out its
/// full timeout. Results can therefore arrive out of order. Returns once
/// every probe sent has reported.
pub fn run(
    p: &dyn Prober,
    interval: Duration,
    count: usize,
    stop: &Receiver<()>,
    out: &Sender<Sample>,
) {
    let start = Instant::now();
    thread::scope(|scope| {
        for seq in 0.. {
            if count > 0 && seq >= count {
                return;
            }
            let out = out.clone();
            scope.spawn(move || {
                // The session may already be gone; nothing to do about it.
                let _ = out.send(p.probe(seq));
            });
            // Pace off the start instant so slow probes don't drift the schedule.
            let deadline = start + interval.saturating_mul(seq as u32 + 1);
            let wait = deadline.saturating_duration_since(Instant::now());
            match stop.recv_timeout(wait) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return, // stop signalled, or the session went away
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Every probe takes `delay` and then times out, like a host that
    /// ignores ping.
    struct Silent {
        delay: Duration,
    }

    impl Prober for Silent {
        fn probe(&self, seq: usize) -> Sample {
            thread::sleep(self.delay);
            Sample::lost(seq)
        }
        fn kind(&self) -> String {
            "silent".into()
        }
    }

    #[test]
    fn slow_probes_do_not_stretch_the_schedule() {
        let p = Silent {
            delay: Duration::from_millis(200),
        };
        let (_stop_tx, stop_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        run(&p, Duration::from_millis(20), 5, &stop_rx, &tx);
        let took = start.elapsed();
        drop(tx);
        // Sequential probing would take 5 × 200ms; on schedule it's the
        // last send (4 × 20ms) plus one timeout.
        assert!(took < Duration::from_millis(600), "took {took:?}");
        let mut seqs: Vec<usize> = rx.iter().map(|s| s.seq).collect();
        seqs.sort_unstable();
        assert_eq!(
            seqs,
            [0, 1, 2, 3, 4],
            "every probe reports before run returns"
        );
    }
}
