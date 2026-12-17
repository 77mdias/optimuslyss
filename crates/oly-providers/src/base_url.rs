//! Base URL rules and the anti-rebinding resolver (threat model S-11, req. 9 and 12).

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// A provider base URL that passed [`BaseUrl::parse`]: `https`, or `http` to a
/// loopback or private host (D-3); no userinfo, query or fragment; never link-local.
/// Includes the API version path (`https://api.openai.com/v1`), like the vendors' SDKs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseUrl(Url);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BaseUrlError {
    Malformed,
    /// Only `https` and `http`.
    Scheme,
    /// `user:pass@`, `?query` or `#fragment`: the base URL is stored in clear.
    CredentialsOrQuery,
    /// Link-local (cloud metadata), unspecified, multicast or broadcast address.
    ForbiddenAddress,
    /// `http` to a public address: the key would travel in clear.
    PlainHttpToPublic,
}

impl std::fmt::Display for BaseUrlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Malformed => "not a valid URL",
            Self::Scheme => "only https and http URLs are accepted",
            Self::CredentialsOrQuery => "the URL must not carry credentials, a query or a fragment",
            Self::ForbiddenAddress => "link-local and reserved addresses are refused",
            Self::PlainHttpToPublic => {
                "plain http is only accepted for loopback and private addresses"
            }
        })
    }
}

impl std::error::Error for BaseUrlError {}

impl BaseUrl {
    pub fn parse(s: &str) -> Result<Self, BaseUrlError> {
        let url = Url::parse(s.trim()).map_err(|_| BaseUrlError::Malformed)?;
        let http = match url.scheme() {
            "https" => false,
            "http" => true,
            _ => return Err(BaseUrlError::Scheme),
        };
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(BaseUrlError::CredentialsOrQuery);
        }
        let ip = match url.host() {
            Some(url::Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
            Some(url::Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
            Some(url::Host::Domain(_)) => None,
            None => return Err(BaseUrlError::Malformed),
        };
        if let Some(ip) = ip {
            match classify(ip) {
                None => return Err(BaseUrlError::ForbiddenAddress),
                Some(AddrClass::Public) if http => {
                    return Err(BaseUrlError::PlainHttpToPublic);
                }
                _ => {}
            }
        }
        // A host name over http is checked when it resolves (GuardedResolver).
        let mut url = url;
        if url.path().ends_with('/') && url.path() != "/" {
            let trimmed = url.path().trim_end_matches('/').to_owned();
            url.set_path(&trimmed);
        }
        Ok(Self(url))
    }

    /// Plain `http`: the interface shows the D-3 warning.
    pub fn is_plain_http(&self) -> bool {
        self.0.scheme() == "http"
    }

    /// `scheme://host:port`, the `bound_origin` the key is sealed to (S-05, S-12).
    pub fn origin(&self) -> String {
        self.0.origin().ascii_serialization()
    }

    /// Host only, for error `params` (never the full URL).
    pub fn host(&self) -> &str {
        self.0.host_str().unwrap_or_default()
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str().trim_end_matches('/')
    }

    /// Appends path segments, percent-encoding each one (a model id cannot climb out).
    pub(crate) fn join(&self, segments: &[&str]) -> Url {
        let mut url = self.0.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(segments);
        }
        url
    }

    /// Class of an IP-literal host; `None` for a host name (known after it resolves).
    pub fn ip_class(&self) -> Option<AddrClass> {
        match self.0.host()? {
            url::Host::Ipv4(ip) => classify(IpAddr::V4(ip)),
            url::Host::Ipv6(ip) => classify(IpAddr::V6(ip)),
            url::Host::Domain(_) => None,
        }
    }

    pub(crate) fn port(&self) -> Option<u16> {
        self.0.port_or_known_default()
    }

    /// Loopback IP literal, for the socket-owner check of local servers.
    pub(crate) fn loopback_ip(&self) -> Option<IpAddr> {
        match self.0.host()? {
            url::Host::Ipv4(ip) if ip.is_loopback() => Some(IpAddr::V4(ip)),
            url::Host::Ipv6(ip) if ip.is_loopback() => Some(IpAddr::V6(ip)),
            _ => None,
        }
    }
}

