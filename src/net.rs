//! Hardened HTTP fetching.
//!
//! Two blocking clients, both with timeouts and bounded redirects:
//! - `user_client`: for URLs the user typed on the command line. Private
//!   hosts are allowed (the user asked for them).
//! - `content_client`: for URLs found inside documents (remote images).
//!   Every redirect hop re-validates the target host, so a public URL cannot
//!   bounce the request to localhost or the cloud metadata endpoint, and its
//!   resolver refuses private answers, so the address checked is the address
//!   connected to (no DNS rebinding between the check and the connect).
//!
//! All fetches enforce a hard response-size cap via streamed reads — a
//! Content-Length header is checked first, but never trusted as the only
//! guard.

use anyhow::{bail, Context, Result};
use reqwest::blocking::Client;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Cap for documents fetched from a user-supplied URL.
pub const DOC_FETCH_CAP: u64 = 10 * 1024 * 1024;
/// Cap for images referenced inside documents.
pub const IMAGE_FETCH_CAP: u64 = 20 * 1024 * 1024;

const USER_AGENT: &str = concat!("ink-md/", env!("CARGO_PKG_VERSION"));

fn user_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::limited(5))
            .user_agent(USER_AGENT)
            .build()
            .expect("http client")
    })
}

fn content_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > 5 {
                return attempt.error("too many redirects");
            }
            match attempt.url().host_str() {
                Some(host) if !is_private_host(host) => attempt.follow(),
                _ => attempt.error("redirect to private or unresolvable host"),
            }
        });
        let builder = Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .redirect(policy)
            .user_agent(USER_AGENT);
        // The resolver is also asked for the proxy's own name, which may
        // well be private (`localhost:3128`, a company proxy on 10.x): the
        // configured proxies are let through by name. Every other name,
        // including a host NO_PROXY sends direct, must resolve public.
        let resolver = PublicOnly {
            proxies: proxy_hosts(|k| std::env::var_os(k)),
        };
        builder
            .dns_resolver(Arc::new(resolver))
            .build()
            .expect("http client")
    })
}

/// The resolver behind `content_client`: it refuses an answer that holds
/// any non-public address. [`is_private_host`] checks a host before the
/// request, but the connection resolves it again, and a hostile DNS server
/// can answer "public" the first time and "127.0.0.1" the second. Checked
/// here, the addresses checked are the ones connected to.
///
/// The lookup blocks the client's runtime thread, as the up-front check
/// already blocks the caller; remote images are fetched one at a time.
struct PublicOnly {
    /// Host names of the proxies the environment configures (lowercase),
    /// which may resolve anywhere.
    proxies: Vec<String>,
}

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        let is_proxy = self.proxies.contains(&host.to_ascii_lowercase());
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = (host.as_str(), 0u16).to_socket_addrs()?.collect();
            let addrs = if is_proxy { addrs } else { public_only(addrs)? };
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// The host names of the proxies the environment names, as reqwest reads
/// them (a value without a scheme is taken as `http://`).
fn proxy_hosts(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Vec<String> {
    let mut hosts = Vec::new();
    for key in [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        let Some(value) = var(key).and_then(|v| v.into_string().ok()) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let url = if value.contains("://") {
            value.to_string()
        } else {
            format!("http://{value}")
        };
        if let Some(host) = reqwest::Url::parse(&url).ok().and_then(|u| {
            u.host_str()
                .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
        }) {
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
    }
    hosts
}

/// `addrs` if every one is public; an error if any is not, or if there are
/// none.
fn public_only(addrs: Vec<SocketAddr>) -> std::result::Result<Vec<SocketAddr>, &'static str> {
    if addrs.is_empty() {
        return Err("host did not resolve");
    }
    if addrs.iter().any(|a| is_private_ip(&a.ip())) {
        return Err("host resolves to a private address");
    }
    Ok(addrs)
}

/// True if `host` is (or resolves to) a loopback, private, link-local, or
/// otherwise non-public address. Used to keep document-driven fetches from
/// probing the local machine or network (SSRF).
pub fn is_private_host(host: &str) -> bool {
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        return is_private_ip(&ip);
    }
    match (host, 0u16).to_socket_addrs() {
        Ok(addrs) => {
            let mut any = false;
            for addr in addrs {
                any = true;
                if is_private_ip(&addr.ip()) {
                    return true;
                }
            }
            !any // unresolvable → treat as private/blocked
        }
        Err(_) => true,
    }
}

