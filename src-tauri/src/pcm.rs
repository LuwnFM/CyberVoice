#[cfg(feature = "odin-input")]
pub fn valid(data: &[f32], previous: usize, rate: u32, mic: bool) -> bool {
    unsafe extern "C" {
        fn cv_pcm_v1(data: *const f32, count: u64, previous: u64, rate: u32, mic: u32) -> u32;
    }
    // SAFETY: Odin reads exactly this slice synchronously and retains no pointer.
    unsafe {
        cv_pcm_v1(
            data.as_ptr(),
            data.len() as u64,
            previous as u64,
            rate,
            mic.into(),
        ) != 0
    }
}

#[cfg(not(feature = "odin-input"))]
pub fn valid(data: &[f32], previous: usize, rate: u32, mic: bool) -> bool {
    let hz = rate as usize;
    if mic {
        if !(8000..=192000).contains(&rate)
            || !(hz / 5..=hz * 31).contains(&data.len())
            || !data.iter().any(|v| v.abs() >= 0.001)
        {
            return false;
        }
    } else if previous.saturating_add(data.len()) > hz.saturating_mul(180) {
        return false;
    }
    !data.is_empty() && data.iter().all(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_and_stream_limits() {
        let mut data = [0.; 3200];
        assert!(!valid(&data, 0, 16000, true));
        data[0] = -0.001;
        assert!(valid(&data, 0, 16000, true));
        assert!(!valid(&data[..3199], 0, 16000, true));
        assert!(valid(&[0.], 24000 * 180 - 1, 24000, false));
        assert!(!valid(&[0.], 24000 * 180, 24000, false));
        data[3199] = f32::NAN;
        assert!(!valid(&data, 0, 16000, true));
        assert!(!valid(&data, 0, 24000, false));
    }
}
