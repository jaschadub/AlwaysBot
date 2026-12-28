//! The microphone and the speakers, through the system's audio layer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};

use crate::echo::{EchoCanceller, EchoTap};
use crate::resample::Resampler;
use crate::speech::{Pcm, Player};
use crate::{AudioError, SAMPLE_RATE};

/// Runs `work` with the process's error output switched off.
///
/// Looking through ALSA's devices tries plugins that are often not usable
/// (JACK, OSS, dmix on a busy card), and their libraries print each failure
/// themselves. None of that is a failure of ours: real errors come back as
/// values. Set `ALWAYSBOT_AUDIO_DEBUG=1` to see the output anyway.
fn quietly<T>(work: impl FnOnce() -> T) -> T {
    if std::env::var_os("ALWAYSBOT_AUDIO_DEBUG").is_some_and(|v| !v.is_empty()) {
        return work();
    }
    #[cfg(windows)]
    keep_device_list_alive();
    // Only ALSA writes its complaints to stderr. Windows gains nothing from
    // swapping the stderr handle under a running program.
    #[cfg(not(windows))]
    let _silence = gag::Gag::stderr().ok();
    work()
}

/// The sound library keeps one Windows device enumerator for the whole
/// program, made on whichever thread asks first. Windows takes it away when
/// that thread ends, and the next caller then crashes. So a thread that
/// never ends makes it, before anyone else asks.
#[cfg(windows)]
fn keep_device_list_alive() {
    static MADE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let (made, wait) = std::sync::mpsc::channel();
        let keeper = std::thread::Builder::new()
            .name("sound-devices".to_string())
            .spawn(move || {
                let _ = cpal::default_host().devices().map(Iterator::count);
                let _ = made.send(());
                loop {
                    std::thread::park();
                }
            });
        if keeper.is_ok() {
            let _ = wait.recv();
        }
    });
}

/// A microphone or a set of speakers the user can pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// What goes into `voice.input_device` or `voice.output_device`. Empty
    /// for the system default, which is what leaving the setting out means.
    pub name: String,
    /// A name a person recognizes, such as "USB Webcam".
    pub label: String,
}

/// The devices worth choosing from, the system default first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
    /// The sound server that shares the devices between programs, when one
    /// runs. It then decides which device is used, and only the system
    /// default is offered.
    pub sound_server: Option<&'static str>,
}

/// The sound server this session runs, if any. It keeps the sound cards for
/// itself and hands sound on to them, so a card addressed directly is
/// usually busy and cannot even be found.
pub fn sound_server() -> Option<&'static str> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty())?;
    which_server(std::path::Path::new(&runtime))
}

fn which_server(runtime: &std::path::Path) -> Option<&'static str> {
    if runtime.join("pipewire-0").exists() {
        Some("PipeWire")
    } else if runtime.join("pulse").join("native").exists() {
        Some("PulseAudio")
    } else {
        None
    }
}

pub const SYSTEM_DEFAULT: &str = "System default";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Capture,
    Playback,
}

/// Reads `/proc/asound/cards`: the card number, its short id and its name.
///
/// ```text
///  1 [Webcam         ]: USB-Audio - USB Webcam
/// ```
fn parse_cards(text: &str) -> Vec<(u32, String, String)> {
    text.lines()
        .filter_map(|line| {
            let (number, rest) = line.trim_start().split_once(" [")?;
            let (id, rest) = rest.split_once("]:")?;
            let (_driver, name) = rest.split_once(" - ")?;
            Some((
                number.trim().parse().ok()?,
                id.trim().to_string(),
                name.trim().to_string(),
            ))
        })
        .collect()
}

/// Reads `/proc/asound/pcm`: card number, device number, the device's name,
/// and whether it records and plays.
///
/// ```text
/// 00-03: HDMI 0 : HDMI 0 : playback 1
/// ```
fn parse_pcms(text: &str) -> Vec<(u32, u32, String, bool, bool)> {
    text.lines()
        .filter_map(|line| {
            let (address, rest) = line.split_once(':')?;
            let (card, device) = address.trim().split_once('-')?;
            let fields: Vec<&str> = rest.split(" : ").map(str::trim).collect();
            let name = fields.get(1).or(fields.first())?.to_string();
            Some((
                card.parse().ok()?,
                device.parse().ok()?,
                name,
                fields.iter().any(|f| f.starts_with("capture")),
                fields.iter().any(|f| f.starts_with("playback")),
            ))
        })
        .collect()
}

