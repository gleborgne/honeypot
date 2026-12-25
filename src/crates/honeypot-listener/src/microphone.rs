//! The microphone.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, Sample, SampleFormat, SizedSample, StreamConfig};
use honeypot_dictation::{Device, Problem};
use sherpa_onnx::Wave;

use crate::Failure;

/// A sound file to hear instead of the microphone: for the tests, which have nobody to speak.
const INPUT: &str = "HONEYPOT_LISTENER_INPUT";

/// What the microphone gives: some sound (one channel, at [`Microphone::rate`]), or its end.
pub type Heard = Result<Vec<f32>, Failure>;

/// An open microphone. Dropped, it closes.
pub struct Microphone {
    pub rate: i32,
    _source: Source,
}

enum Source {
    Device { _stream: cpal::Stream },
    File { stop: Arc<AtomicBool> },
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Self::File { stop } = self {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

fn failure(e: &cpal::Error) -> Failure {
    let problem = match e.kind() {
        ErrorKind::PermissionDenied => Problem::MicrophoneRefused,
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => Problem::NoMicrophone,
        _ => Problem::Microphone,
    };
    Failure::new(problem, e)
}

/// The microphones of this computer.
pub fn devices() -> Result<Vec<Device>, Failure> {
    let devices = cpal::default_host()
        .input_devices()
        .map_err(|e| failure(&e))?;
    Ok(devices
        .filter_map(|device| {
            Some(Device {
                id: device.id().ok()?.to_string(),
                name: device.description().ok()?.name().to_owned(),
            })
        })
        .collect())
}

/// Opens the microphone `id`, or the one of the system. `heard` runs on a thread of the system.
pub fn open(
    id: Option<&str>,
    heard: impl Fn(Heard) + Clone + Send + 'static,
) -> Result<Microphone, Failure> {
    if let Some(file) = std::env::var_os(INPUT) {
        return play(&file.to_string_lossy(), heard);
    }
    let host = cpal::default_host();
    let device = match id {
        Some(id) => id.parse().ok().and_then(|id| host.device_by_id(&id)),
        None => host.default_input_device(),
    }
    .ok_or_else(|| Failure::new(Problem::NoMicrophone, id.unwrap_or_default()))?;
    let config = device.default_input_config().map_err(|e| failure(&e))?;
    let format = config.sample_format();
    let config: StreamConfig = config.into();
    let stream = match format {
        SampleFormat::F32 => stream::<f32>(&device, config, heard),
        SampleFormat::I16 => stream::<i16>(&device, config, heard),
        SampleFormat::I32 => stream::<i32>(&device, config, heard),
        SampleFormat::I24 => stream::<cpal::I24>(&device, config, heard),
        SampleFormat::U8 => stream::<u8>(&device, config, heard),
        SampleFormat::I8 => stream::<i8>(&device, config, heard),
        other => Err(Failure::new(Problem::Microphone, other)),
    }?;
    stream.play().map_err(|e| failure(&e))?;
    Ok(Microphone {
        rate: config.sample_rate as i32,
        _source: Source::Device { _stream: stream },
    })
}

fn stream<T>(
    device: &cpal::Device,
    config: StreamConfig,
    heard: impl Fn(Heard) + Clone + Send + 'static,
) -> Result<cpal::Stream, Failure>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let lost = heard.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &_| heard(Ok(one_channel(data, channels))),
            move |e: cpal::Error| match e.kind() {
                // The sound goes on.
                ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => {}
                _ => lost(Err(failure(&e))),
            },
            None,
        )
        .map_err(|e| failure(&e))
}

/// The mean of the channels.
fn one_channel<T>(data: &[T], channels: usize) -> Vec<f32>
where
    T: Sample,
    f32: FromSample<T>,
{
    data.chunks_exact(channels)
        .map(|frame| {
            let sum: f32 = frame.iter().map(|s| f32::from_sample(*s)).sum();
            sum / channels as f32
        })
        .collect()
}

/// Gives the sound of a file at the pace of a microphone, then silence.
fn play(file: &str, heard: impl Fn(Heard) + Send + 'static) -> Result<Microphone, Failure> {
    const PER_SECOND: usize = 50;
    let wave = Wave::read(file).ok_or_else(|| Failure::new(Problem::NoMicrophone, file))?;
    let (rate, sound) = (wave.sample_rate(), wave.samples().to_vec());
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let size = rate as usize / PER_SECOND;
        let mut sound = sound.chunks(size);
        while !stopped.load(Ordering::Relaxed) {
            heard(Ok(sound.next().map_or(vec![0.0; size], <[f32]>::to_vec)));
            std::thread::sleep(Duration::from_secs(1) / PER_SECOND as u32);
        }
    });
    Ok(Microphone {
        rate,
        _source: Source::File { stop },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_channels_become_one() {
        assert_eq!(one_channel(&[1.0_f32, 0.0, 0.5, 0.5], 2), [0.5, 0.5]);
        assert_eq!(one_channel(&[i16::MIN, 0], 1), [-1.0, 0.0]);
    }
}
