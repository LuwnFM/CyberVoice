use cpal::{
    Device, SampleFormat, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use cybervoice::{Chunk, Engine, Result};
use std::{
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        mpsc::{Receiver, TryRecvError},
    },
    thread::sleep,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Control {
    pub released: AtomicBool,
    pub cancelled: Arc<AtomicBool>,
    pub start: OnceLock<Instant>,
    /// Set when the user releases the push-to-talk key, so ASR time can be
    /// separated from the time the phrase was spoken.
    pub released_at: OnceLock<Instant>,
    failed: AtomicBool,
}
impl Control {
    pub fn check(&self) -> Result<()> {
        if self.cancelled.load(SeqCst) {
            return Err("Отменено".into());
        }
        if self.failed.load(SeqCst) {
            return Err("Пропало аудиоустройство".into());
        }
        Ok(())
    }
}
fn error(e: impl ToString) -> String {
    e.to_string()
}
fn list(input: bool) -> Result<Vec<Device>> {
    let host = cpal::default_host();
    Ok(if input {
        host.input_devices()
    } else {
        host.output_devices()
    }
    .map_err(error)?
    .collect())
}
pub fn names(input: bool) -> Result<Vec<String>> {
    Ok(list(input)?.iter().filter_map(|d| d.name().ok()).collect())
}

/// Names that reliably identify a virtual audio cable used for game voice chat.
pub fn is_virtual_cable(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "cable",
        "vb-audio",
        "voicemeeter",
        "virtual audio",
        "virtual cable",
        "virtual mic",
        "virtual speaker",
        "virtual line",
    ]
    .iter()
    .any(|p| n.contains(p))
}

/// Resolve the Windows default playback device for voice preview.
///
/// Preview must never reach the game voice cable, so a virtual cable is
/// rejected instead of being used as a fallback. The returned name is passed
/// back to [`play`] so the route cannot change between the check and playback.
pub fn preview_route() -> Result<String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("Нет системного устройства воспроизведения. Подключите наушники или динамики.")?;
    let name = device.name().map_err(error)?;
    if is_virtual_cable(&name) {
        return Err(format!(
            "Системное устройство «{name}» похоже на виртуальный кабель. Выберите физические наушники или динамики в параметрах звука Windows."
        ));
    }
    Ok(name)
}
fn select(name: &str, input: bool) -> Result<(Device, StreamConfig)> {
    let host = cpal::default_host();
    let d = if name.is_empty() {
        if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        }
    } else {
        let options = list(input)?;
        let mut matching = options
            .into_iter()
            .filter(|d| d.name().is_ok_and(|n| n == name));
        let found = matching.next();
        if matching.next().is_some() {
            return Err("Одинаковые имена устройств. Переименуйте одно в Windows.".into());
        }
        found
    }
    .ok_or("Устройство недоступно. Проверьте настройки Windows.")?;
    let cfg = if input {
        d.default_input_config()
    } else {
        d.default_output_config()
    }
    .map_err(error)?;
    if cfg.sample_format() != SampleFormat::F32 {
        return Err("Для этой сборки требуется WASAPI shared float32".into());
    }
    Ok((d, cfg.into()))
}

pub fn capture(name: &str, job: &Arc<Control>, engine: &mut Engine, slang: bool) -> Result<String> {
    job.check()?;
    let (device, cfg) = select(name, true)?;
    let rate = cfg.sample_rate.0 as usize;
    let channels = cfg.channels as usize;
    let limit = rate * 30;
    let buffer = Arc::new(Mutex::new(Vec::with_capacity(limit)));
    let write = buffer.clone();
    let failure = job.clone();
    let recording = job.clone();
    let stream = device
        .build_input_stream(
            &cfg,
            move |data: &[f32], _| {
                if recording.released.load(SeqCst) {
                    return;
                }
                if let Ok(mut pcm) = write.lock() {
                    let n = limit - pcm.len();
                    pcm.extend(
                        data.chunks_exact(channels)
                            .take(n)
                            .map(|frame| frame.iter().sum::<f32>() / channels as f32),
                    );
                }
            },
            move |_| failure.failed.store(true, SeqCst),
            None,
        )
        .map_err(error)?;
    stream.play().map_err(error)?;
    let start = Instant::now();
    let mut checked = 0;
    let mut last_sound = 0;
    let mut attempted = 0;
    let mut preview = None;
    while !job.released.load(SeqCst) {
        job.check()?;
        if start.elapsed() > Duration::from_secs(30) {
            return Err("Лимит записи 30 с. Повторите короче.".into());
        }
        // Speculate once per pause, at most once per second of new input.
        // Never translate or send tentative speech. The capture callback keeps
        // recording while the recognizer runs and stops accepting data on release.
        let snapshot = {
            let pcm = buffer.lock().map_err(error)?;
            if let Some(i) = pcm[checked..].iter().rposition(|v| v.abs() >= 0.003) {
                last_sound = checked + i + 1;
            }
            checked = pcm.len();
            if last_sound > attempted
                && checked >= attempted + rate
                && checked - last_sound >= rate / 6
            {
                attempted = checked;
                Some(pcm.clone())
            } else {
                None
            }
        };
        if let Some(pcm) = snapshot {
            preview = engine
                .recognize_with_slang(rate as i32, &pcm, slang)
                .ok()
                .map(|ru| (pcm.len(), ru));
        }
        sleep(Duration::from_millis(8));
    }
    drop(stream);
    job.check()?;
    let pcm = std::mem::take(&mut *buffer.lock().map_err(error)?);
    if pcm.len() == limit {
        return Err("Лимит записи 30 с. Повторите короче.".into());
    }
    if let Some((end, ru)) = preview
        && pcm[end..].iter().all(|v| v.abs() < 0.001)
    {
        return Ok(ru);
    }
    engine.recognize_with_slang(rate as i32, &pcm, slang)
}