fn is_private_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                // "This network" 0.0.0.0/8
                || v4.octets()[0] == 0
                // Carrier-grade NAT 100.64.0.0/10
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
                // IETF protocol assignments 192.0.0.0/24
                || v4.octets()[..3] == [192, 0, 0]
                // Benchmarking 198.18.0.0/15
                || (v4.octets()[0] == 198 && (v4.octets()[1] & 0xfe) == 18)
                // Reserved 240.0.0.0/4
                || v4.octets()[0] >= 240
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                // Unique-local fc00::/7
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                // Link-local fe80::/10, and the retired site-local fec0::/10
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || (v6.segments()[0] & 0xffc0) == 0xfec0
                // Local-use NAT64 64:ff9b:1::/48 (RFC 8215): a site's own
                || v6.segments()[..3] == [0x64, 0xff9b, 1]
                || v6.is_multicast()
                // IPv4-mapped: check the embedded v4
                || v6
                    .to_ipv4_mapped()
                    .map(|v4| is_private_ip(&IpAddr::V4(v4)))
                    .unwrap_or(false)
                // NAT64 64:ff9b::/96 and 6to4 2002::/16 reach the IPv4
                // address they embed: check that one.
                || embedded_v4(v6).is_some_and(|v4| is_private_ip(&IpAddr::V4(v4)))
        }
    }
}

/// The IPv4 address a NAT64 (`64:ff9b::/96`, last 32 bits), 6to4
/// (`2002::/16`, bits 16-48) or IPv4-compatible (`::a.b.c.d`) address
/// stands for.
fn embedded_v4(v6: &std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    let o = v6.octets();
    let s = v6.segments();
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || (s[..6] == [0; 6] && s[6] != 0) {
        Some(std::net::Ipv4Addr::new(o[12], o[13], o[14], o[15]))
    } else if s[0] == 0x2002 {
        Some(std::net::Ipv4Addr::new(o[2], o[3], o[4], o[5]))
    } else {
        None
    }
}

