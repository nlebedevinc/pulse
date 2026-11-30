//! Connection quality grading.

use std::fmt;
use std::time::Duration;

use crate::stats::Tracker;

/// An overall connection quality rating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    Excellent,
    Good,
    Degraded,
    Poor,
}

impl fmt::Display for Grade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Grade::Excellent => "excellent",
            Grade::Good => "good",
            Grade::Degraded => "degraded",
            Grade::Poor => "poor",
        })
    }
}

impl Tracker {
    /// Grades the connection. Loss and jitter dominate the grade because they
    /// hurt interactive traffic more than raw latency does; latency adjusts
    /// the grade within a stable connection.
    pub fn verdict(&self) -> (Grade, &'static str) {
        if self.recv() == 0 {
            return (Grade::Poor, "no replies received");
        }

        let loss = self.loss();
        let jitter = self.jitter();
        let avg = self.avg();

        if loss > 0.05 {
            (Grade::Poor, "heavy packet loss")
        } else if loss > 0.01 {
            (Grade::Degraded, "intermittent packet loss")
        } else if jitter > Duration::from_millis(50) {
            (Grade::Degraded, "unstable latency")
        } else if avg > Duration::from_millis(300) {
            (Grade::Degraded, "very high latency")
        } else if loss > 0.0
            || jitter > Duration::from_millis(20)
            || avg > Duration::from_millis(150)
        {
            (Grade::Good, "stable with minor variance")
        } else {
            (Grade::Excellent, "stable, low latency")
        }
    }
}

/// Where a problem starts, judged by comparing the target against the local
/// router. Only the router is compared: it is the one hop whose replies are
/// trustworthy, while routers further out routinely deprioritise ICMP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The router itself is lossy or unstable: Wi-Fi or the LAN.
    Local,
    /// The router is clean, so the trouble is upstream of it.
    Upstream,
    /// The router never answered; nothing can be concluded.
    Unknown,
}

impl Origin {
    pub fn describe(self) -> &'static str {
        match self {
            Origin::Local => "starts at your local network (Wi-Fi or LAN)",
            Origin::Upstream => "starts beyond your router (ISP or remote side)",
            Origin::Unknown => "router doesn't answer ping, so it can't be located",
        }
    }
}

/// Fewer router samples than this and a single drop swings the loss figure
/// too far to blame anyone.
const MIN_ROUTER_SAMPLES: usize = 5;

/// Locates a problem with the target. Returns `None` when there is nothing
/// to locate (the target grades good or better) or too little evidence.
pub fn locate(target: &Tracker, router: &Tracker) -> Option<Origin> {
    if !matches!(target.verdict().0, Grade::Degraded | Grade::Poor) {
        return None;
    }
    if router.sent() < MIN_ROUTER_SAMPLES {
        return None;
    }
    if router.recv() == 0 {
        return Some(Origin::Unknown);
    }
    // Same loss and jitter thresholds the verdict uses. Router latency is
    // ignored: a busy router answers pings slowly without forwarding slowly.
    let unstable = router.loss() > 0.01 || router.jitter() > Duration::from_millis(50);
    Some(if unstable {
        Origin::Local
    } else {
        Origin::Upstream
    })
}

/// Why ICMP results don't reflect the path, judged against TCP connects to
/// the same host. Hosts and routers rate-limit, deprioritise or block ICMP,
/// so ping alone can condemn a path that carries real traffic fine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IcmpIssue {
    /// No echo replies at all, yet TCP connects succeed.
    Blocked,
    /// Echo replies are lossy or slow while TCP is clean.
    Deprioritised,
}

impl IcmpIssue {
    pub fn describe(self) -> &'static str {
        match self {
            IcmpIssue::Blocked => "this host doesn't answer ping",
            IcmpIssue::Deprioritised => "ping is deprioritised on this path",
        }
    }
}

/// TCP connects run at most once a second, so a few are all a short run
/// gets; a single clean handshake is still not enough to overrule ICMP.
const MIN_TCP_SAMPLES: usize = 3;

/// The kernel resends a lost SYN after about a second (Linux and macOS
/// both start at 1s), so a lost packet shows up as a slow connect rather
/// than a failed one. Anything this slow counts as a loss.
const SYN_RETRANSMIT: Duration = Duration::from_millis(900);

/// How sure pulse must be that TCP would have seen ICMP's loss rate, were it
/// real, before blaming ping instead of the path.
const CONFIDENCE: f64 = 0.95;