impl std::fmt::Display for BaseUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where a provider's host points. Recorded when the provider is added and given
/// back in `ProviderConfig::address_class`, so a name cannot later move to another
/// class (DNS rebinding, S-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddrClass {
    Public,
    /// RFC 1918, `fc00::/7`.
    Private,
    Loopback,
}

/// `None`: never connect (link-local, unspecified, multicast, broadcast,
/// IPv4-compatible IPv6).
pub(crate) fn classify(ip: IpAddr) -> Option<AddrClass> {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.octets()[0] == 0
            {
                None
            } else if v4.is_loopback() {
                Some(AddrClass::Loopback)
            } else if v4.is_private() {
                Some(AddrClass::Private)
            } else {
                Some(AddrClass::Public)
            }
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return classify(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            // NAT64 (64:ff9b::/96) reaches the embedded IPv4 address.
            if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [a, b] = seg[6].to_be_bytes();
                let [c, d] = seg[7].to_be_bytes();
                return classify(IpAddr::from([a, b, c, d]));
            }
            if v6.is_loopback() {
                Some(AddrClass::Loopback)
            } else if v6.is_unicast_link_local()
                || v6.is_unspecified()
                || v6.is_multicast()
                || seg[..6] == [0; 6]
            {
                None // `::a.b.c.d` (IPv4-compatible) is deprecated: refuse rather than guess
            } else if v6.is_unique_local() {
                Some(AddrClass::Private)
            } else {
                Some(AddrClass::Public)
            }
        }
    }
}

/// Resolver of one provider: refuses forbidden addresses, public addresses for
/// `http`, answers that mix classes, and any answer whose class differs from the
/// pinned one: the class recorded when the provider was added, or else the first
/// answer (DNS rebinding of a name onto loopback or the LAN).
pub(crate) struct GuardedResolver {
    plain_http: bool,
    pinned: Arc<OnceLock<AddrClass>>,
}

impl GuardedResolver {
    pub(crate) fn new(plain_http: bool, pinned: Arc<OnceLock<AddrClass>>) -> Self {
        Self { plain_http, pinned }
    }
}

impl Resolve for GuardedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let plain_http = self.plain_http;
        let pinned = self.pinned.clone();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            check_addrs(&addrs, plain_http, &pinned)?;
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