/// The sound cards' devices under names people recognize.
fn hardware(cards: &str, pcms: &str, direction: Direction) -> Vec<AudioDevice> {
    let cards = parse_cards(cards);
    let pcms: Vec<_> = parse_pcms(pcms)
        .into_iter()
        .filter(|(_, _, _, capture, playback)| match direction {
            Direction::Capture => *capture,
            Direction::Playback => *playback,
        })
        .collect();
    let mut devices = Vec::new();
    for (number, id, card_name) in &cards {
        let own: Vec<_> = pcms.iter().filter(|pcm| pcm.0 == *number).collect();
        for (_, device, pcm_name, _, _) in &own {
            let label = if own.len() == 1 || pcm_name.is_empty() || pcm_name == card_name {
                card_name.clone()
            } else {
                format!("{card_name}, {pcm_name}")
            };
            devices.push(AudioDevice {
                name: format!("plughw:CARD={id},DEV={device}"),
                label,
            });
        }
    }
    devices
}

fn read_proc(file: &str) -> String {
    std::fs::read_to_string(format!("/proc/asound/{file}")).unwrap_or_default()
}

fn choices(direction: Direction, any_raw: bool) -> Vec<AudioDevice> {
    let found = hardware(&read_proc("cards"), &read_proc("pcm"), direction);
    if found.is_empty() && !any_raw {
        return Vec::new();
    }
    let mut devices = vec![AudioDevice {
        name: String::new(),
        label: SYSTEM_DEFAULT.to_string(),
    }];
    devices.extend(found);
    devices
}

/// The microphones and speakers worth choosing from. The first entry of
/// each list is the system default; a list is empty when there is no sound
/// hardware at all. With a sound server running the default is the only
/// entry: the server holds the cards, and which one is used is chosen in
/// the desktop's sound settings.
pub fn list() -> Devices {
    #[cfg(any(target_os = "macos", windows))]
    let devices = named_list();
    #[cfg(not(any(target_os = "macos", windows)))]
    let devices = alsa_list();
    devices
}

/// The devices as ALSA and the sound server see them.
#[cfg(not(any(target_os = "macos", windows)))]
fn alsa_list() -> Devices {
    let sound_server = sound_server();
    let default_only = |found: Vec<AudioDevice>| -> Vec<AudioDevice> {
        if sound_server.is_some() {
            found.into_iter().take(1).collect()
        } else {
            found
        }
    };
    let inputs = choices(Direction::Capture, false);
    let outputs = choices(Direction::Playback, false);
    // Sound that does not come from a sound card (Bluetooth, a network
    // sink) only shows up through the sound system itself.
    Devices {
        inputs: default_only(if inputs.is_empty() {
            choices(Direction::Capture, !input_names().is_empty())
        } else {
            inputs
        }),
        outputs: default_only(if outputs.is_empty() {
            choices(Direction::Playback, !output_names().is_empty())
        } else {
            outputs
        }),
        sound_server,
    }
}

/// On a Mac and on Windows every program can share every device, and Core
/// Audio and WASAPI already name them the way people know them, so each one
/// is offered as it is.
#[cfg(any(target_os = "macos", windows))]
fn named_list() -> Devices {
    let with_default = |names: Vec<String>| -> Vec<AudioDevice> {
        if names.is_empty() {
            return Vec::new();
        }
        std::iter::once(AudioDevice {
            name: String::new(),
            label: SYSTEM_DEFAULT.to_string(),
        })
        .chain(names.into_iter().map(|name| AudioDevice {
            label: name.clone(),
            name,
        }))
        .collect()
    };
    Devices {
        inputs: with_default(input_names()),
        outputs: with_default(output_names()),
        sound_server: None,
    }
}

/// Every microphone name ALSA offers, as ALSA spells them.
pub fn input_names() -> Vec<String> {
    quietly(|| {
        cpal::default_host()
            .input_devices()
            .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
            .unwrap_or_default()
    })
}

/// Every speaker name ALSA offers, as ALSA spells them.
pub fn output_names() -> Vec<String> {
    quietly(|| {
        cpal::default_host()
            .output_devices()
            .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
            .unwrap_or_default()
    })
}

