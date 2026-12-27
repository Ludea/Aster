use axum::http::HeaderMap;
use ipnet::IpNet;
use maxminddb::Reader;
use std::{
    net::IpAddr,
    path::Path,
    sync::Arc,
};

#[derive(Debug, Clone, Default)]
pub struct GeoLocation {
    pub country_code: String,
    pub region: String,
    pub city: String,
}

#[derive(Clone)]
pub struct GeoIpResolver {
    reader: Arc<Reader<Vec<u8>>>,
}

impl GeoIpResolver {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, maxminddb::MaxMindDbError> {
        Ok(Self {
            reader: Arc::new(Reader::open_readfile(path)?),
        })
    }

    pub fn lookup(&self, address: IpAddr) -> Option<GeoLocation> {
        let result = self.reader.lookup(address).ok()?;
        let country_code = result
            .decode_path::<&str>(&maxminddb::path!["country", "iso_code"])
            .ok()
            .flatten()
            .unwrap_or_default();
        let region = result
            .decode_path::<&str>(&maxminddb::path!["subdivisions", 0, "names", "en"])
            .ok()
            .flatten()
            .or_else(|| {
                result
                    .decode_path::<&str>(&maxminddb::path!["subdivisions", 0, "iso_code"])
                    .ok()
                    .flatten()
            })
            .unwrap_or_default();
        let city = result
            .decode_path::<&str>(&maxminddb::path!["city", "names", "en"])
            .ok()
            .flatten()
            .unwrap_or_default();

        if country_code.is_empty() && region.is_empty() && city.is_empty() {
            return None;
        }

        Some(GeoLocation {
            country_code: country_code.to_owned(),
            region: region.to_owned(),
            city: city.to_owned(),
        })
    }
}

pub fn resolve_client_ip(
    peer: IpAddr,
    headers: &HeaderMap,
    trusted_proxies: &[IpNet],
) -> IpAddr {
    if !is_trusted(peer, trusted_proxies) {
        return peer;
    }

    for header in ["cf-connecting-ip", "x-real-ip"] {
        if let Some(address) = headers
            .get(header)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<IpAddr>().ok())
        {
            return address;
        }
    }

    if let Some(forwarded) = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
    {
        let addresses = forwarded
            .split(',')
            .filter_map(|value| value.trim().parse::<IpAddr>().ok())
            .collect::<Vec<_>>();
        if let Some(address) = addresses
            .into_iter()
            .rev()
            .find(|address| !is_trusted(*address, trusted_proxies))
        {
            return address;
        }
    }

    peer
}

fn is_trusted(address: IpAddr, trusted_proxies: &[IpNet]) -> bool {
    trusted_proxies.iter().any(|network| network.contains(&address))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn trusted_proxies() -> Vec<IpNet> {
        vec!["10.0.0.0/8".parse().unwrap()]
    }

    #[test]
    fn ignores_forwarded_headers_from_untrusted_peers() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.10"),
        );

        assert_eq!(
            resolve_client_ip("203.0.113.5".parse().unwrap(), &headers, &trusted_proxies()),
            "203.0.113.5".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn resolves_the_client_behind_a_trusted_proxy_chain() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.10, 10.1.0.2"),
        );

        assert_eq!(
            resolve_client_ip("10.1.0.1".parse().unwrap(), &headers, &trusted_proxies()),
            "198.51.100.10".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn prefers_cloudflare_client_ip_when_proxy_is_trusted() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "cf-connecting-ip",
            HeaderValue::from_static("2001:db8::1234"),
        );

        assert_eq!(
            resolve_client_ip("10.1.0.1".parse().unwrap(), &headers, &trusted_proxies()),
            "2001:db8::1234".parse::<IpAddr>().unwrap()
        );
    }
}
