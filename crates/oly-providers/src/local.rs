//! Ollama and LM Studio discovery (HUB-02, plan §6, threat model S-16).
//!
//! Both are reached through their OpenAI-compatible `/v1` API (plan §4, ADR-09):
//! Ollama accepts `stream_options.include_usage`, `max_tokens` and streams
//! reasoning as `delta.reasoning`, so its native `/api/chat` would add a fourth
//! format for nothing. The native `/api/version` is only used to recognise Ollama.

use std::net::IpAddr;
use std::time::Duration;

use oly_domain::Vendor;
use serde_json::Value;

use crate::base_url::{BaseUrl, BaseUrlError};
use crate::http;

const PROBE_TIMEOUT: Duration = Duration::from_millis(1_500);
const PROBE_BODY: usize = 64 * 1024;

/// Who owns the listening socket (decision D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketOwner {
    /// Same OS user as this process (Linux): connect without asking.
    SameUser,
    /// Another OS user (this UID) listens there: `detected`, the owner confirms
    /// with `provider.test`, and the confirmation holds only for this UID.
    OtherUser(u32),
    /// Not verifiable (Windows, macOS, a host name, a non-loopback address): `detected`.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalServer {
    pub vendor: Vendor,
    /// The OpenAI-compatible base, e.g. `http://127.0.0.1:11434/v1`.
    pub base_url: BaseUrl,
    pub owner: SocketOwner,
}

/// Probes Ollama (`127.0.0.1`/`[::1]`:11434) and LM Studio (:1234) in parallel,
/// literals only (no `localhost` lookup, no LAN scan), 1.5 s each. One result per
/// vendor, IPv4 first.
pub async fn detect_local() -> Vec<LocalServer> {
    let probes = [
        (Vendor::Ollama, "127.0.0.1", 11434),
        (Vendor::Ollama, "::1", 11434),
        (Vendor::Lmstudio, "127.0.0.1", 1234),
        (Vendor::Lmstudio, "::1", 1234),
    ];
    let found = futures_util::future::join_all(probes.map(|(v, h, p)| probe_local(v, h, p))).await;
    let mut out: Vec<LocalServer> = Vec::new();
    for s in found.into_iter().flatten().flatten() {
        if !out.iter().any(|o| o.vendor == s.vendor) {
            out.push(s);
        }
    }
    out
}

/// Probes one server (also the manual "host and port" of `provider.detect_local`).
/// `Err` when the address breaks the [`BaseUrl`] rules; `Ok(None)` when nothing
/// that looks like `vendor` answers.
pub async fn probe_local(
    vendor: Vendor,
    host: &str,
    port: u16,
) -> Result<Option<LocalServer>, BaseUrlError> {
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let root = BaseUrl::parse(&format!("http://{host}:{port}"))?;
    let base = BaseUrl::parse(&format!("http://{host}:{port}/v1"))?;
    let url = match vendor {
        Vendor::Ollama => root.join(&["api", "version"]),
        Vendor::Lmstudio => base.join(&["models"]),
        _ => return Ok(None),
    };
    let Ok(client) = http::client(&base, PROBE_TIMEOUT, Default::default()) else {
        return Ok(None);
    };
    let looks_right = tokio::time::timeout(PROBE_TIMEOUT, async {
        let mut r = client.get(url).send().await.ok()?;
        if !r.status().is_success() {
            return None;
        }
        let body = http::read_capped(&mut r, PROBE_BODY, None).await.ok()?;
        let v: Value = serde_json::from_slice(&body).ok()?;
        Some(match vendor {
            Vendor::Ollama => v["version"].is_string(),
            _ => v.get("data").is_some(),
        })
    })
    .await;
    if looks_right != Ok(Some(true)) {
        return Ok(None);
    }
    let owner = base
        .loopback_ip()
        .map_or(SocketOwner::Unknown, |ip| socket_owner(ip, port));
    Ok(Some(LocalServer {
        vendor,
        base_url: base,
        owner,
    }))
}