/// Turns what the user wrote into ALSA's name: a label from [`list`] such
/// as "USB Webcam" (in any letter case), or ALSA's name as it is. `None`
/// means the system default.
fn resolve(wanted: Option<&str>, listed: &[AudioDevice]) -> Option<String> {
    let wanted = wanted?.trim();
    if wanted.is_empty() || wanted.eq_ignore_ascii_case(SYSTEM_DEFAULT) {
        return None;
    }
    let by_label = listed
        .iter()
        .find(|device| !device.name.is_empty() && device.label.eq_ignore_ascii_case(wanted));
    Some(by_label.map_or_else(|| wanted.to_string(), |device| device.name.clone()))
}

/// What the user is told when the device they named cannot be used and the
/// system default takes its place.
fn fallback_note(kind: &str, wanted: &str) -> String {
    let server = match sound_server() {
        Some(server) => format!(
            " {server} shares the sound devices between programs here, so pick the device \
             in your desktop's sound settings and set this one back to the system default."
        ),
        None => " `alwaysbot devices` lists what there is.".to_string(),
    };
    format!(
        "{kind} \"{wanted}\" is not connected or another program is using it, so the \
         system default is used instead.{server}"
    )
}

/// Whether a device name addresses a sound card directly (`hw:`,
/// `plughw:`, `front:`, `sysdefault:`), or is a label that stands for such
/// a name. Such a device has room for one program: under a sound server it
/// takes the card away from the server, and with it from every other
/// program, and a second stream of AlwaysBot's own is refused.
pub fn addresses_card(name: &str) -> bool {
    let name = name.trim();
    let listed = choices(Direction::Capture, false)
        .into_iter()
        .chain(choices(Direction::Playback, false));
    let resolved = listed
        .filter(|device| !device.name.is_empty())
        .find(|device| device.label.eq_ignore_ascii_case(name))
        .map_or_else(|| name.to_string(), |device| device.name);
    is_card_name(&resolved)
}