pub(crate) fn check_addrs(
    addrs: &[SocketAddr],
    plain_http: bool,
    pinned: &OnceLock<AddrClass>,
) -> Result<AddrClass, &'static str> {
    let mut class = None;
    for a in addrs {
        let c = classify(a.ip()).ok_or("name resolves to a link-local or reserved address")?;
        if class.is_some_and(|k| k != c) {
            return Err("name resolves to addresses of different classes");
        }
        class = Some(c);
    }
    let class = class.ok_or("name did not resolve")?;
    if plain_http && class == AddrClass::Public {
        return Err("plain http needs a loopback or private address");
    }
    if *pinned.get_or_init(|| class) != class {
        return Err("address class changed since the provider was added (DNS rebinding)");
    }
    Ok(class)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_and_refused_urls() {
        for ok in [
            "https://api.openai.com/v1",
            "https://openrouter.ai/api/v1/",
            "http://127.0.0.1:11434/v1",
            "http://[::1]:1234/v1",
            "http://192.168.0.10:8000/v1",
            "http://10.1.2.3",
            "http://[fd00::1]:8080",
            "http://localhost:1234/v1",
            "https://8.8.8.8",
        ] {
            assert!(BaseUrl::parse(ok).is_ok(), "{ok}");
        }
        for (bad, err) in [
            ("http://8.8.8.8", BaseUrlError::PlainHttpToPublic),
            ("http://169.254.169.254", BaseUrlError::ForbiddenAddress),
            (
                "https://169.254.169.254/latest",
                BaseUrlError::ForbiddenAddress,
            ),
            ("https://[fe80::1]", BaseUrlError::ForbiddenAddress),
            (
                "http://[::ffff:169.254.169.254]",
                BaseUrlError::ForbiddenAddress,
            ),
            ("http://0.0.0.0:11434", BaseUrlError::ForbiddenAddress),
            // Decimal, hex and octal IPv4 forms normalise before the check.
            ("http://134744072", BaseUrlError::PlainHttpToPublic),
            ("http://0x08080808", BaseUrlError::PlainHttpToPublic),
            ("http://0251.0376.0251.0376", BaseUrlError::ForbiddenAddress),
            ("http://2852039166", BaseUrlError::ForbiddenAddress),
            // IPv4-compatible IPv6 is refused; NAT64 is judged by the embedded address.
            ("http://[::127.0.0.1]", BaseUrlError::ForbiddenAddress),
            (
                "https://[::169.254.169.254]",
                BaseUrlError::ForbiddenAddress,
            ),
            (
                "https://[64:ff9b::169.254.169.254]",
                BaseUrlError::ForbiddenAddress,
            ),
            ("http://[64:ff9b::8.8.8.8]", BaseUrlError::PlainHttpToPublic),
            ("ftp://example.com", BaseUrlError::Scheme),
            ("file:///etc/passwd", BaseUrlError::Scheme),
            (
                "https://user:pw@example.com",
                BaseUrlError::CredentialsOrQuery,
            ),
            (
                "https://example.com/v1?key=x",
                BaseUrlError::CredentialsOrQuery,
            ),
            ("https://example.com/v1#x", BaseUrlError::CredentialsOrQuery),
            ("not a url", BaseUrlError::Malformed),
        ] {
            assert_eq!(BaseUrl::parse(bad), Err(err), "{bad}");
        }
    }

    #[test]
    fn origin_join_and_trailing_slash() {
        let b = BaseUrl::parse("https://openrouter.ai/api/v1/").unwrap();
        assert_eq!(b.as_str(), "https://openrouter.ai/api/v1");
        assert_eq!(b.origin(), "https://openrouter.ai");
        assert_eq!(
            b.join(&["chat", "completions"]).as_str(),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        let g = BaseUrl::parse("https://generativelanguage.googleapis.com/v1beta").unwrap();
        assert_eq!(
            g.join(&["models", "../../x:streamGenerateContent"]).path(),
            "/v1beta/models/..%2F..%2Fx:streamGenerateContent"
        );
        assert!(
            BaseUrl::parse("http://127.0.0.1:1234")
                .unwrap()
                .is_plain_http()
        );
    }

    fn sa(s: &str) -> SocketAddr {
        SocketAddr::new(s.parse().unwrap(), 0)
    }

    #[test]
    fn resolver_refuses_rebinding_and_public_http() {
        // A public name first resolves publicly, then to loopback: refused.
        let pinned = OnceLock::new();
        assert_eq!(
            check_addrs(&[sa("93.184.215.14")], false, &pinned),
            Ok(AddrClass::Public)
        );
        assert!(check_addrs(&[sa("127.0.0.1")], false, &pinned).is_err());
        // Plain http never reaches a public address.
        assert!(check_addrs(&[sa("93.184.215.14")], true, &OnceLock::new()).is_err());
        assert!(check_addrs(&[sa("127.0.0.1")], true, &OnceLock::new()).is_ok());
        // Mixed answers and cloud metadata are refused.
        assert!(check_addrs(&[sa("10.0.0.1"), sa("1.1.1.1")], false, &OnceLock::new()).is_err());
        assert!(check_addrs(&[sa("169.254.169.254")], false, &OnceLock::new()).is_err());
        assert!(check_addrs(&[], false, &OnceLock::new()).is_err());
        // `http://name` recorded as private (LAN) that later answers 127.0.0.1: refused,
        // even in a new provider built from the stored class.
        let recorded = OnceLock::from(AddrClass::Private);
        assert!(check_addrs(&[sa("127.0.0.1")], true, &recorded).is_err());
        assert_eq!(
            check_addrs(&[sa("192.168.1.20")], true, &recorded),
            Ok(AddrClass::Private)
        );
        assert!(check_addrs(&[sa("10.0.0.1"), sa("127.0.0.1")], true, &OnceLock::new()).is_err());
    }
}
