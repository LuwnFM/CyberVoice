use cpal::{
    Device, SampleFormat, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use cybervoice::Result;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    thread::sleep,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Control {
    pub released: AtomicBool,
    pub cancelled: AtomicBool,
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

pub fn capture(name: &str, job: &Arc<Control>) -> Result<(i32, Vec<f32>)> {
    job.check()?;
    let (device, cfg) = select(name, true)?;
    let rate = cfg.sample_rate.0 as usize;
    let channels = cfg.channels as usize;
    let limit = rate * 30;
    let buffer = Arc::new(Mutex::new(Vec::with_capacity(limit)));
    let write = buffer.clone();
    let failure = job.clone();
    let stream = device
        .build_input_stream(
            &cfg,
            move |data: &[f32], _| {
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
    while !job.released.load(SeqCst) {
        job.check()?;
        if start.elapsed() > Duration::from_secs(30) {
            return Err("Лимит записи 30 с. Повторите короче.".into());
        }
        sleep(Duration::from_millis(8));
    }
    drop(stream);
    job.check()?;
    let pcm = std::mem::take(&mut *buffer.lock().map_err(error)?);
    Ok((rate as i32, pcm))
}

pub fn play(name: &str, rate: u32, samples: Vec<f32>, job: &Arc<Control>) -> Result<()> {
    job.check()?;
    let (device, cfg) = select(name, false)?;
    let channels = cfg.channels as usize;
    let step = rate as f64 / cfg.sample_rate.0 as f64;
    let timeout = Duration::from_secs_f64(samples.len() as f64 / rate as f64 + 4.);
    let mut pos = 0.;
    let done = Arc::new(AtomicBool::new(false));
    let end = done.clone();
    let failure = job.clone();
    let interrupt = job.clone();
    let stream = device
        .build_output_stream(
            &cfg,
            move |data: &mut [f32], _| {
                if interrupt.cancelled.load(SeqCst) {
                    data.fill(0.);
                    return;
                }
                for frame in data.chunks_exact_mut(channels) {
                    let i = pos as usize;
                    let a = samples.get(i).copied().unwrap_or_default();
                    let b = samples.get(i + 1).copied().unwrap_or_default();
                    frame.fill((a + (b - a) * ((pos - i as f64) as f32)).clamp(-1., 1.));
                    pos += step;
                }
                if pos > samples.len() as f64 + rate as f64 * 0.15 {
                    end.store(true, SeqCst);
                }
            },
            move |_| failure.failed.store(true, SeqCst),
            None,
        )
        .map_err(error)?;
    stream.play().map_err(error)?;
    let start = Instant::now();
    while !done.load(SeqCst) {
        job.check()?;
        if start.elapsed() > timeout {
            return Err("Выход не отвечает".into());
        }
        sleep(Duration::from_millis(10));
    }
    Ok(())
}
