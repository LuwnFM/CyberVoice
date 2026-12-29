//! Shared IPC and GPU budget logic. The desktop links this module without native inference.
use serde::{Deserialize, Serialize};
mod plan;
pub use plan::*;
pub const PROTOCOL: u32 = 1;
pub type Result<T> = std::result::Result<T, String>;
pub fn validate(s: &str, limit: usize) -> Result<()> {
    if s.trim().is_empty() || s.contains('\0') || s.chars().count() > limit {
        return Err(format!("Введите реплику длиной от 1 до {limit} символов"));
    }
    Ok(())
}
pub fn threads(stage: &str, fallback: i32, max: i32) -> i32 {
    std::env::var(format!("CYBERVOICE_{stage}_THREADS"))
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n| (1..=max).contains(n))
        .unwrap_or(fallback)
}

#[derive(Default, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Cpu,
    Auto,
    #[serde(alias = "gpu")]
    Hybrid,
    Gaming,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    pub budget: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Cpu,
            budget: PREFERRED_LIMIT_MIB,
        }
    }
}
impl Settings {
    /// Estimated translation budget and minimum free headroom, both in MiB.
    pub fn limits(self) -> (u64, u64) {
        match self.mode {
            Mode::Cpu => (0, 0),
            Mode::Auto => (self.budget.min(PREFERRED_LIMIT_MIB), 1536),
            Mode::Hybrid => (self.budget.min(HARD_LIMIT_MIB), 512),
            Mode::Gaming => (self.budget.min(640), 2048),
        }
    }

    pub fn validate(self) -> Result<Self> {
        if !(256..=HARD_LIMIT_MIB).contains(&self.budget) || !self.budget.is_multiple_of(64) {
            return Err("Бюджет VRAM должен быть от 256 до 1024 МиБ с шагом 64.".into());
        }
        Ok(self)
    }
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
pub struct Status {
    pub device: String,
    pub layers: u32,
    pub estimate: u64,
    pub used: Option<u64>,
    pub peak: Option<u64>,
    pub reason: String,
}
#[derive(Serialize, Deserialize)]
pub enum Message {
    Ready(u32, Status),
    Delta(String),
    Memory(u64),
    Text(String),
    Failure(String),
}

#[test]
fn profile_limits() {
    let limits = |mode, budget| Settings { mode, budget }.limits();
    assert_eq!(limits(Mode::Cpu, 768), (0, 0));
    assert_eq!(limits(Mode::Auto, 1024), (768, 1536));
    assert_eq!(limits(Mode::Gaming, 1024), (640, 2048));
    assert_eq!(limits(Mode::Gaming, 448), (448, 2048));
    assert_eq!(limits(Mode::Hybrid, 1024), (1024, 512));
}
