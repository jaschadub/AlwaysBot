//! The microphone and the speakers, through the system's audio layer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};

use crate::resample::Resampler;
use crate::speech::{Pcm, Player};
use crate::{AudioError, SAMPLE_RATE};

fn device_error(e: impl std::fmt::Display) -> AudioError {
    AudioError::Device(e.to_string())
}

/// Names of the microphones the system offers.
pub fn input_names() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

/// Names of the speakers the system offers.
pub fn output_names() -> Vec<String> {
    cpal::default_host()
        .output_devices()
        .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

fn find_input(name: Option<&str>) -> Result<Device, AudioError> {
    let host = cpal::default_host();
    match name {
        None => host
            .default_input_device()
            .ok_or_else(|| AudioError::Device("no microphone found".to_string())),
        Some(name) => host
            .input_devices()
            .map_err(device_error)?
            .find(|d| d.name().is_ok_and(|n| n == name))
            .ok_or_else(|| AudioError::Device(format!("no microphone called \"{name}\""))),
    }
}

fn find_output(name: Option<&str>) -> Result<Device, AudioError> {
    let host = cpal::default_host();
    match name {
        None => host
            .default_output_device()
            .ok_or_else(|| AudioError::Device("no speakers found".to_string())),
        Some(name) => host
            .output_devices()
            .map_err(device_error)?
            .find(|d| d.name().is_ok_and(|n| n == name))
            .ok_or_else(|| AudioError::Device(format!("no speakers called \"{name}\""))),
    }
}

/// A running microphone capture. Dropping it stops the capture.
pub struct Microphone {
    _stream: Stream,
}

impl Microphone {
    /// Opens the microphone and sends mono 16 kHz frames to `frames` until
    /// the returned value is dropped.
    pub fn open(name: Option<&str>, frames: Sender<Vec<f32>>) -> Result<Self, AudioError> {
        let device = find_input(name)?;
        let supported = device.default_input_config().map_err(device_error)?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let mut resampler = Resampler::new(config.sample_rate.0, config.channels, SAMPLE_RATE);
        let mut deliver = move |samples: &[f32]| {
            let frame = resampler.process(samples);
            if !frame.is_empty() {
                let _ = frames.send(frame);
            }
        };
        let on_error = |e| eprintln!("microphone error: {e}");

        let stream = match format {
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
            other => {
                return Err(AudioError::Device(format!(
                    "the microphone uses an unsupported sample format ({other:?})"
                )))
            }
        }
        .map_err(device_error)?;
        stream.play().map_err(device_error)?;
        Ok(Self { _stream: stream })
    }
}

/// Plays synthesised speech on the speakers.
pub struct SpeakerPlayer {
    device_name: Option<String>,
}

impl SpeakerPlayer {
    pub fn new(device_name: Option<String>) -> Result<Self, AudioError> {
        // Fail early when there is nothing to play on.
        find_output(device_name.as_deref())?;
        Ok(Self { device_name })
    }
}

impl Player for SpeakerPlayer {
    fn play(&mut self, audio: &Pcm, stop: &AtomicBool) -> Result<(), AudioError> {
        if audio.samples.is_empty() {
            return Ok(());
        }
        let device = find_output(self.device_name.as_deref())?;
        let supported = device.default_output_config().map_err(device_error)?;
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

        let position = Arc::new(Mutex::new(0usize));
        let done = Arc::new(AtomicBool::new(false));
        let (cursor, finished) = (Arc::clone(&position), Arc::clone(&done));
        let stream = device
            .build_output_stream(
                &config,
                move |out: &mut [f32], _: &_| {
                    let mut at = cursor.lock().unwrap_or_else(|e| e.into_inner());
                    for frame in out.chunks_mut(channels) {
                        let value = mono.get(*at).copied().unwrap_or(0.0);
                        frame.fill(value);
                        *at += 1;
                    }
                    if *at >= mono.len() {
                        finished.store(true, Ordering::SeqCst);
                    }
                },
                |e| eprintln!("speaker error: {e}"),
                None,
            )
            .map_err(device_error)?;
        stream.play().map_err(device_error)?;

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

/// A short rising two-note sound that says "I'm listening".
pub fn chime() -> Pcm {
    let rate = 22_050u32;
    let mut samples = Vec::new();
    for pitch in [660.0f32, 990.0] {
        let len = rate as usize / 12;
        for n in 0..len {
            let t = n as f32 / rate as f32;
            let fade = (n as f32 / len as f32 * std::f32::consts::PI).sin();
            let value = (t * pitch * std::f32::consts::TAU).sin() * fade * 0.25;
            samples.push((value * f32::from(i16::MAX)) as i16);
        }
    }
    Pcm {
        samples,
        sample_rate: rate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chime_is_short_and_not_clipped() {
        let chime = chime();
        let seconds = chime.samples.len() as f32 / chime.sample_rate as f32;
        assert!((0.1..0.3).contains(&seconds));
        assert!(chime.samples.iter().all(|s| s.unsigned_abs() < 10_000));
        assert_eq!(chime.samples[0], 0);
    }

    #[test]
    fn an_unknown_device_name_is_an_error() {
        assert!(find_input(Some("alwaysbot-no-such-microphone")).is_err());
        assert!(find_output(Some("alwaysbot-no-such-speakers")).is_err());
    }
}