pub fn play(
    name: &str,
    chunks: Receiver<Chunk>,
    job: &Arc<Control>,
    radio_key: Option<u16>,
    mut onset: impl FnMut(u64),
) -> Result<(u64, u64)> {
    job.check()?;
    let (device, cfg) = select(name, false)?;
    let channels = cfg.channels as usize;
    let hz = cfg.sample_rate.0 as f64;
    let start = *job.start.get_or_init(Instant::now);
    let first = Arc::new(AtomicU64::new(0));
    let mark = first.clone();
    let done = Arc::new(AtomicBool::new(false));
    let end = done.clone();
    let failure = job.clone();
    let interrupt = job.clone();
    // Do not open the game mic during model loading or before any PCM exists.
    let first_chunk = loop {
        job.check()?;
        match chunks.recv_timeout(Duration::from_millis(12)) {
            Ok(chunk) => break chunk,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("Нет звука".into()),
            Err(_) => continue,
        }
    };
    let mut current = Some(first_chunk);
    let mut pos = 0.0_f64;
    let mut drained = 0;
    let ready = Arc::new(AtomicBool::new(false));
    let enabled = ready.clone();
    let stream = device
        .build_output_stream(
            &cfg,
            move |data: &mut [f32], _| {
                data.fill(0.);
                if !enabled.load(SeqCst) || interrupt.cancelled.load(SeqCst) {
                    return;
                }
                let frames = data.len() / channels;
                for (offset, frame) in data.chunks_exact_mut(channels).enumerate() {
                    if current.is_none() {
                        match chunks.try_recv() {
                            Ok(chunk) => current = Some(chunk),
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                // Let the final WASAPI buffers drain before dropping the stream.
                                drained += frames - offset;
                                if drained > (hz * 0.15) as usize {
                                    end.store(true, SeqCst);
                                }
                                break;
                            }
                        }
                    }
                    let chunk = current.as_ref().unwrap();
                    let i = pos as usize;
                    let a = chunk.samples[i];
                    let b = chunk.samples.get(i + 1).copied().unwrap_or(a);
                    let value = (a + (b - a) * ((pos - i as f64) as f32)).clamp(-1., 1.);
                    frame.fill(value);
                    if value.abs() > 0.003 && mark.load(SeqCst) == 0 {
                        let ms = start.elapsed().as_millis() as u64;
                        mark.store(ms + (offset as f64 * 1000. / hz) as u64 + 1, SeqCst);
                    }
                    pos += chunk.rate as f64 / hz;
                    if pos >= chunk.samples.len() as f64 {
                        pos = 0.;
                        current = None;
                    }
                }
            },
            move |_| failure.failed.store(true, SeqCst),
            None,
        )
        .map_err(error)?;
    let guard = radio_key
        .map(|vk| crate::radio::Transmission::start(vk, job))
        .transpose()?;
    if let Some(tx) = &guard {
        for _ in 0..10 {
            sleep(Duration::from_millis(10));
            job.check()?;
            tx.check()?;
        }
    }
    job.check()?;
    stream.play().map_err(error)?;
    ready.store(true, SeqCst);
    let open_ms = start.elapsed().as_millis() as u64;
    let opened = Instant::now();
    let mut reported = false;
    while !done.load(SeqCst) {
        job.check()?;
        if let Some(tx) = &guard {
            tx.check()?;
        }
        let ms = first.load(SeqCst);
        if ms > 0 && !reported {
            onset(ms - 1);
            reported = true;
        }
        if opened.elapsed() > Duration::from_secs(300) {
            return Err("Выход не отвечает".into());
        }
        sleep(Duration::from_millis(8));
    }
    job.check()?;
    let first_ms = first
        .load(SeqCst)
        .checked_sub(1)
        .ok_or("Нет звука".to_owned())?;
    Ok((first_ms, open_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_virtual_cables() {
        for name in [
            "CABLE Input (VB-Audio Virtual Cable)",
            "CABLE Output (VB-Audio Virtual Cable)",
            "VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)",
            "Virtual Audio Cable",
        ] {
            assert!(is_virtual_cable(name), "{name}");
        }
        for name in [
            "Speakers (Realtek(R) Audio)",
            "Headphones (WH-1000XM4)",
            "LG UltraGear",
        ] {
            assert!(!is_virtual_cable(name), "{name}");
        }
    }
}
