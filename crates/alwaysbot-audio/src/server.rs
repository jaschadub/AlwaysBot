//! Speech synthesis through a local speech server with an OpenAI-style
//! `/v1/audio/speech` endpoint. This is how the bot speaks with Kokoro,
//! served for example by Kokoro-FastAPI.
//!
//! The server is asked for raw audio (`response_format = "pcm"`): 16-bit
//! mono samples, little-endian, at the configured sample rate.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use alwaysbot_core::config::SpeechServerConfig;

use crate::speech::{Pcm, Synth};
use crate::AudioError;

/// How long a sentence may take to synthesise.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// How long to wait when checking whether a server is there at all.
const PROBE_TIMEOUT: Duration = Duration::from_millis(400);

pub struct ServerSynth {
    client: reqwest::blocking::Client,
    config: SpeechServerConfig,
    api_key: Option<String>,
}

/// The `host:port` a URL points at, with the scheme's usual port when the
/// URL names none.
fn host_and_port(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    // Credentials in a URL are not part of the address.
    let host = authority.rsplit('@').next()?;
    if host.is_empty() {
        return None;
    }
    let has_port = match host.rfind(':') {
        // In "[::1]:8880" the last colon comes after the bracket.
        Some(colon) => host.rfind(']').is_none_or(|bracket| colon > bracket),
        None => false,
    };
    if has_port {
        return Some(host.to_string());
    }
    let port = if scheme.eq_ignore_ascii_case("https") {
        443
    } else {
        80
    };
    Some(format!("{host}:{port}"))
}

/// Whether the URL points at this machine.
fn is_local(url: &str) -> bool {
    let Some(address) = host_and_port(url) else {
        return false;
    };
    let host = address
        .rsplit_once(':')
        .map_or(address.as_str(), |(host, _)| host);
    host == "localhost" || host == "[::1]" || host.starts_with("127.")
}

/// Whether something accepts connections where the speech server should be.
pub fn reachable(config: &SpeechServerConfig) -> bool {
    let Some(address) = host_and_port(&config.url) else {
        return false;
    };
    let Ok(mut addresses) = address.to_socket_addrs() else {
        return false;
    };
    addresses.any(|address| TcpStream::connect_timeout(&address, PROBE_TIMEOUT).is_ok())
}

/// How long `docker ps` may take before it is given up on.
const CONTAINER_LIST_TIMEOUT: Duration = Duration::from_secs(3);

/// A container that holds a Kokoro speech server and does not run, for a
/// speech server on this machine that does not answer: the program that
/// runs containers (`docker` or `podman`) and the container's name. Most
/// people run Kokoro this way (see the voice docs), and a container that
/// was stopped, or did not come back after a restart, is the usual reason
/// it stops answering.
pub fn stopped_container(config: &SpeechServerConfig) -> Option<(String, String)> {
    if !is_local(&config.url) {
        return None;
    }
    ["docker", "podman"].into_iter().find_map(|runtime| {
        if !alwaysbot_core::program::found(runtime) {
            return None;
        }
        let listed = list_containers(runtime)?;
        stopped_kokoro(&listed).map(|name| (runtime.to_string(), name))
    })
}

/// What to run to start the speech server again, when that is known.
pub fn start_command(config: &SpeechServerConfig) -> Option<String> {
    stopped_container(config).map(|(runtime, name)| format!("{runtime} start {name}"))
}

