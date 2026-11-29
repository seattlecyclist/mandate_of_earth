//! Cloudflare's published edge ranges (https://www.cloudflare.com/ips/). Used only to decide whether the hop the
//! trusted proxy saw was Cloudflare, in which case `CF-Connecting-IP` names the visitor. Update when Cloudflare does.

use std::net::IpAddr;

const V4: &[(&str, u8)] = &[
    ("173.245.48.0", 20),
    ("103.21.244.0", 22),
    ("103.22.200.0", 22),
    ("103.31.4.0", 22),
    ("141.101.64.0", 18),
    ("108.162.192.0", 18),
    ("190.93.240.0", 20),
    ("188.114.96.0", 20),
    ("197.234.240.0", 22),
    ("198.41.128.0", 17),
    ("162.158.0.0", 15),
    ("104.16.0.0", 13),
    ("104.24.0.0", 14),
    ("172.64.0.0", 13),
    ("131.0.72.0", 22),
];
const V6: &[(&str, u8)] = &[
    ("2400:cb00::", 32),
    ("2606:4700::", 32),
    ("2803:f800::", 32),
    ("2405:b500::", 32),
    ("2405:8100::", 32),
    ("2a06:98c0::", 29),
    ("2c0f:f248::", 32),
];

fn within(ip: u128, net: u128, bits: u8, width: u8) -> bool {
    let shift = u32::from(width - bits);
    ip >> shift == net >> shift
}

/// Is `ip` an address Cloudflare connects from?
pub fn is_cloudflare(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => V4.iter().any(|(n, b)| {
            n.parse::<std::net::Ipv4Addr>()
                .is_ok_and(|n| within(u32::from(a).into(), u32::from(n).into(), *b, 32))
        }),
        IpAddr::V6(a) => V6.iter().any(|(n, b)| {
            n.parse::<std::net::Ipv6Addr>()
                .is_ok_and(|n| within(a.into(), n.into(), *b, 128))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_of_ranges() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(is_cloudflare(ip("104.16.0.1")));
        assert!(is_cloudflare(ip("104.23.255.255")));
        assert!(!is_cloudflare(ip("104.15.255.255")));
        assert!(is_cloudflare(ip("162.159.1.1")));
        assert!(is_cloudflare(ip("2606:4700::1")));
        assert!(!is_cloudflare(ip("2606:4701::1")));
        assert!(!is_cloudflare(ip("172.18.0.1")));
        assert!(!is_cloudflare(ip("8.8.8.8")));
    }
}
