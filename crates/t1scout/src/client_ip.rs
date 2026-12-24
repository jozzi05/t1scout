//! Client address: the TCP peer, or `X-Forwarded-For` behind a configured trusted proxy.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;

use axum::http::HeaderMap;
use ipnet::{IpNet, Ipv4Net};

use crate::config::ENV_TRUSTED_PROXIES;

/// Maximum `X-Forwarded-For` hops walked for a trusted peer. Past this, fall back to the peer.
pub(crate) const MAX_FORWARDED_HOPS: usize = 32;

/// Canonical client address used in logs and later auth throttling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClientIp(IpAddr);

impl ClientIp {
    pub fn addr(self) -> IpAddr {
        self.0
    }

    pub fn key(self) -> ClientKey {
        ClientKey::from_ip(self.0)
    }
}

impl fmt::Display for ClientIp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Rate-limit key: exact IPv4, or the IPv6 `/64` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClientKey {
    V4(Ipv4Addr),
    V6(u64),
}

impl ClientKey {
    pub fn from_ip(ip: IpAddr) -> Self {
        match ip.to_canonical() {
            IpAddr::V4(v4) => Self::V4(v4),
            IpAddr::V6(v6) => {
                let mut prefix = [0u8; 8];
                if let Some(src) = v6.octets().get(..8) {
                    prefix.copy_from_slice(src);
                }
                Self::V6(u64::from_be_bytes(prefix))
            }
        }
    }
}

/// Trusted reverse-proxy addresses and networks. Empty means forwarding headers are ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedProxies {
    nets: Vec<IpNet>,
}

impl TrustedProxies {
    pub fn is_empty(&self) -> bool {
        self.nets.is_empty()
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.nets.iter().any(|net| net.contains(&ip))
    }

    pub fn resolve(&self, peer: IpAddr, headers: &HeaderMap) -> ClientIp {
        let peer = peer.to_canonical();
        if !self.contains(peer) {
            ClientIp(peer)
        } else {
            ClientIp(walk_forwarded_for(self, peer, headers))
        }
    }
}

impl fmt::Display for TrustedProxies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.nets.is_empty() {
            f.write_str("off")
        } else {
            f.write_str(
                &self
                    .nets
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            )
        }
    }
}

impl FromStr for TrustedProxies {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        parse_trusted_proxies(value)
            .map_err(|token| format!("invalid {ENV_TRUSTED_PROXIES} token {token:?}"))
    }
}

pub(crate) fn parse_trusted_proxies(value: &str) -> Result<TrustedProxies, String> {
    if value.trim().is_empty() {
        return Ok(TrustedProxies::default());
    }
    let mut nets = Vec::new();
    for token in value.split(',').map(str::trim) {
        if token.is_empty() {
            return Err(token.to_owned());
        }
        nets.push(parse_proxy_token(token).ok_or_else(|| token.to_owned())?);
    }
    Ok(TrustedProxies { nets })
}

fn parse_proxy_token(token: &str) -> Option<IpNet> {
    if let Ok(ip) = token.parse::<IpAddr>() {
        return Some(IpNet::from(ip.to_canonical()));
    }
    let (addr, prefix) = token.split_once('/')?;
    let ip: IpAddr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if let IpAddr::V6(v6) = ip
        && let Some(v4) = v6.to_ipv4_mapped()
    {
        let v4_prefix = prefix.checked_sub(96)?;
        return Ipv4Net::new(v4, v4_prefix)
            .ok()
            .map(|net| IpNet::V4(net.trunc()));
    }
    IpNet::new(ip, prefix).ok().map(|net| net.trunc())
}

fn walk_forwarded_for(trusted: &TrustedProxies, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    let mut seen = 0usize;
    for value in headers.get_all("x-forwarded-for").iter().rev() {
        for hop in value.as_bytes().rsplit(|byte| *byte == b',') {
            seen = seen.saturating_add(1);
            if seen > MAX_FORWARDED_HOPS {
                return peer;
            }
            let Some(ip) = std::str::from_utf8(hop.trim_ascii())
                .ok()
                .and_then(parse_hop)
            else {
                return peer;
            };
            if !trusted.contains(ip) {
                return ip;
            }
        }
    }
    peer
}

pub(crate) fn parse_hop(hop: &str) -> Option<IpAddr> {
    if hop.is_empty() || hop.eq_ignore_ascii_case("unknown") || hop.contains('%') {
        return None;
    }
    if let Some(rest) = hop.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        if !after.is_empty() {
            let port = after.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        return addr
            .parse::<Ipv6Addr>()
            .ok()
            .map(|ip| IpAddr::V6(ip).to_canonical());
    }
    hop.parse::<IpAddr>()
        .ok()
        .or_else(|| hop.parse::<SocketAddr>().ok().map(|sock| sock.ip()))
        .map(|ip| ip.to_canonical())
}