/// Every container with its image and state, one per line, or `None` when
/// the program cannot list them (no permission, no daemon).
fn list_containers(runtime: &str) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut child = Command::new(runtime)
        .args(["ps", "-a", "--format", "{{.Names}}\t{{.Image}}\t{{.State}}"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if started.elapsed() > CONTAINER_LIST_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut listed = String::new();
    child.stdout.take()?.read_to_string(&mut listed).ok()?;
    status.success().then_some(listed)
}

/// The first container in `docker ps` lines (name, image, state) whose
/// image is a Kokoro server and that does not run.
fn stopped_kokoro(listed: &str) -> Option<String> {
    listed.lines().find_map(|line| {
        let mut parts = line.split('\t');
        let name = parts.next()?.trim();
        let image = parts.next()?.to_ascii_lowercase();
        let state = parts.next()?.trim().to_ascii_lowercase();
        (!name.is_empty() && image.contains("kokoro") && state != "running")
            .then(|| name.to_string())
    })
}

/// Where a server with a speech endpoint at `speech_url` lists its voices:
/// `/v1/audio/voices` next to `/v1/audio/speech`.
fn voices_url(speech_url: &str) -> Option<String> {
    let base = speech_url.trim_end_matches('/').strip_suffix("/speech")?;
    Some(format!("{base}/voices"))
}

/// The voice ids in a server's answer: `{"voices": ["af_heart", ...]}`, or
/// entries with an `id` or a `name`.
fn voice_ids(answer: &serde_json::Value) -> Vec<String> {
    let entries = answer["voices"]
        .as_array()
        .or_else(|| answer["data"].as_array())
        .or_else(|| answer.as_array());
    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            entry
                .as_str()
                .or_else(|| entry["id"].as_str())
                .or_else(|| entry["name"].as_str())
        })
        .map(str::to_string)
        .collect()
}

/// Asks the speech server which voices it has. `None` when it does not
/// answer or has no such list.
pub fn voices(config: &SpeechServerConfig) -> Option<Vec<String>> {
    let url = voices_url(&config.url)?;
    if !reachable(config) {
        return None;
    }
    let mut builder = reqwest::blocking::Client::builder().timeout(Duration::from_secs(3));
    if is_local(&url) {
        builder = builder.no_proxy();
    }
    let answer: serde_json::Value = builder.build().ok()?.get(&url).send().ok()?.json().ok()?;
    let ids = voice_ids(&answer);
    (!ids.is_empty()).then_some(ids)
}

impl ServerSynth {
    pub fn new(config: &SpeechServerConfig) -> Result<Self, AudioError> {
        let mut builder = reqwest::blocking::Client::builder().timeout(REQUEST_TIMEOUT);
        if is_local(&config.url) {
            // A proxy from the environment must not sit between the bot and
            // a server on the same machine.
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|e| AudioError::Speak(format!("could not set up the speech client: {e}")))?;
        let api_key = config
            .api_key_env
            .as_deref()
            .and_then(|name| std::env::var(name).ok())
            .filter(|key| !key.is_empty());
        Ok(Self {
            client,
            config: config.clone(),
            api_key,
        })
    }
}

