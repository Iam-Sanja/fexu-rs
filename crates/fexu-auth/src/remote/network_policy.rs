//! Conservative address admission for future provider HTTP transport.
//! This does not resolve DNS or open sockets.

use crate::error::AuthError;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

// Reject special-use networks conservatively, including entire ranges
// containing a few globally reachable special-purpose assignments.
fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113))
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    // Only global-unicast space; exclude special-purpose, documentation
    // and transition allocations. This also excludes mapped IPv4 and NAT64.
    (a & 0xe000) == 0x2000
        && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8))
        && a != 0x2002
        && a != 0x3ffe
        && !(a == 0x3fff && b < 0x1000)
}

#[allow(dead_code)]
fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

// Reject the entire answer if any candidate is unsafe. The caller must
// connect only to these checked addresses, never resolve the name again.
#[allow(dead_code)]
pub(super) fn check_addresses(addresses: &[IpAddr]) -> Result<(), AuthError> {
    if addresses.is_empty() || !addresses.iter().copied().all(public_address) {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_special_use_addresses() {
        for value in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.0.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:8.8.8.8",
            "64:ff9b::a00:1",
            "2001::1",
            "2001:db8::1",
            "2002::1",
            "3ffe::1",
            "3fff::1",
            "fc00::1",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(check_addresses(&[value.parse().unwrap()]).is_err());
        }
    }

    #[test]
    fn rejects_empty_or_mixed_answers() {
        let v4 = "8.8.8.8".parse().unwrap();
        let v6 = "2606:4700::1111".parse().unwrap();
        let private = "127.0.0.1".parse().unwrap();
        assert!(check_addresses(&[v4, v6]).is_ok());
        assert!(check_addresses(&[]).is_err());
        assert!(check_addresses(&[v4, private]).is_err());
        assert!(check_addresses(&[private, v6]).is_err());
    }
}