/// Owner of the server behind a local base URL, checked again before each turn:
/// another user may have taken the port since detection (D6).
pub fn socket_owner_of(base_url: &BaseUrl) -> SocketOwner {
    match (base_url.loopback_ip(), base_url.port()) {
        (Some(ip), Some(port)) => socket_owner(ip, port),
        _ => SocketOwner::Unknown,
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn socket_owner(ip: IpAddr, port: u16) -> SocketOwner {
    // Real UID from `/proc/self/status` (no libc, no unsafe). Not the owner of
    // `/proc/self`: after `PR_SET_DUMPABLE 0` (the hosts set it, req. 25) that is root.
    let me = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|st| {
            st.lines()
                .find_map(|l| l.strip_prefix("Uid:"))?
                .split_whitespace()
                .next()?
                .parse::<u32>()
                .ok()
        });
    let Some(me) = me else {
        return SocketOwner::Unknown;
    };
    let mut uids = Vec::new();
    for (path, v6) in [("/proc/net/tcp", false), ("/proc/net/tcp6", true)] {
        if let Ok(table) = std::fs::read_to_string(path) {
            uids.extend(listener_uids(&table, v6, ip, port));
        }
    }
    owner_of(me, &uids)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn socket_owner(_ip: IpAddr, _port: u16) -> SocketOwner {
    SocketOwner::Unknown // D6: Windows asks once; macOS is not an M1 target.
}

/// Every listener must be ours; none found (another namespace, a race) is unknown.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn owner_of(me: u32, uids: &[u32]) -> SocketOwner {
    match uids {
        [] => SocketOwner::Unknown,
        u if u.iter().all(|&x| x == me) => SocketOwner::SameUser,
        u => SocketOwner::OtherUser(u.iter().copied().find(|&x| x != me).unwrap_or(me)),
    }
}

/// UIDs of the `LISTEN` sockets in a `/proc/net/tcp{,6}` table that accept
/// connections to `ip:port`: bound to it exactly, or to the wildcard (`[::]` is
/// counted for IPv4 too, since a dual-stack socket takes both).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn listener_uids(table: &str, v6: bool, ip: IpAddr, port: u16) -> Vec<u32> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            // sl local_address rem_address st tx:rx tr:when retrnsmt uid timeout inode
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 || f[3] != "0A" {
                return None;
            }
            let (addr, p) = f[1].split_once(':')?;
            if u16::from_str_radix(p, 16).ok()? != port {
                return None;
            }
            let bound = proc_addr(addr, v6)?;
            let bound = match bound {
                IpAddr::V6(b) => b.to_ipv4_mapped().map_or(bound, IpAddr::V4),
                b => b,
            };
            let serves = bound == ip || bound.is_unspecified() && (bound.is_ipv6() || ip.is_ipv4());
            if serves { f[7].parse().ok() } else { None }
        })
        .collect()
}

/// `/proc` prints the address as 32-bit words in host byte order.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn proc_addr(hex: &str, v6: bool) -> Option<IpAddr> {
    if hex.len() != if v6 { 32 } else { 8 } {
        return None;
    }
    let mut bytes = Vec::with_capacity(16);
    for i in (0..hex.len()).step_by(8) {
        bytes.extend(
            u32::from_str_radix(hex.get(i..i + 8)?, 16)
                .ok()?
                .to_ne_bytes(),
        );
    }
    Some(match <[u8; 16]>::try_from(bytes.as_slice()) {
        Ok(b) => IpAddr::from(b),
        Err(_) => IpAddr::from(<[u8; 4]>::try_from(bytes.as_slice()).ok()?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(b: [u8; 4]) -> String {
        format!("{:08X}", u32::from_ne_bytes(b))
    }

    fn row(addr: &str, port: u16, state: &str, uid: u32) -> String {
        format!(
            "   0: {addr}:{port:04X} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000 {uid:>5} 0 12345 1"
        )
    }

    #[test]
    fn proc_table_owner() {
        let lo = word([127, 0, 0, 1]);
        let any = word([0, 0, 0, 0]);
        let header = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode";
        let table = [
            header.to_owned(),
            row(&lo, 11434, "0A", 1000),
            row(&lo, 11434, "01", 2000), // established, not a listener
            row(&any, 1234, "0A", 977),
            row(&lo, 8080, "0A", 3000),
        ]
        .join("\n");
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(listener_uids(&table, false, ip, 11434), vec![1000]);
        assert_eq!(listener_uids(&table, false, ip, 1234), vec![977]);
        assert!(listener_uids(&table, false, ip, 9999).is_empty());
        assert_eq!(owner_of(1000, &[1000]), SocketOwner::SameUser);
        assert_eq!(owner_of(1000, &[977]), SocketOwner::OtherUser(977));
        assert_eq!(owner_of(1000, &[1000, 977]), SocketOwner::OtherUser(977));
        assert_eq!(owner_of(1000, &[]), SocketOwner::Unknown);

        let v6_lo: String = [[0; 4], [0; 4], [0; 4], [0, 0, 0, 1]].map(word).concat();
        let v6_any = "0".repeat(32);
        let t6 = [
            header.to_owned(),
            row(&v6_lo, 11434, "0A", 1000),
            row(&v6_any, 1234, "0A", 977),
        ]
        .join("\n");
        assert_eq!(
            listener_uids(&t6, true, "::1".parse().unwrap(), 11434),
            vec![1000]
        );
        // `[::]` takes IPv4 too (dual stack).
        assert_eq!(listener_uids(&t6, true, ip, 1234), vec![977]);
        assert!(listener_uids(&t6, true, ip, 11434).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn own_listener_is_same_user() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert_eq!(
            socket_owner("127.0.0.1".parse().unwrap(), port),
            SocketOwner::SameUser
        );
    }
}
