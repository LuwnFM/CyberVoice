use super::{MIB, Mode, Settings, Status, client::Message};
use crate::{
    Result,
    translation::{self, Translator},
};
use std::{
    io::{self, BufRead, Write},
    time::Duration,
};
use windows::{Win32::Graphics::Dxgi::*, core::Interface};

fn send(msg: Message) {
    let mut out = io::stdout().lock();
    if serde_json::to_writer(&mut out, &msg).is_err()
        || writeln!(out).is_err()
        || out.flush().is_err()
    {
        std::process::exit(1)
    }
}

// One NVIDIA adapter only. Never attribute a different adapter's usage to CUDA.
fn adapter() -> Result<IDXGIAdapter3> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| e.to_string())?;
        let mut found = None;
        for i in 0..32 {
            let Ok(a) = factory.EnumAdapters1(i) else {
                break;
            };
            if a.GetDesc1().map_err(|e| e.to_string())?.VendorId == 0x10de {
                if found.is_some() {
                    return Err("Несколько NVIDIA GPU. Бюджет нельзя проверить.".into());
                }
                found = Some(a.cast::<IDXGIAdapter3>().map_err(|e| e.to_string())?);
            }
        }
        found.ok_or("NVIDIA GPU недоступна".into())
    }
}

fn memory(adapter: &IDXGIAdapter3, limit: u64) -> Result<u64> {
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }
        .map_err(|e| e.to_string())?;
    let used = info.CurrentUsage.div_ceil(MIB);
    if info.Budget == 0 || used > limit || info.CurrentUsage > info.Budget {
        return Err("Превышен бюджет видеопамяти или лимит Windows".into());
    }
    Ok(used)
}

pub fn run() {
    if let Err(e) = serve() {
        send(Message::Failure(e));
        std::process::exit(1)
    }
}
fn serve() -> Result<()> {
    let settings = serde_json::from_str::<Settings>(&std::env::args().nth(1).ok_or("Нет профиля")?)
        .map_err(|e| e.to_string())?
        .validate()?;
    if settings.mode == Mode::Cpu {
        return Err("Выбран CPU".into());
    }
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let file = root.join("models/translation.gguf");
    let shape = super::read_shape(&file).ok_or("Неизвестный формат GGUF")?;
    let bytes = file.metadata().map_err(|e| e.to_string())?.len();
    let auto = settings.mode == Mode::Auto;
    let budget = if auto {
        settings.budget.min(super::PREFERRED_LIMIT_MIB)
    } else {
        settings.budget
    };
    let plan = super::plan(bytes, shape, budget);
    if plan.layers == 0 {
        return Err("Бюджета недостаточно для переноса слоёв".into());
    }
    let adapter = adapter()?;
    memory(&adapter, budget)?;
    // DXGI samples cover this worker only. This guard can detect a spike,
    // but cannot prevent allocations made internally by the NVIDIA driver.
    let watch = adapter.clone();
    std::thread::spawn(move || {
        let mut previous = None;
        loop {
            match memory(&watch, budget) {
                Ok(n) => {
                    if previous != Some(n) {
                        previous = Some(n);
                        send(Message::Memory(n));
                    }
                }
                Err(e) => {
                    send(Message::Failure(e));
                    std::process::exit(1)
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    if !translation::backend()?.supports_gpu_offload() {
        return Err("Нет поддержки CUDA".into());
    }
    let device = llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .find(|d| d.backend.eq_ignore_ascii_case("CUDA"))
        .ok_or("Не найдено устройство CUDA")?;
    let reserve = if auto { 1536 } else { 512 };
    if (device.memory_free as u64) / MIB < budget + reserve {
        return Err("Недостаточно свободной VRAM с учётом резерва для игры".into());
    }
    let initial = memory(&adapter, budget)?;
    if initial.saturating_add(plan.estimated_mib - super::FIXED_OVERHEAD_MIB + 128) > budget {
        return Err("CUDA-контекст оставил слишком мало памяти".into());
    }
    let mt = Translator::load(&root, Some((device.index, plan.layers)))?;
    let used = memory(&adapter, budget)?;
    if used <= initial {
        return Err("DXGI не подтвердил размещение модели в VRAM".into());
    }
    send(Message::Ready(Status {
        device: device.description,
        layers: plan.layers,
        estimate: plan.estimated_mib,
        used: Some(used),
        peak: Some(used),
        reason: String::new(),
    }));
    for line in io::stdin().lock().lines() {
        let (ru, slang): (String, bool) =
            serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        crate::validate(&ru, 400)?;
        let text = mt.translate(&ru, slang, Default::default(), |_| Ok(()))?;
        send(Message::Memory(memory(&adapter, budget)?));
        send(Message::Text(text));
    }
    Ok(())
}
