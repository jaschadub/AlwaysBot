//! Reaching a server on this computer or the user's home network, and
//! nothing else. The name is looked up once, every address it has must be
//! at home, and the request goes to exactly those addresses, so a key sent
//! along cannot end up elsewhere because a name points somewhere new. No
//! proxy, no redirects.

use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

use alwaysbot_core::reach::Reach;
use url::{Host, Url};

/// Whether a server at `address` is at home by what it is called. The
/// addresses behind a name are checked when connecting.
pub fn check(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("the address must start with http:// (or https://)".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("leave user names and passwords out of the address".to_string());
    }
    let host = url.host_str().ok_or("the address has no host")?;
    match Reach::of_host(host.trim_matches(['[', ']'])) {
        Reach::Cloud => Err(format!("{host} is not on your home network")),
        _ => Ok(()),
    }
}

/// `addresses` if there are any and all of them are at home.
fn at_home(host: &str, addresses: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, String> {
    if addresses.is_empty() {
        return Err(format!("{host} has no address here"));
    }
    match addresses
        .iter()
        .find(|a| Reach::of_host(&a.ip().to_string()) == Reach::Cloud)
    {
        Some(away) => Err(format!(
            "{host} points to {}, which is not on your home network, so nothing was sent",
            away.ip()
        )),
        None => Ok(addresses),
    }
}

/// A web client that can reach `url`'s server and nothing else.
pub async fn client(url: &Url, timeout: Duration) -> Result<reqwest::Client, String> {
    check(url)?;
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(timeout);
    if let Some(Host::Domain(name)) = url.host() {
        let name = name.to_string();
        let port = url.port_or_known_default().unwrap_or(80);
        let asked = name.clone();
        let looked_up = tokio::task::spawn_blocking(move || {
            (asked.as_str(), port)
                .to_socket_addrs()
                .map(Iterator::collect::<Vec<_>>)
        });
        let addresses = tokio::time::timeout(Duration::from_secs(5), looked_up)
            .await
            .ok()
            .and_then(Result::ok)
            .and_then(Result::ok)
            .ok_or_else(|| {
                format!(
                    "{name} could not be found on your network; try its number instead, such as \
                     http://192.168.1.20:{port}"
                )
            })?;
        builder = builder.resolve_to_addrs(&name, &at_home(&name, addresses)?);
    }
    builder.build().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_addresses_pass() {
        for (address, fine) in [
            ("http://127.0.0.1:8123/", true),
            ("http://192.168.1.20:8123/api/mcp", true),
            ("http://homeassistant.local:8123/", true),
            ("http://[fd00::1]:8123/", true),
            ("https://example.com/", false),
            ("http://1.1.1.1/", false),
            ("http://a:b@192.168.1.20/", false),
            ("file:///etc/passwd", false),
        ] {
            assert_eq!(
                check(&Url::parse(address).unwrap()).is_ok(),
                fine,
                "{address}"
            );
        }
    }

    #[test]
    fn an_mcp_server_on_the_home_network_has_to_be_said_so() {
        use crate::mcp::{HttpServer, Server};
        let address = "http://192.168.1.20:8123/api/mcp/assist";
        let server = Server {
            url: Some(address.into()),
            home_network: true,
            ..Server::default()
        };
        assert_eq!(server.place(), Reach::MyServer);
        assert!(server.how().contains("home network"));
        assert!(HttpServer::at_home(address).is_ok());
        assert!(HttpServer::at_home("https://example.com/mcp").is_err());
        assert!(HttpServer::new(address).is_err());
    }

    #[test]
    fn a_home_name_that_points_away_is_refused() {
        let at = |ip: &str| SocketAddr::new(ip.parse().unwrap(), 8123);
        assert!(at_home("ha.local", vec![at("192.168.1.20")]).is_ok());
        assert!(at_home("ha.local", vec![at("192.168.1.20"), at("93.184.216.34")]).is_err());
        assert!(at_home("ha.local", Vec::new()).is_err());
    }
}
