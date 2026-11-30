//! Tracks probe results and grades connection quality.

use std::time::Duration;

use crate::probe::Sample;

/// Accumulates probe results.
#[derive(Debug, Default)]
pub struct Tracker {
    pub samples: Vec<Sample>,
    rtts: Vec<Duration>,
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a probe result. Probes overlap, so results can arrive out of
    /// order; both lists are kept in probe order so the graph and jitter
    /// see the sequence that was sent. Late arrivals are rare and near the
    /// end, so the search is short.
    pub fn add(&mut self, s: Sample) {
        let at = self
            .samples
            .iter()
            .rposition(|x| x.seq < s.seq)
            .map_or(0, |i| i + 1);
        self.samples.insert(at, s);
        if let Some(rtt) = s.rtt {
            let replies_before = self.samples[..at]
                .iter()
                .filter(|x| x.rtt.is_some())
                .count();
            self.rtts.insert(replies_before, rtt);
        }
    }

    pub fn sent(&self) -> usize {
        self.samples.len()
    }

    pub fn recv(&self) -> usize {
        self.rtts.len()
    }

    pub fn lost(&self) -> usize {
        self.sent() - self.recv()
    }

    /// Packet loss as a fraction in [0, 1].
    pub fn loss(&self) -> f64 {
        if self.sent() == 0 {
            return 0.0;
        }
        self.lost() as f64 / self.sent() as f64
    }

    /// The most recent successful RTT, or zero if none.
    pub fn last(&self) -> Duration {
        self.rtts.last().copied().unwrap_or_default()
    }

    pub fn min(&self) -> Duration {
        self.rtts.iter().copied().min().unwrap_or_default()
    }

    pub fn max(&self) -> Duration {
        self.rtts.iter().copied().max().unwrap_or_default()
    }

    pub fn avg(&self) -> Duration {
        if self.rtts.is_empty() {
            return Duration::ZERO;
        }
        self.rtts.iter().sum::<Duration>() / self.rtts.len() as u32
    }

    /// The mean absolute difference between consecutive RTTs
    /// (RFC 3550-style interarrival jitter, unsmoothed).
    pub fn jitter(&self) -> Duration {
        if self.rtts.len() < 2 {
            return Duration::ZERO;
        }
        let sum: Duration = self
            .rtts
            .windows(2)
            .map(|w| {
                if w[1] > w[0] {
                    w[1] - w[0]
                } else {
                    w[0] - w[1]
                }
            })
            .sum();
        sum / (self.rtts.len() - 1) as u32
    }

    /// The p-th percentile RTT (p in [0, 100]).
    pub fn percentile(&self, p: f64) -> Duration {
        if self.rtts.is_empty() {
            return Duration::ZERO;
        }
        let mut sorted = self.rtts.clone();
        sorted.sort_unstable();
        let idx = (p / 100.0 * sorted.len() as f64).ceil() as isize - 1;
        let idx = idx.clamp(0, sorted.len() as isize - 1) as usize;
        sorted[idx]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verdict::Grade;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn track(rtts: &[u64], lost: usize) -> Tracker {
        let mut t = Tracker::new();
        for (i, &r) in rtts.iter().enumerate() {
            t.add(Sample::reply(i, ms(r)));
        }
        for i in 0..lost {
            t.add(Sample::lost(rtts.len() + i));
        }
        t
    }

    #[test]
    fn basics() {
        let tr = track(&[10, 20, 30, 40], 1);
        assert_eq!(tr.sent(), 5);
        assert_eq!(tr.loss(), 0.2);
        assert_eq!(tr.min(), ms(10));
        assert_eq!(tr.max(), ms(40));
        assert_eq!(tr.avg(), ms(25));
        assert_eq!(tr.jitter(), ms(10));
        assert_eq!(tr.last(), ms(40));
    }

    #[test]
    fn keeps_probe_order_when_replies_arrive_late() {
        let mut t = Tracker::new();
        // seq 1 times out and reports after seq 2 and 3 have replied.
        t.add(Sample::reply(0, ms(10)));
        t.add(Sample::reply(2, ms(30)));
        t.add(Sample::reply(3, ms(40)));
        t.add(Sample::lost(1));
        let seqs: Vec<usize> = t.samples.iter().map(|s| s.seq).collect();
        assert_eq!(seqs, [0, 1, 2, 3]);
        assert_eq!(t.last(), ms(40));
        assert_eq!(t.jitter(), ms(15)); // |30-10| and |40-30|, in send order

        // A slow reply landing after a faster, later one.
        let mut t = Tracker::new();
        t.add(Sample::reply(1, ms(20)));
        t.add(Sample::reply(0, ms(300)));
        assert_eq!(t.samples[0].seq, 0);
        assert_eq!(t.last(), ms(20));
    }

    #[test]
    fn percentile() {
        let tr = track(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 0);
        assert_eq!(tr.percentile(50.0), ms(5));
        assert_eq!(tr.percentile(95.0), ms(10));
    }

    #[test]
    fn empty() {
        let tr = Tracker::new();
        assert_eq!(tr.loss(), 0.0);
        assert_eq!(tr.avg(), Duration::ZERO);
        assert_eq!(tr.percentile(95.0), Duration::ZERO);
        assert_eq!(tr.jitter(), Duration::ZERO);
        assert_eq!(tr.verdict().0, Grade::Poor);
    }

    #[test]
    fn verdict() {
        let cases: &[(&str, &[u64], usize, Grade)] = &[
            ("clean and fast", &[20, 21, 19, 20], 0, Grade::Excellent),
            ("high but stable", &[200, 201, 199, 200], 0, Grade::Good),
            ("heavy loss", &[20, 20, 20, 20], 1, Grade::Poor),
            (
                "very high latency",
                &[400, 401, 399, 400],
                0,
                Grade::Degraded,
            ),
        ];
        for &(name, rtts, lost, want) in cases {
            assert_eq!(track(rtts, lost).verdict().0, want, "{name}");
        }
    }
}
