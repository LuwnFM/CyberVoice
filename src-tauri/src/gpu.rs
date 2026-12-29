pub use cv_mt::{Mode, Settings, Status};
mod client;
pub(crate) use client::{Worker, fallback};
pub use client::{available, label, status};
