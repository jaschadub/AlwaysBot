//! Where a brain or a service runs, as far as the user's privacy goes: on
//! this computer, on a machine of the user's own, or out in the cloud.
//!
//! The class is read from an address without looking anything up: a name
//! that could be anywhere counts as the cloud. Anyone whose own server has
//! such a name says so with a `reach` line in the configuration.

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reach {
    /// Runs on this computer: a loopback address.
    ThisComputer,
    /// Runs on a machine of the user's own: a private network address, or a
    /// name that only a home or office network knows.
    MyServer,
    /// Anything else, including every coding agent's service.
    Cloud,
}

impl Reach {
    pub const ALL: [Reach; 3] = [Reach::ThisComputer, Reach::MyServer, Reach::Cloud];

    /// The name used in the configuration file.
    pub fn as_str(self) -> &'static str {
        match self {
            Reach::ThisComputer => "this-computer",
            Reach::MyServer => "my-server",
            Reach::Cloud => "cloud",
        }
    }

    /// The words shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Reach::ThisComputer => "this computer",
            Reach::MyServer => "my server",
            Reach::Cloud => "cloud",
        }
    }

    /// The place in a sentence: "runs on this computer", "runs in the
    /// cloud".
    pub fn place(self) -> &'static str {
        match self {
            Reach::ThisComputer => "on this computer",
            Reach::MyServer => "on your own server",
            Reach::Cloud => "in the cloud",
        }
    }

    /// Where the service at `url` runs. Anything that cannot be read as an
    /// address counts as the cloud.
    pub fn of_url(url: &str) -> Reach {
        host(url).map_or(Reach::Cloud, |host| Reach::of_host(&host))
    }

    /// Where `model` runs when the server at `url` is asked for it. A server
    /// at home can still pass a model on: Ollama answers `name:cloud` and
    /// `name-cloud` from its own service.
    pub fn of_model(url: &str, model: &str) -> Reach {
        if is_passed_on(model) {
            Reach::Cloud
        } else {
            Reach::of_url(url)
        }
    }

    /// Where a host, given as a name or an IP address, runs.
    pub fn of_host(host: &str) -> Reach {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Reach::of_ip(ip);
        }
        let name_like = host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
        if host.is_empty() || !name_like {
            return Reach::Cloud;
        }
        if host == "localhost" || host.ends_with(".localhost") {
            return Reach::ThisComputer;
        }
        // Names that public DNS does not hand out: a bare machine name, and
        // the suffixes home networks and private overlays use.
        const PRIVATE_SUFFIXES: [&str; 6] = [
            ".local",
            ".lan",
            ".home.arpa",
            ".internal",
            ".ts.net",
            ".home",
        ];
        let bare = !host.contains('.');
        if bare || PRIVATE_SUFFIXES.iter().any(|suffix| host.ends_with(suffix)) {
            Reach::MyServer
        } else {
            Reach::Cloud
        }
    }

    fn of_ip(ip: IpAddr) -> Reach {
        match ip {
            IpAddr::V4(v4) => Reach::of_ipv4(v4),
            IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => Reach::of_ipv4(v4),
                None => Reach::of_ipv6(v6),
            },
        }
    }

    fn of_ipv4(ip: Ipv4Addr) -> Reach {
        let [a, b, ..] = ip.octets();
        if ip.is_loopback() || ip.is_unspecified() {
            Reach::ThisComputer
        } else if ip.is_private()
            || ip.is_link_local()
            // Carrier-grade NAT space, which overlays such as Tailscale use.
            || (a == 100 && (64..128).contains(&b))
        {
            Reach::MyServer
        } else {
            Reach::Cloud
        }
    }

    fn of_ipv6(ip: Ipv6Addr) -> Reach {
        let first = ip.segments()[0];
        if ip.is_loopback() || ip.is_unspecified() {
            Reach::ThisComputer
        } else if first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80 {
            // Unique local and link-local addresses.
            Reach::MyServer
        } else {
            Reach::Cloud
        }
    }
}

impl std::fmt::Display for Reach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl std::str::FromStr for Reach {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Reach::ALL
            .into_iter()
            .find(|r| r.as_str() == s.trim())
            .ok_or_else(|| format!("'{s}' is not one of this-computer, my-server, cloud"))
    }
}

/// The host part of a URL, without user, port or brackets.
fn host(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split_once(']')?.0
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_string())
}

/// Whether a model's name says that Ollama runs it in its cloud, whatever
/// address it is asked for at: `glm-5:cloud`, `gpt-oss:120b-cloud`.
pub fn is_passed_on(model: &str) -> bool {
    let model = model.trim().to_ascii_lowercase();
    model.ends_with(":cloud") || model.ends_with("-cloud")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_ollama_passes_on_is_in_the_cloud() {
        let ollama = "http://127.0.0.1:11434/v1";
        for name in ["gpt-oss:120b-cloud", "glm-5:cloud", " GLM-5:Cloud "] {
            assert_eq!(Reach::of_model(ollama, name), Reach::Cloud, "{name}");
            assert_eq!(
                Reach::of_model("http://gpu-box:11434/v1", name),
                Reach::Cloud
            );
        }
        for name in ["gemma4:e4b", "cloudy:7b", "cloud:7b", ""] {
            assert_eq!(Reach::of_model(ollama, name), Reach::ThisComputer, "{name}");
        }
        assert_eq!(
            Reach::of_model("https://api.openai.com/v1", "gpt"),
            Reach::Cloud
        );
    }

    #[test]
    fn loopback_is_this_computer() {
        for url in [
            "http://127.0.0.1:11434/v1",
            "http://localhost:8880/v1/audio/speech",
            "http://[::1]:8081",
            "http://127.8.9.10",
            "http://0.0.0.0:8080",
            "http://app.localhost/",
        ] {
            assert_eq!(Reach::of_url(url), Reach::ThisComputer, "{url}");
        }
    }

    #[test]
    fn private_networks_are_my_server() {
        for url in [
            "http://192.168.1.20:11434/v1",
            "http://10.0.0.5/v1",
            "http://172.20.1.1:8080",
            "http://100.101.102.103:11434/v1",
            "http://gpu-box:11434/v1",
            "http://gpu.local:11434/v1",
            "https://ollama.home.arpa/v1",
            "https://rig.tail1234.ts.net/v1",
            "http://user:secret@nas.lan:8880/v1",
            "http://[fd00::12]:11434/v1",
            "http://[fe80::1]/",
        ] {
            assert_eq!(Reach::of_url(url), Reach::MyServer, "{url}");
        }
    }

    #[test]
    fn everything_else_is_the_cloud() {
        for url in [
            "https://api.openai.com/v1",
            "https://openrouter.ai/api/v1",
            "http://8.8.8.8/",
            "http://172.32.0.1/",
            "http://100.128.0.1/",
            "https://localhost.example.com/v1",
            "http://[2001:db8::1]/",
            "",
            "not a url at all",
        ] {
            assert_eq!(Reach::of_url(url), Reach::Cloud, "{url}");
        }
    }

    #[test]
    fn names_round_trip() {
        for reach in Reach::ALL {
            assert_eq!(reach.as_str().parse::<Reach>().unwrap(), reach);
        }
        assert!("elsewhere".parse::<Reach>().is_err());
    }
}