/// Fetch a text document from a user-supplied URL (timeouts + size cap; no
/// private-host restriction — the user explicitly asked for this URL).
pub fn fetch_text(url: &str, cap: u64) -> Result<String> {
    let resp = user_client()
        .get(url)
        .send()
        .with_context(|| format!("cannot fetch '{url}'"))?
        .error_for_status()
        .with_context(|| format!("cannot fetch '{url}'"))?;
    let bytes = read_capped(resp, cap, url)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Fetch bytes for a URL found inside a document (remote image). Refuses
/// private hosts outright and re-validates on every redirect hop.
pub fn fetch_untrusted_bytes(url: &str, cap: u64) -> Result<Vec<u8>> {
    let parsed: reqwest::Url = url.parse().with_context(|| format!("bad url '{url}'"))?;
    match parsed.host_str() {
        Some(host) if !is_private_host(host) => {}
        _ => bail!("refusing to fetch from private or unresolvable host"),
    }
    let resp = content_client()
        .get(parsed)
        .send()
        .with_context(|| format!("cannot fetch '{url}'"))?
        .error_for_status()
        .with_context(|| format!("cannot fetch '{url}'"))?;
    read_capped(resp, cap, url)
}

fn read_capped(resp: reqwest::blocking::Response, cap: u64, url: &str) -> Result<Vec<u8>> {
    if let Some(len) = resp.content_length() {
        if len > cap {
            bail!("'{url}' is too large ({len} bytes; limit {cap})");
        }
    }
    let mut buf = Vec::new();
    resp.take(cap + 1)
        .read_to_end(&mut buf)
        .with_context(|| format!("error reading '{url}'"))?;
    if buf.len() as u64 > cap {
        bail!("'{url}' is too large (limit {cap} bytes)");
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_ips_detected() {
        for host in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.1.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "[::1]",
            "[fc00::1]",
            "[fe80::1]",
            "[::ffff:127.0.0.1]",
            "0.1.2.3",
            "192.0.0.8",
            "198.18.0.1",
            "198.19.255.254",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "[ff02::1]",
            "[64:ff9b::7f00:1]",    // NAT64 of 127.0.0.1
            "[64:ff9b::a9fe:a9fe]", // NAT64 of 169.254.169.254
            "[2002:7f00:1::]",      // 6to4 of 127.0.0.1
            "[2002:c0a8:101::1]",   // 6to4 of 192.168.1.1
            "[::7f00:1]",           // IPv4-compatible 127.0.0.1
            "[fec0::1]",            // site-local
            "[64:ff9b:1::a00:1]",   // local-use NAT64
        ] {
            assert!(is_private_host(host), "{host} should be private");
        }
    }

    #[test]
    fn public_ips_pass() {
        for host in [
            "1.1.1.1",
            "93.184.216.34",
            "198.20.0.1",
            "[2606:4700::1111]",
            "[64:ff9b::101:101]", // NAT64 of 1.1.1.1
            "[2002:101:101::]",   // 6to4 of 1.1.1.1
            "[::101:101]",        // IPv4-compatible 1.1.1.1
        ] {
            assert!(!is_private_host(host), "{host} should be public");
        }
    }

    #[test]
    fn the_resolver_refuses_any_private_answer() {
        let a = |s: &str| s.parse::<SocketAddr>().unwrap();
        let public = vec![a("1.1.1.1:0"), a("[2606:4700::1111]:0")];
        assert_eq!(public_only(public.clone()), Ok(public));
        // One private address among public ones is enough to refuse: the
        // connector may try any of them.
        assert!(public_only(vec![a("1.1.1.1:0"), a("127.0.0.1:0")]).is_err());
        assert!(public_only(vec![a("[::ffff:10.0.0.1]:0")]).is_err());
        assert!(public_only(vec![]).is_err());
    }

    #[test]
    fn the_proxies_in_the_environment_are_found_by_name() {
        let env = |set: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                set.iter()
                    .find(|(name, _)| *name == k)
                    .map(|(_, v)| std::ffi::OsString::from(v))
            }
        };
        assert!(proxy_hosts(env(&[])).is_empty());
        assert!(proxy_hosts(env(&[("HTTPS_PROXY", "")])).is_empty());
        assert!(proxy_hosts(env(&[("NO_PROXY", "*")])).is_empty());
        assert_eq!(
            proxy_hosts(env(&[
                ("https_proxy", "http://user:pw@LocalHost:3128"),
                ("HTTP_PROXY", "localhost:3128"),
                ("ALL_PROXY", "socks5://proxy.corp:1080"),
            ])),
            ["localhost", "proxy.corp"]
        );
    }

    #[test]
    fn only_a_configured_proxy_may_resolve_private() {
        use reqwest::dns::Resolve;
        let resolver = PublicOnly {
            proxies: vec!["localhost".into()],
        };
        // The lookup is synchronous: the future is ready on its first poll.
        let ok = |r: &PublicOnly| {
            let name = "localhost".parse::<reqwest::dns::Name>().unwrap();
            let mut fut = r.resolve(name);
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            match fut.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(res) => res.is_ok(),
                std::task::Poll::Pending => panic!("lookup did not finish"),
            }
        };
        assert!(ok(&resolver));
        assert!(!ok(&PublicOnly { proxies: vec![] }));
    }

    #[test]
    fn the_client_itself_will_not_connect_to_a_private_answer() {
        // Past the up-front check (as after a rebinding answer), the client's
        // own resolver must still refuse: the error is the resolver's, not a
        // refused connection to port 9. (With a proxy configured the
        // request would go to it instead.)
        if !proxy_hosts(|k| std::env::var_os(k)).is_empty() {
            return;
        }
        let err = content_client()
            .get("http://localhost:9/x.png")
            .send()
            .unwrap_err();
        let chain = format!("{:?}", anyhow::Error::from(err));
        assert!(chain.contains("private address"), "{chain}");
    }

    #[test]
    fn fetching_through_a_name_for_localhost_is_refused() {
        // `localhost` resolves to loopback: refused before any connection.
        let err = fetch_untrusted_bytes("http://localhost:9/x.png", 1024).unwrap_err();
        assert!(err.to_string().contains("private"), "{err:#}");
    }
}