fn is_card_name(name: &str) -> bool {
    ["hw:", "plughw:", "front:", "sysdefault:"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// Says in plain words what a failure to open or start a device means.
/// ALSA reports a busy device as "Device or resource busy" when opening it
/// and often only as an I/O error (EIO, 5) when preparing it.
fn explain(kind: &str, e: impl std::fmt::Display) -> AudioError {
    let raw = e.to_string();
    let busy = ["busy", "I/O error", "error (5)", "EBUSY", "EIO"]
        .iter()
        .any(|sign| raw.contains(sign));
    if busy {
        AudioError::Device(format!(
            "{kind} is in use by another program, or by AlwaysBot itself, and allows only \
             one at a time. Use the system default (your desktop's sound server shares the \
             device) or close the other program. (ALSA said: {raw})"
        ))
    } else {
        AudioError::Device(raw)
    }
}

/// Finds the device by name. A named device that cannot be had is replaced
/// by the system default, with a note for the user: a bot that still hears
/// and speaks is worth more than the exact device. The flag says whether
/// the named device itself was found, so a failure to open it can still
/// fall back.
fn find(
    direction: Direction,
    name: Option<&str>,
) -> Result<(Device, Option<String>, bool), AudioError> {
    let (kind, nothing) = match direction {
        Direction::Capture => ("The microphone", "no microphone found"),
        Direction::Playback => ("The speakers", "no speakers found"),
    };
    let listed = choices(direction, false);
    let wanted = resolve(name, &listed);
    quietly(|| {
        let host = cpal::default_host();
        let named = wanted.as_deref().and_then(|wanted| {
            let mut devices: Box<dyn Iterator<Item = Device>> = match direction {
                Direction::Capture => Box::new(host.input_devices().ok()?),
                Direction::Playback => Box::new(host.output_devices().ok()?),
            };
            devices.find(|d| d.name().is_ok_and(|n| n == wanted))
        });
        if let Some(device) = named {
            return Ok((device, None, true));
        }
        let default = match direction {
            Direction::Capture => host.default_input_device(),
            Direction::Playback => host.default_output_device(),
        }
        .ok_or_else(|| AudioError::Device(nothing.to_string()))?;
        let note = name
            .filter(|_| wanted.is_some())
            .map(|name| fallback_note(kind, name.trim()));
        Ok((default, note, false))
    })
}

/// The system default device.
fn default_device(direction: Direction) -> Result<Device, AudioError> {
    quietly(|| {
        let host = cpal::default_host();
        match direction {
            Direction::Capture => host.default_input_device(),
            Direction::Playback => host.default_output_device(),
        }
    })
    .ok_or_else(|| AudioError::Device("no default device".to_string()))
}

/// What the microphone hands each recorded frame to, shared so a second
/// attempt on another device can use it.
type Deliver = Arc<Mutex<Box<dyn FnMut(Vec<f32>) + Send>>>;

/// A running microphone capture. Dropping it stops the capture.
pub struct Microphone {
    _stream: Stream,
    /// Set when the named microphone could not be used and the system
    /// default took its place. Show it to the user.
    pub note: Option<String>,
}

/// What the speakers played and the canceller that takes it out of the
/// microphone's sound.
pub type Echo = (EchoTap, Box<dyn EchoCanceller>);

impl Microphone {
    /// Opens the microphone and sends mono 16 kHz frames to `frames` until
    /// the returned value is dropped. With `echo`, what the speakers played
    /// is taken out of the frames first.
    pub fn open(
        name: Option<&str>,
        frames: Sender<Vec<f32>>,
        echo: Option<Echo>,
    ) -> Result<Self, AudioError> {
        let (device, mut note, named) = find(Direction::Capture, name)?;
        let send: Box<dyn FnMut(Vec<f32>) + Send> = match echo {
            None => Box::new(move |frame| {
                let _ = frames.send(frame);
            }),
            Some((tap, mut canceller)) => {
                // The played sound is matched with the frame here, as it is
                // recorded; canceling runs on its own thread, away from the
                // sound system's callback.
                let (raw_tx, raw_rx) = std::sync::mpsc::channel::<(Vec<f32>, Vec<f32>)>();
                std::thread::spawn(move || {
                    for (recorded, played) in raw_rx {
                        let clean = canceller.process(&recorded, &played);
                        if !clean.is_empty() && frames.send(clean).is_err() {
                            break;
                        }
                    }
                });
                Box::new(move |frame: Vec<f32>| {
                    let played = tap.take(frame.len());
                    let _ = raw_tx.send((frame, played));
                })
            }
        };
        let send: Deliver = Arc::new(Mutex::new(send));
        let stream = match capture(&device, Arc::clone(&send)) {
            Ok(stream) => stream,
            // The named microphone is there but cannot be opened, usually
            // because something holds it: the default is worth a try, just
            // as for a microphone that is not connected.
            Err(e) if named => {
                let wanted = name.unwrap_or_default().trim();
                let default = default_device(Direction::Capture)
                    .map_err(|_| explain("The microphone", &e))?;
                let stream = capture(&default, send).map_err(|_| explain("The microphone", &e))?;
                note = Some(format!(
                    "{} {}",
                    fallback_note("The microphone", wanted),
                    explain("The microphone", &e)
                ));
                stream
            }
            Err(e) => return Err(explain("The microphone", e)),
        };
        Ok(Self {
            _stream: stream,
            note,
        })
    }
}

/// What a running stream does with its errors. A device that goes away
/// (unplugged, or not back yet after the computer slept) makes ALSA's
/// stream fail over and over without a pause: the first error is printed,
/// and each one after it holds the stream's own thread for a moment, so it
/// neither fills the log nor keeps a processor core busy until the stream
/// is given up. `gone` is set when the device is no longer there.
fn stream_errors(
    what: &'static str,
    gone: Option<Arc<AtomicBool>>,
) -> impl FnMut(cpal::StreamError) + Send + 'static {
    let mut seen = 0u32;
    move |e| {
        if matches!(e, cpal::StreamError::DeviceNotAvailable) {
            if let Some(gone) = &gone {
                gone.store(true, Ordering::SeqCst);
            }
        }
        seen = seen.saturating_add(1);
        match seen {
            1 => eprintln!("{what} error: {e}"),
            // A few in a row can be an ordinary hiccup under load.
            2..=5 => {}
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// The microphone that would be opened for `name` now, where that can
/// change under a running stream without the system moving the stream along:
/// on a Mac and on Windows, when a headset is plugged in or taken out.
/// `None` on Linux, where the sound server moves the stream itself.
pub fn microphone_now(name: Option<&str>) -> Option<String> {
    if !cfg!(any(target_os = "macos", windows)) {
        return None;
    }
    find(Direction::Capture, name)
        .ok()
        .and_then(|(device, _, _)| device.name().ok())
}

/// Opens a capture stream on `device` that hands mono 16 kHz frames to
/// `send`, and starts it.
fn capture(device: &Device, send: Deliver) -> Result<Stream, String> {
    let supported = quietly(|| device.default_input_config()).map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let mut resampler = Resampler::new(config.sample_rate.0, config.channels, SAMPLE_RATE);
    let mut deliver = move |samples: &[f32]| {
        let frame = resampler.process(samples);
        if !frame.is_empty() {
            let mut send = send.lock().unwrap_or_else(|e| e.into_inner());
            send(frame);
        }
    };
    let on_error = stream_errors("microphone", None);
    let stream = quietly(|| match format {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _: &_| deliver(data),
            on_error,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _: &_| {
                let floats: Vec<f32> = data.iter().map(|s| f32::from(*s) / 32768.0).collect();
                deliver(&floats);
            },
            on_error,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _: &_| {
                let floats: Vec<f32> = data
                    .iter()
                    .map(|s| (f32::from(*s) - 32768.0) / 32768.0)
                    .collect();
                deliver(&floats);
            },
            on_error,
            None,
        ),
        other => Err(cpal::BuildStreamError::BackendSpecific {
            err: cpal::BackendSpecificError {
                description: format!(
                    "the microphone uses an unsupported sample format ({other:?})"
                ),
            },
        }),
    })
    .map_err(|e| e.to_string())?;
    quietly(|| stream.play()).map_err(|e| e.to_string())?;
    Ok(stream)
}

/// Plays synthesised speech on the speakers.
pub struct SpeakerPlayer {
    device: Device,
    /// The speakers the user named; `None` for the system default.
    name: Option<String>,
    /// The named speakers are in use, not the default in their place.
    named: bool,
    /// Gets a copy of everything played, for the echo canceller.
    tap: Option<EchoTap>,
    /// Set when the named speakers could not be used and the system default
    /// took their place. Show it to the user.
    pub note: Option<String>,
}

/// How long the speakers may take nothing before they count as gone: a
/// Bluetooth headset can need a moment to wake up.
const SPEAKERS_STALL: Duration = Duration::from_secs(3);

/// How a stretch of playing ended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Played {
    /// Everything was played, or the user stopped it.
    Whole,
    /// The speakers went away or took nothing more after this share of the
    /// sound (0 to 1).
    Until(f32),
}

impl SpeakerPlayer {
    pub fn new(device_name: Option<String>) -> Result<Self, AudioError> {
        let (device, note, named) = find(Direction::Playback, device_name.as_deref())?;
        Ok(Self {
            device,
            name: device_name.filter(|name| resolve(Some(name), &[]).is_some()),
            named,
            tap: None,
            note,
        })
    }

    /// Hands a copy of everything played to `tap`, for the echo canceller.
    pub fn with_echo_tap(mut self, tap: EchoTap) -> Self {
        self.tap = Some(tap);
        self
    }

    /// Looks for the speakers again: the default may be another device
    /// since a headset was plugged in or out, and named speakers may be
    /// gone.
    fn find_again(&mut self) {
        if let Ok((device, _, named)) = find(Direction::Playback, self.name.as_deref()) {
            self.device = device;
            self.named = named;
        }
    }

    /// Plays `floats` (mono, at `rate`) on the device in use.
    fn play_on_device(
        &self,
        floats: &[f32],
        rate: u32,
        stop: &AtomicBool,
    ) -> Result<Played, AudioError> {
        let device = &self.device;
        let supported =
            quietly(|| device.default_output_config()).map_err(|e| explain("The speakers", e))?;
        if supported.sample_format() != SampleFormat::F32 {
            return Err(AudioError::Device(format!(
                "the speakers use an unsupported sample format ({:?})",
                supported.sample_format()
            )));
        }
        let config: StreamConfig = supported.into();
        let channels = usize::from(config.channels);

        // Convert once to the device's rate; every channel gets the same sound.
        let mono = Resampler::new(rate, 1, config.sample_rate.0).process(floats);
        let total = mono.len();
        let seconds = total as f32 / config.sample_rate.0 as f32;
        // The same sound at the microphone's rate, handed to the tap as the
        // speakers take it.
        let tap = self.tap.clone();
        let reference = match &tap {
            Some(_) => Resampler::new(rate, 1, SAMPLE_RATE).process(floats),
            None => Vec::new(),
        };
        let mut tapped = 0usize;

        let position = Arc::new(Mutex::new(0usize));
        let done = Arc::new(AtomicBool::new(false));
        let gone = Arc::new(AtomicBool::new(false));
        let (cursor, finished) = (Arc::clone(&position), Arc::clone(&done));
        let stream = quietly(|| {
            device.build_output_stream(
                &config,
                move |out: &mut [f32], _: &_| {
                    let mut at = cursor.lock().unwrap_or_else(|e| e.into_inner());
                    for frame in out.chunks_mut(channels) {
                        let value = mono.get(*at).copied().unwrap_or(0.0);
                        frame.fill(value);
                        *at += 1;
                    }
                    if let Some(tap) = &tap {
                        let upto = ((*at).min(mono.len()) as u64 * reference.len() as u64
                            / mono.len().max(1) as u64) as usize;
                        if upto > tapped {
                            tap.push(&reference[tapped..upto]);
                            tapped = upto;
                        }
                    }
                    if *at >= mono.len() {
                        finished.store(true, Ordering::SeqCst);
                    }
                },
                stream_errors("speaker", Some(Arc::clone(&gone))),
                None,
            )
        })
        .map_err(|e| explain("The speakers", e))?;
        quietly(|| stream.play()).map_err(|e| explain("The speakers", e))?;

        // Wait for the end, a stop request, or a device that went away or
        // takes nothing more. The last limit is for one that crawls.
        let started = std::time::Instant::now();
        let limit = Duration::from_secs_f32(seconds * 2.0 + 10.0);
        let (mut seen, mut moved) = (0usize, started);
        while !done.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
            let at = *position.lock().unwrap_or_else(|e| e.into_inner());
            if at != seen {
                (seen, moved) = (at, std::time::Instant::now());
            }
            if gone.load(Ordering::SeqCst) || moved.elapsed() > SPEAKERS_STALL {
                return Ok(Played::Until(seen.min(total) as f32 / total.max(1) as f32));
            }
            if started.elapsed() > limit {
                break;
            }
        }
        Ok(Played::Whole)
    }
}

impl Player for SpeakerPlayer {
    /// Plays the sound on the speakers in use now. If they go away in the
    /// middle, such as a headset being unplugged, the rest is played once
    /// more on what there is then.
    fn play(&mut self, audio: &Pcm, stop: &AtomicBool) -> Result<(), AudioError> {
        if audio.samples.is_empty() {
            return Ok(());
        }
        // Looking for a device by name tries every device, so speakers the
        // user named are only looked for again when they fail or when the
        // default stands in for them where looking is quick.
        if self.name.is_none() || (!self.named && cfg!(any(target_os = "macos", windows))) {
            self.find_again();
        }
        let floats: Vec<f32> = audio
            .samples
            .iter()
            .map(|s| f32::from(*s) / 32768.0)
            .collect();
        let rest = match self.play_on_device(&floats, audio.sample_rate, stop) {
            Ok(Played::Whole) => return Ok(()),
            Ok(Played::Until(share)) => (share * floats.len() as f32) as usize,
            Err(e) if self.name.is_none() => return Err(e),
            Err(_) => 0,
        };
        self.find_again();
        self.play_on_device(&floats[rest.min(floats.len())..], audio.sample_rate, stop)
            .map(|_| ())
    }
}

pub use crate::speech::chime;

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks the real sound system, whatever this machine has.
    #[test]
    fn listing_the_devices_on_this_machine_works() {
        // From threads that end, one after the other, as tests and the
        // settings window ask.
        for _ in 0..3 {
            let found = std::thread::spawn(list).join().unwrap();
            for device in found.inputs.iter().chain(&found.outputs) {
                assert!(!device.label.is_empty());
            }
        }
    }

    #[test]
    fn card_names_are_recognised() {
        assert!(is_card_name("plughw:CARD=B101,DEV=0"));
        assert!(is_card_name("hw:1,0"));
        assert!(is_card_name("front:CARD=PCH,DEV=0"));
        assert!(is_card_name("sysdefault:CARD=B101"));
        assert!(!is_card_name("default"));
        assert!(!is_card_name("pipewire"));
        assert!(!is_card_name("pulse"));
        assert!(!addresses_card("default"));
        assert!(addresses_card(" plughw:CARD=B101,DEV=0 "));
    }

    #[test]
    fn a_busy_device_is_explained() {
        let said = |raw: &str| match explain("The microphone", raw) {
            AudioError::Device(text) => text,
            other => panic!("{other:?}"),
        };
        let eio = said(
            "A backend-specific error has occurred: ALSA function 'snd_pcm_prepare' \
             failed with error 'I/O error (5)'",
        );
        assert!(
            eio.starts_with("The microphone is in use by another program"),
            "{eio}"
        );
        assert!(
            eio.contains("snd_pcm_prepare"),
            "the raw text stays for reports"
        );
        assert!(said("Device or resource busy").contains("in use"));
        assert_eq!(said("no such format"), "no such format");
    }

    const CARDS: &str = "\
 0 [PCH            ]: HDA-Intel - HDA Intel PCH
                      HDA Intel PCH at 0xf7f10000 irq 33
 1 [Webcam         ]: USB-Audio - USB Webcam
                      Example USB Webcam at usb-0000:00:14.0-2, high speed
";
    const PCMS: &str = "\
00-00: ALC892 Analog : ALC892 Analog : playback 1 : capture 1
00-01: ALC892 Digital : ALC892 Digital : playback 1
00-03: HDMI 0 : HDMI 0 : playback 1
01-00: USB Audio : USB Audio : capture 1
";

    fn device(name: &str, label: &str) -> AudioDevice {
        AudioDevice {
            name: name.to_string(),
            label: label.to_string(),
        }
    }

    #[test]
    fn sound_cards_get_readable_names() {
        assert_eq!(
            hardware(CARDS, PCMS, Direction::Capture),
            vec![
                device("plughw:CARD=PCH,DEV=0", "HDA Intel PCH"),
                device("plughw:CARD=Webcam,DEV=0", "USB Webcam"),
            ]
        );
        assert_eq!(
            hardware(CARDS, PCMS, Direction::Playback),
            vec![
                device("plughw:CARD=PCH,DEV=0", "HDA Intel PCH, ALC892 Analog"),
                device("plughw:CARD=PCH,DEV=1", "HDA Intel PCH, ALC892 Digital"),
                device("plughw:CARD=PCH,DEV=3", "HDA Intel PCH, HDMI 0"),
            ]
        );
        assert!(hardware("", "", Direction::Capture).is_empty());
        assert!(hardware("nonsense", "more: nonsense", Direction::Playback).is_empty());
    }

    #[test]
    fn a_device_can_be_named_the_readable_way() {
        let listed = hardware(CARDS, PCMS, Direction::Capture);
        let resolved = |wanted| resolve(Some(wanted), &listed);
        assert_eq!(
            resolved("usb webcam").as_deref(),
            Some("plughw:CARD=Webcam,DEV=0")
        );
        assert_eq!(
            resolved("hw:CARD=Webcam,DEV=0").as_deref(),
            Some("hw:CARD=Webcam,DEV=0")
        );
        assert_eq!(resolved(""), None);
        assert_eq!(resolved("System default"), None);
        assert_eq!(resolve(None, &listed), None);
    }

    #[test]
    fn an_unknown_device_falls_back_to_the_default_with_a_note() {
        // Machines without sound have no default either; both are fine.
        for direction in [Direction::Capture, Direction::Playback] {
            match find(direction, Some("alwaysbot-no-such-device")) {
                Ok((_, note, _)) => {
                    let note = note.expect("a fallback is always explained");
                    assert!(note.contains("alwaysbot-no-such-device"), "{note}");
                    assert!(note.contains("system default"), "{note}");
                }
                Err(error) => assert!(error.to_string().contains("found"), "{error}"),
            }
        }
        if let Ok((_, note, _)) = find(Direction::Capture, None) {
            assert_eq!(note, None);
        }
    }

    #[test]
    fn knows_a_sound_server_by_its_socket() {
        let runtime = std::env::temp_dir().join(format!("alwaysbot-rt-{}", std::process::id()));
        std::fs::create_dir_all(runtime.join("pulse")).unwrap();
        assert_eq!(which_server(&runtime), None);
        std::fs::write(runtime.join("pulse").join("native"), "").unwrap();
        assert_eq!(which_server(&runtime), Some("PulseAudio"));
        std::fs::write(runtime.join("pipewire-0"), "").unwrap();
        assert_eq!(which_server(&runtime), Some("PipeWire"));
        std::fs::remove_dir_all(&runtime).unwrap();
    }
}
