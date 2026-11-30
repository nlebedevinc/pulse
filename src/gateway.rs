//! Finds the IPv4 default gateway — the router between this machine and the
//! rest of the network — straight from the kernel's routing table, without
//! spawning `route`/`ip` or pulling in a crate.

use std::net::{IpAddr, Ipv4Addr};

/// The default IPv4 gateway, if the system has one. A default route without
/// a gateway (point-to-point VPN interfaces, for example) yields `None`.
pub fn default_v4() -> Option<Ipv4Addr> {
    imp::default_v4()
}

/// Whether traffic to `ip` plausibly crosses the default gateway. Loopback,
/// private and link-local targets are usually reached directly on the LAN,
/// so comparing them against the router would point the blame wrongly.
pub fn routed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified())
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            let unique_local = first & 0xfe00 == 0xfc00;
            let link_local = first & 0xffc0 == 0xfe80;
            !(v6.is_loopback() || v6.is_unspecified() || unique_local || link_local)
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod imp {
    pub fn default_v4() -> Option<std::net::Ipv4Addr> {
        None
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::net::Ipv4Addr;

    const RTF_UP: u32 = 0x1;
    const RTF_GATEWAY: u32 = 0x2;

    pub fn default_v4() -> Option<Ipv4Addr> {
        parse(&std::fs::read_to_string("/proc/net/route").ok()?)
    }

    /// Picks the lowest-metric default route out of /proc/net/route, whose
    /// addresses are hex in host byte order.
    pub(super) fn parse(table: &str) -> Option<Ipv4Addr> {
        table
            .lines()
            .skip(1)
            .filter_map(|line| {
                let f: Vec<&str> = line.split_whitespace().collect();
                let hex = |i: usize| u32::from_str_radix(f.get(i)?, 16).ok();
                let (dst, gw, flags, metric, mask) = (hex(1)?, hex(2)?, hex(3)?, hex(6)?, hex(7)?);
                let default =
                    dst == 0 && mask == 0 && flags & (RTF_UP | RTF_GATEWAY) == RTF_UP | RTF_GATEWAY;
                default.then(|| (metric, Ipv4Addr::from(gw.to_ne_bytes())))
            })
            .min_by_key(|&(metric, _)| metric)
            .map(|(_, gw)| gw)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::mem::size_of;
    use std::net::Ipv4Addr;
    use std::ptr;

    // From <net/route.h>; libc doesn't export these for Apple targets.
    const RTF_GATEWAY: i32 = 0x2;
    const RTF_IFSCOPE: i32 = 0x100_0000;
    const RTA_DST: i32 = 0x1;
    const RTA_GATEWAY: i32 = 0x2;
    const RTA_NETMASK: i32 = 0x4;

    pub fn default_v4() -> Option<Ipv4Addr> {
        // Ask for every IPv4 route that goes through a gateway.
        let mut mib = [
            libc::CTL_NET,
            libc::PF_ROUTE,
            0,
            libc::AF_INET,
            libc::NET_RT_FLAGS,
            RTF_GATEWAY,
        ];
        let mut len = 0usize;
        // SAFETY: a null buffer asks sysctl for the size it needs.
        let r = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                ptr::null_mut(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        };
        if r != 0 {
            return None;
        }
        // Routes can be added between the two calls; leave some headroom.
        let mut buf = vec![0u8; len + len / 2];
        len = buf.len();
        // SAFETY: buf is valid for len bytes, and sysctl writes at most that.
        let r = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                buf.as_mut_ptr().cast(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        };
        if r != 0 {
            return None;
        }
        buf.truncate(len);
        parse(&buf)
    }

    /// Walks the rt_msghdr records and returns the gateway of the unscoped
    /// default route (destination and netmask both 0.0.0.0).
    pub(super) fn parse(buf: &[u8]) -> Option<Ipv4Addr> {
        let hdr = size_of::<libc::rt_msghdr>();
        let mut off = 0;
        while off + hdr <= buf.len() {
            // SAFETY: at least hdr bytes remain; the read tolerates misalignment.
            let rtm: libc::rt_msghdr = unsafe { ptr::read_unaligned(buf[off..].as_ptr().cast()) };
            let len = rtm.rtm_msglen as usize;
            if len < hdr || off + len > buf.len() {
                return None;
            }
            let msg = &buf[off..off + len];
            off += len;

            // Scoped routes are per-interface alternatives, not the default.
            if rtm.rtm_flags & RTF_IFSCOPE != 0 {
                continue;
            }
            let (mut dst, mut gw, mut mask) = (None, None, Some(Ipv4Addr::UNSPECIFIED));
            let mut p = hdr;
            for bit in [RTA_DST, RTA_GATEWAY, RTA_NETMASK] {
                if rtm.rtm_addrs & bit == 0 {
                    continue;
                }
                let sa = msg.get(p..)?;
                let sa_len = *sa.first()? as usize;
                let addr = sockaddr_v4(sa, sa_len);
                match bit {
                    RTA_DST => dst = addr,
                    RTA_GATEWAY => gw = addr,
                    _ => mask = addr,
                }
                // Sockaddrs are padded to 4 bytes; a zero length still takes 4.
                p += if sa_len == 0 { 4 } else { (sa_len + 3) & !3 };
            }
            if dst == Some(Ipv4Addr::UNSPECIFIED) && mask == Some(Ipv4Addr::UNSPECIFIED) {
                if let Some(gw) = gw {
                    return Some(gw);
                }
            }
        }
        None
    }

    /// Reads the address out of a sockaddr_in. The kernel trims trailing zero
    /// bytes from netmasks (and may from 0.0.0.0), so missing bytes are zero.
    fn sockaddr_v4(sa: &[u8], sa_len: usize) -> Option<Ipv4Addr> {
        // A trimmed sockaddr may carry no family byte at all; only a present,
        // non-IPv4 family (e.g. a link-layer gateway) disqualifies it.
        if sa_len >= 2 && sa[1] as i32 != libc::AF_INET {
            return None;
        }
        let mut ip = [0u8; 4];
        for (i, b) in ip.iter_mut().enumerate() {
            if 4 + i < sa_len {
                *b = *sa.get(4 + i)?;
            }
        }
        Some(Ipv4Addr::from(ip))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn picks_lowest_metric_default_route() {
        let table = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
wlan0\t00000000\t0104A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0
eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0
eth0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0
";
        // Little-endian hosts store 192.168.1.1 as 0101A8C0.
        if cfg!(target_endian = "little") {
            assert_eq!(super::imp::parse(table), Some([192, 168, 1, 1].into()));
        }
    }

    #[test]
    fn only_routed_targets_are_compared() {
        use super::routed;
        for lan in [
            "127.0.0.1",
            "192.168.1.20",
            "10.0.0.5",
            "169.254.1.1",
            "::1",
            "fe80::1",
            "fd00::1",
        ] {
            assert!(!routed(lan.parse().unwrap()), "{lan}");
        }
        for wan in ["1.1.1.1", "142.250.217.238", "2606:4700:4700::1111"] {
            assert!(routed(wan.parse().unwrap()), "{wan}");
        }
    }

    #[test]
    fn finds_a_gateway_on_this_machine() {
        // Not an assertion: CI runners may have no default route. Prints for
        // a manual sanity check against `route -n get default` / `ip route`.
        eprintln!("default gateway: {:?}", super::default_v4());
    }
}