/// Decides whether bad ICMP results should be disregarded because TCP to the
/// same host is clean. Deliberately conservative: overruling ICMP hides a
/// problem, so it takes clean TCP that would have shown the problem — and
/// no sign of loss at the router, which is independent evidence of it.
pub fn icmp_misleading(
    icmp: &Tracker,
    tcp: &Tracker,
    router: Option<&Tracker>,
) -> Option<IcmpIssue> {
    if !matches!(icmp.verdict().0, Grade::Degraded | Grade::Poor) {
        return None;
    }
    let retransmitted = tcp
        .samples
        .iter()
        .any(|s| s.rtt.map_or(true, |r| r >= SYN_RETRANSMIT));
    if retransmitted || !matches!(tcp.verdict().0, Grade::Excellent | Grade::Good) {
        return None;
    }
    if tcp.sent() < tcp_samples_needed(icmp.loss()) {
        return None;
    }
    if icmp.recv() == 0 {
        // A host that never answers is ignoring ping, not losing packets:
        // real loss at the router would show as partial replies.
        return Some(IcmpIssue::Blocked);
    }
    if router.is_some_and(|r| r.sent() > 0 && r.loss() > 0.01) {
        return None;
    }
    Some(IcmpIssue::Deprioritised)
}

/// How many clean TCP connects it takes before ICMP's loss rate can be
/// called fake: if each packet were really lost with probability `loss`,
/// a run of n clean connects happens with probability (1 - loss)^n.
fn tcp_samples_needed(loss: f64) -> usize {
    if loss <= 0.0 || loss >= 1.0 {
        return MIN_TCP_SAMPLES;
    }
    let n = (1.0 - CONFIDENCE).ln() / (1.0 - loss).ln();
    (n.ceil() as usize).max(MIN_TCP_SAMPLES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Sample;

    fn track(rtt_ms: u64, sent: usize, lost: usize) -> Tracker {
        let mut t = Tracker::new();
        for i in 0..sent {
            t.add(if i < lost {
                Sample::lost(i)
            } else {
                Sample::reply(i, Duration::from_millis(rtt_ms))
            });
        }
        t
    }

    #[test]
    fn locates_problems() {
        let lossy = track(25, 20, 3);
        let healthy = track(25, 20, 0);
        assert_eq!(locate(&lossy, &track(2, 20, 0)), Some(Origin::Upstream));
        assert_eq!(locate(&lossy, &track(2, 20, 3)), Some(Origin::Local));
        assert_eq!(locate(&lossy, &track(2, 20, 20)), Some(Origin::Unknown));
        // Nothing to locate when the target is fine, even with a lossy router.
        assert_eq!(locate(&healthy, &track(2, 20, 3)), None);
        // Too few router samples to judge.
        assert_eq!(locate(&lossy, &track(2, 3, 0)), None);
    }

    #[test]
    fn slow_but_steady_router_is_not_blamed() {
        let lossy = track(25, 20, 3);
        assert_eq!(locate(&lossy, &track(400, 20, 0)), Some(Origin::Upstream));
    }

    #[test]
    fn overrules_icmp_only_when_tcp_is_clean() {
        let blocked = track(0, 10, 10);
        let lossy = track(25, 40, 10); // 25% loss needs 11 clean connects
        let slow = track(400, 20, 0); // latency-only problem, no loss
        let clean_tcp = |n| track(23, n, 0);
        assert_eq!(
            icmp_misleading(&blocked, &clean_tcp(3), None),
            Some(IcmpIssue::Blocked)
        );
        assert_eq!(
            icmp_misleading(&lossy, &clean_tcp(11), None),
            Some(IcmpIssue::Deprioritised)
        );
        assert_eq!(
            icmp_misleading(&slow, &clean_tcp(3), None),
            Some(IcmpIssue::Deprioritised)
        );
        // Too few connects to have seen 25% loss if it were real.
        assert_eq!(icmp_misleading(&lossy, &clean_tcp(9), None), None);
        // A failed connect, or a slow one (a resent SYN), means real loss.
        assert_eq!(icmp_misleading(&lossy, &track(23, 12, 1), None), None);
        let mut resent = clean_tcp(12);
        resent.add(Sample::reply(12, Duration::from_millis(1030)));
        assert_eq!(icmp_misleading(&lossy, &resent, None), None);
        // A lossy router is independent evidence the loss is real.
        let lossy_router = track(1, 20, 3);
        assert_eq!(
            icmp_misleading(&lossy, &clean_tcp(20), Some(&lossy_router)),
            None
        );
        // Nothing to explain away when ICMP is fine.
        assert_eq!(
            icmp_misleading(&track(25, 20, 0), &clean_tcp(5), None),
            None
        );
        // Too few connects to overrule anything.
        assert_eq!(icmp_misleading(&blocked, &clean_tcp(2), None), None);
        // TCP that is itself degraded can't vouch for the path.
        assert_eq!(icmp_misleading(&lossy, &track(400, 20, 0), None), None);
    }

    #[test]
    fn low_loss_needs_long_runs_to_overrule() {
        assert_eq!(tcp_samples_needed(0.0), MIN_TCP_SAMPLES);
        assert_eq!(tcp_samples_needed(1.0), MIN_TCP_SAMPLES);
        assert_eq!(tcp_samples_needed(0.25), 11);
        assert!(tcp_samples_needed(0.03) > 90);
    }
}
