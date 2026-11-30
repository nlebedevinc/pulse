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
}
