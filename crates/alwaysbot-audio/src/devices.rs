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

fn device_error(e: impl std::fmt::Display) -> AudioError {
    AudioError::Device(e.to_string())
}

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
    let _silence = gag::Gag::stderr().ok();
    work()
}

/// A microphone or a set of speakers the user can pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// What goes into `voice.input_device` or `voice.output_device`. Empty
    /// for the system default, which is what leaving the setting out means.
    pub name: String,
    /// A name a person recognises, such as "USB Webcam".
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

/// The sound cards' devices under names people recognise.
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

/// Finds the device by name. A named device that cannot be had is replaced
/// by the system default, with a note for the user: a bot that still hears
/// and speaks is worth more than the exact device.
fn find(direction: Direction, name: Option<&str>) -> Result<(Device, Option<String>), AudioError> {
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
            return Ok((device, None));
        }
        let default = match direction {
            Direction::Capture => host.default_input_device(),
            Direction::Playback => host.default_output_device(),
        }
        .ok_or_else(|| AudioError::Device(nothing.to_string()))?;
        let note = name
            .filter(|_| wanted.is_some())
            .map(|name| fallback_note(kind, name.trim()));
        Ok((default, note))
    })
}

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
        let (device, note) = find(Direction::Capture, name)?;
        let supported = quietly(|| device.default_input_config()).map_err(device_error)?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let mut resampler = Resampler::new(config.sample_rate.0, config.channels, SAMPLE_RATE);
        let mut send: Box<dyn FnMut(Vec<f32>) + Send> = match echo {
            None => Box::new(move |frame| {
                let _ = frames.send(frame);
            }),
            Some((tap, mut canceller)) => {
                // The played sound is matched with the frame here, as it is
                // recorded; cancelling runs on its own thread, away from the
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
        let mut deliver = move |samples: &[f32]| {
            let frame = resampler.process(samples);
            if !frame.is_empty() {
                send(frame);
            }
        };
        let on_error = |e| eprintln!("microphone error: {e}");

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
        .map_err(device_error)?;
        quietly(|| stream.play()).map_err(device_error)?;
        Ok(Self {
            _stream: stream,
            note,
        })
    }
}

/// Plays synthesised speech on the speakers.
pub struct SpeakerPlayer {
    device: Device,
    /// Gets a copy of everything played, for the echo canceller.
    tap: Option<EchoTap>,
    /// Set when the named speakers could not be used and the system default
    /// took their place. Show it to the user.
    pub note: Option<String>,
}

impl SpeakerPlayer {
    pub fn new(device_name: Option<String>) -> Result<Self, AudioError> {
        // Found once: looking for a device by name tries every device.
        let (device, note) = find(Direction::Playback, device_name.as_deref())?;
        Ok(Self {
            device,
            tap: None,
            note,
        })
    }

    /// Hands a copy of everything played to `tap`, for the echo canceller.
    pub fn with_echo_tap(mut self, tap: EchoTap) -> Self {
        self.tap = Some(tap);
        self
    }
}

impl Player for SpeakerPlayer {
    fn play(&mut self, audio: &Pcm, stop: &AtomicBool) -> Result<(), AudioError> {
        if audio.samples.is_empty() {
            return Ok(());
        }
        let device = &self.device;
        let supported = quietly(|| device.default_output_config()).map_err(device_error)?;
        if supported.sample_format() != SampleFormat::F32 {
            return Err(AudioError::Device(format!(
                "the speakers use an unsupported sample format ({:?})",
                supported.sample_format()
            )));
        }
        let config: StreamConfig = supported.into();
        let channels = usize::from(config.channels);

        // Convert once to the device's rate; every channel gets the same sound.
        let floats: Vec<f32> = audio
            .samples
            .iter()
            .map(|s| f32::from(*s) / 32768.0)
            .collect();
        let mono = Resampler::new(audio.sample_rate, 1, config.sample_rate.0).process(&floats);
        let seconds = mono.len() as f32 / config.sample_rate.0 as f32;
        // The same sound at the microphone's rate, handed to the tap as the
        // speakers take it.
        let tap = self.tap.clone();
        let reference = match &tap {
            Some(_) => Resampler::new(audio.sample_rate, 1, SAMPLE_RATE).process(&floats),
            None => Vec::new(),
        };
        let mut tapped = 0usize;

        let position = Arc::new(Mutex::new(0usize));
        let done = Arc::new(AtomicBool::new(false));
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
                |e| eprintln!("speaker error: {e}"),
                None,
            )
        })
        .map_err(device_error)?;
        quietly(|| stream.play()).map_err(device_error)?;

        // Wait for the end, a stop request, or a stalled device.
        let deadline = std::time::Instant::now() + Duration::from_secs_f32(seconds + 2.0);
        while !done.load(Ordering::SeqCst)
            && !stop.load(Ordering::SeqCst)
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

pub use crate::speech::chime;

#[cfg(test)]
mod tests {
    use super::*;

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
                Ok((_, note)) => {
                    let note = note.expect("a fallback is always explained");
                    assert!(note.contains("alwaysbot-no-such-device"), "{note}");
                    assert!(note.contains("system default"), "{note}");
                }
                Err(error) => assert!(error.to_string().contains("found"), "{error}"),
            }
        }
        if let Ok((_, note)) = find(Direction::Capture, None) {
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