impl Synth for ServerSynth {
    fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
        let body = serde_json::json!({
            "model": self.config.model,
            "voice": self.config.voice,
            "input": text,
            "response_format": "pcm",
            "speed": self.config.speed,
            "stream": false,
        });
        let mut request = self.client.post(&self.config.url).json(&body);
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request.send().map_err(|e| {
            AudioError::Speak(format!(
                "the speech server at {} did not answer: {e}",
                self.config.url
            ))
        })?;
        let status = response.status();
        if !status.is_success() {
            let detail: String = response
                .text()
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            return Err(AudioError::Speak(format!(
                "the speech server answered {status}: {detail}"
            )));
        }
        let bytes = response
            .bytes()
            .map_err(|e| AudioError::Speak(format!("the speech server's audio broke off: {e}")))?;
        let samples = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        Ok(Pcm {
            samples,
            sample_rate: self.config.sample_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Answers one request with `status` and `body`, and hands back what it
    /// was sent.
    fn serve_once(
        status: &'static str,
        body: Vec<u8>,
    ) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/audio/speech", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            // Connections that send nothing are only checking the port.
            let mut stream = loop {
                let (mut stream, _) = listener.accept().unwrap();
                let n = stream.read(&mut buffer).unwrap();
                if n > 0 {
                    request.extend_from_slice(&buffer[..n]);
                    break stream;
                }
            };
            loop {
                let text = String::from_utf8_lossy(&request);
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
                let n = stream.read(&mut buffer).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..n]);
            }
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        (url, server)
    }

    fn config(url: String) -> SpeechServerConfig {
        SpeechServerConfig {
            url,
            ..SpeechServerConfig::default()
        }
    }

    #[test]
    fn a_stopped_kokoro_container_is_found_by_its_image() {
        let listed = "web\tnginx:latest\texited\n\
                      kokoro\tghcr.io/remsky/kokoro-fastapi-cpu:latest\texited\n";
        assert_eq!(stopped_kokoro(listed).as_deref(), Some("kokoro"));
        let running = "tts\tghcr.io/remsky/kokoro-fastapi-gpu:latest\trunning\n";
        assert_eq!(stopped_kokoro(running), None);
        assert_eq!(stopped_kokoro(""), None);
    }

    #[test]
    fn a_speech_server_elsewhere_is_not_looked_for_in_containers() {
        let config = SpeechServerConfig {
            url: "https://tts.example.com/v1/audio/speech".to_string(),
            ..SpeechServerConfig::default()
        };
        assert_eq!(stopped_container(&config), None);
    }

    #[test]
    fn asks_for_raw_audio_and_decodes_it() {
        let audio = [1i16, -2, 300]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let (url, server) = serve_once("200 OK", audio);
        let config = config(url);
        assert!(reachable(&config));

        let pcm = ServerSynth::new(&config)
            .unwrap()
            .synthesise("Hello there.")
            .unwrap();
        assert_eq!(pcm.samples, [1, -2, 300]);
        assert_eq!(pcm.sample_rate, 24_000);

        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/audio/speech"), "{request}");
        let body: serde_json::Value =
            serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["input"], "Hello there.");
        assert_eq!(body["model"], "kokoro");
        assert_eq!(body["voice"], "af_heart");
        assert_eq!(body["response_format"], "pcm");
    }

    #[test]
    fn a_refusal_is_reported_with_the_servers_words() {
        let (url, server) = serve_once("400 Bad Request", b"no such voice".to_vec());
        let error = ServerSynth::new(&config(url))
            .unwrap()
            .synthesise("Hello.")
            .unwrap_err()
            .to_string();
        assert!(error.contains("400"), "{error}");
        assert!(error.contains("no such voice"), "{error}");
        server.join().unwrap();
    }

    #[test]
    fn a_server_that_is_not_there_is_not_reachable() {
        // A port that was free a moment ago.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let config = config(format!("http://127.0.0.1:{port}/v1/audio/speech"));
        assert!(!reachable(&config));
        assert!(ServerSynth::new(&config)
            .unwrap()
            .synthesise("Hello.")
            .is_err());
        assert!(!reachable(&self::config("not a url".to_string())));
    }

    #[test]
    fn finds_the_address_in_a_url() {
        let address = |url| host_and_port(url);
        assert_eq!(
            address("http://127.0.0.1:8880/v1/audio/speech").as_deref(),
            Some("127.0.0.1:8880")
        );
        assert_eq!(
            address("http://localhost/x").as_deref(),
            Some("localhost:80")
        );
        assert_eq!(
            address("https://tts.local").as_deref(),
            Some("tts.local:443")
        );
        assert_eq!(address("http://[::1]:8880/").as_deref(), Some("[::1]:8880"));
        assert_eq!(address("http://[::1]/").as_deref(), Some("[::1]:80"));
        assert_eq!(address("localhost:8880"), None);
        assert!(is_local("http://127.0.0.1:8880/v1/audio/speech"));
        assert!(is_local("http://localhost/x"));
        assert!(is_local("http://[::1]:8880/"));
        assert!(!is_local("https://tts.example.com/v1/audio/speech"));
    }
    #[test]
    fn voices_are_listed_next_to_the_speech_endpoint() {
        assert_eq!(
            voices_url("http://127.0.0.1:8880/v1/audio/speech").as_deref(),
            Some("http://127.0.0.1:8880/v1/audio/voices")
        );
        assert_eq!(voices_url("http://127.0.0.1:8880/tts"), None);
    }

    #[test]
    fn voice_lists_come_in_several_shapes() {
        let plain = serde_json::json!({"voices": ["af_heart", "bm_george"]});
        assert_eq!(voice_ids(&plain), ["af_heart", "bm_george"]);
        let objects = serde_json::json!({"voices": [{"id": "af_heart"}, {"name": "x"}]});
        assert_eq!(voice_ids(&objects), ["af_heart", "x"]);
        assert!(voice_ids(&serde_json::json!({"error": "no"})).is_empty());
    }
}