/// Loopback, RFC 1918, IPv6 ULA, or link-local: where a reverse proxy or Docker bridge sits.
pub(crate) fn is_local_proxy_peer(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};

    use super::*;

    fn ip(value: &str) -> IpAddr {
        value.parse().expect("addr")
    }
    fn proxies(value: &str) -> TrustedProxies {
        parse_trusted_proxies(value).expect("trusted proxies")
    }
    fn xff(lines: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for line in lines {
            headers.append(
                "x-forwarded-for",
                HeaderValue::from_str(line).expect("header"),
            );
        }
        headers
    }

    #[test]
    fn client_key_canonicalises_and_keys_ipv6_by_64() {
        let a = ClientKey::from_ip(ip("2001:db8:1:2:aaaa::1"));
        assert_eq!(a, ClientKey::from_ip(ip("2001:db8:1:2:bbbb::2")));
        assert_ne!(
            ClientKey::from_ip(ip("2001:db8:1:2::1")),
            ClientKey::from_ip(ip("2001:db8:1:3::1"))
        );
        let mapped = ip("::ffff:192.0.2.10");
        assert_eq!(
            ClientKey::from_ip(mapped),
            ClientKey::V4(Ipv4Addr::new(192, 0, 2, 10))
        );
        let trusted = proxies("192.0.2.0/24");
        assert!(trusted.contains(mapped));
        assert_eq!(
            trusted.resolve(mapped, &xff(&["198.51.100.7"])).addr(),
            ip("198.51.100.7")
        );
    }

    #[test]
    fn forwarded_for_walk_and_proxy_list_parsing() {
        let t = proxies("192.0.2.1,192.0.2.2");
        assert_eq!(
            t.resolve(ip("192.0.2.1"), &xff(&["198.51.100.1, 192.0.2.2"]))
                .addr(),
            ip("198.51.100.1")
        );
        assert_eq!(
            t.resolve(ip("192.0.2.1"), &xff(&["not-an-ip"])).addr(),
            ip("192.0.2.1")
        );
        assert_eq!(
            t.resolve(ip("203.0.113.10"), &xff(&["198.51.100.1"]))
                .addr(),
            ip("203.0.113.10")
        );
        let n = proxies("192.0.2.0/24");
        assert_eq!(
            n.resolve(ip("192.0.2.1"), &xff(&["192.0.2.8, 192.0.2.9"]))
                .addr(),
            ip("192.0.2.1")
        );
        let one = proxies("192.0.2.1");
        assert_eq!(
            one.resolve(
                ip("192.0.2.1"),
                &xff(&["198.51.100.1", "198.51.100.2, 192.0.2.1"])
            )
            .addr(),
            ip("198.51.100.2")
        );
        assert_eq!(parse_hop("[2001:db8::1]"), Some(ip("2001:db8::1")));
        assert_eq!(parse_hop("[2001:db8::1]:443"), Some(ip("2001:db8::1")));
        assert_eq!(parse_hop("fe80::1%eth0"), None);
        assert_eq!(parse_hop("unknown"), None);
        assert_eq!(parse_hop("198.51.100.7:443"), Some(ip("198.51.100.7")));
        assert_eq!(parse_hop("::ffff:198.51.100.7"), Some(ip("198.51.100.7")));
        let parsed = proxies("192.0.2.10, 192.0.2.10/24, 2001:db8::1");
        assert!(parsed.contains(ip("192.0.2.200")));
        assert_eq!(
            parsed.to_string(),
            "192.0.2.10/32,192.0.2.0/24,2001:db8::1/128"
        );
        assert_eq!(
            one.resolve(ip("192.0.2.1"), &HeaderMap::new()).addr(),
            ip("192.0.2.1")
        );
        assert_eq!(
            one.resolve(ip("192.0.2.1"), &xff(&["unknown"])).addr(),
            ip("192.0.2.1")
        );
        assert_eq!(
            one.resolve(ip("192.0.2.1"), &xff(&["198.51.100.7:443"]))
                .addr(),
            ip("198.51.100.7")
        );
        assert_eq!(
            one.resolve(ip("192.0.2.1"), &xff(&["::ffff:198.51.100.7"]))
                .addr(),
            ip("198.51.100.7")
        );
    }

    #[test]
    fn non_utf8_hop_does_not_discard_later_hops() {
        let trusted = proxies("192.0.2.1");
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_bytes(b"\xff, 198.51.100.7").expect("obs-text"),
        );
        assert_eq!(
            trusted.resolve(ip("192.0.2.1"), &headers).addr(),
            ip("198.51.100.7")
        );
    }

    #[test]
    fn forwarded_hop_cap_falls_back_to_peer() {
        let trusted = proxies("192.0.2.1");
        let mut hops = vec!["192.0.2.1"; MAX_FORWARDED_HOPS];
        hops.insert(0, "198.51.100.7");
        let over = hops.join(", ");
        assert_eq!(
            trusted.resolve(ip("192.0.2.1"), &xff(&[&over])).addr(),
            ip("192.0.2.1")
        );
        hops.remove(1);
        let at_cap = hops.join(", ");
        assert_eq!(
            trusted.resolve(ip("192.0.2.1"), &xff(&[&at_cap])).addr(),
            ip("198.51.100.7")
        );
        let commas = ",".repeat(10_000);
        assert_eq!(
            TrustedProxies::default()
                .resolve(ip("203.0.113.10"), &xff(&[&commas]))
                .addr(),
            ip("203.0.113.10")
        );
    }

    #[test]
    fn ipv4_mapped_cidr_matches_ipv4_peer() {
        let mapped = proxies("::ffff:192.0.2.0/120");
        assert!(mapped.contains(ip("192.0.2.10")));
        assert_eq!(mapped.to_string(), "192.0.2.0/24");
        assert!(parse_trusted_proxies("::ffff:192.0.2.0/64").is_err());
    }
}
