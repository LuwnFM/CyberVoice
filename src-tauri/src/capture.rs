// One state per recording. All counts refer to mono samples, not bytes.
#[derive(Default, Debug, PartialEq)]
#[repr(transparent)]
pub struct Pause([usize; 3]);

#[cfg(feature = "odin-input")]
mod native {
    use super::Pause;
    unsafe extern "C" {
        fn cv_mono_v1(
            src: *const f32,
            n: usize,
            channels: usize,
            dst: *mut f32,
            capacity: usize,
        ) -> usize;
        fn cv_pause_v1(pcm: *const f32, n: usize, hz: usize, state: *mut Pause) -> u32;
        fn cv_quiet_v1(pcm: *const f32, n: usize) -> u32;
    }

    pub fn mix(data: &[f32], channels: usize, dst: &mut [f32]) -> usize {
        // SAFETY: disjoint slices, synchronous borrow, lengths in samples.
        unsafe {
            cv_mono_v1(
                data.as_ptr(),
                data.len(),
                channels,
                dst.as_mut_ptr(),
                dst.len(),
            )
        }
    }
    pub fn preview(state: &mut Pause, pcm: &[f32], rate: usize) -> bool {
        // SAFETY: Odin scans only this slice and updates the three native words.
        unsafe { cv_pause_v1(pcm.as_ptr(), pcm.len(), rate, state) != 0 }
    }
    pub fn quiet(tail: &[f32]) -> bool {
        // SAFETY: read-only for the duration of this call.
        unsafe { cv_quiet_v1(tail.as_ptr(), tail.len()) != 0 }
    }
}
#[cfg(feature = "odin-input")]
pub use native::*;
#[cfg(not(feature = "odin-input"))]
pub use reference::*;

#[cfg(any(test, not(feature = "odin-input")))]
mod reference {
    use super::Pause;
    pub fn mix(data: &[f32], channels: usize, dst: &mut [f32]) -> usize {
        if channels == 0 {
            return 0;
        }
        let mut count = 0;
        for (frame, sample) in data.chunks_exact(channels).zip(dst) {
            *sample = frame.iter().sum::<f32>() / channels as f32;
            count += 1;
        }
        count
    }
    pub fn preview(state: &mut Pause, pcm: &[f32], rate: usize) -> bool {
        let [checked, last_sound, attempted] = &mut state.0;
        if rate == 0 || pcm.len() < *checked {
            return false;
        }
        if let Some(i) = pcm[*checked..].iter().rposition(|v| v.abs() >= 0.003) {
            *last_sound = *checked + i + 1;
        }
        *checked = pcm.len();
        if *last_sound > *attempted
            && *checked >= *attempted + rate
            && *checked - *last_sound >= rate / 6
        {
            *attempted = *checked;
            return true;
        }
        false
    }
    pub fn quiet(tail: &[f32]) -> bool {
        tail.iter().all(|v| v.abs() < 0.001)
    }
}

pub fn append(pcm: &mut Vec<f32>, input: &[f32], channels: usize, limit: usize) {
    let Some(frames) = input.len().checked_div(channels) else {
        return;
    };
    let start = pcm.len();
    let n = frames.min(limit.saturating_sub(start));
    pcm.resize(start + n, 0.);
    let written = mix(input, channels, &mut pcm[start..]);
    pcm.truncate(start + written);
}

#[test]
fn downmix_and_limit() {
    let data: Vec<_> = (0..121).map(|i| (i - 60) as f32 / 60.).collect();
    for channels in [0, 1, 2, 3, 6, 8] {
        for limit in 1..=125 {
            let mut out = vec![2.];
            append(&mut out, &data, channels, limit);
            let mut expected = vec![2.; limit];
            let n = reference::mix(&data, channels, &mut expected[1..]);
            assert_eq!(out, &expected[..=n]);
        }
    }
}

#[test]
fn pauses_and_reuse() {
    for hz in [8000, 16000, 44100, 48000, 192000] {
        let mut data = vec![0.; hz * 4];
        data[hz - hz / 6 - 1] = -0.003;
        data[hz * 2] = 0.004;
        let mut state = Pause::default();
        let mut old = Pause::default();
        let mut attempts = vec![];
        for end in [
            0,
            hz - 1,
            hz,
            hz,
            hz * 2,
            hz * 2 + hz / 6,
            hz * 2 + hz / 6 + 1,
            hz * 4,
        ] {
            let samples = &data[..end];
            let next = preview(&mut state, samples, hz);
            assert_eq!(next, reference::preview(&mut old, samples, hz));
            assert_eq!(state, old);
            if next {
                attempts.push(end);
            }
        }
        assert_eq!(attempts, [hz, hz * 2 + hz / 6 + 1]);
    }
    assert!(quiet(&[]));
    for v in [0., -0.00099, 0.001, -0.001, f32::NAN, f32::INFINITY] {
        assert_eq!(quiet(&[0., v]), reference::quiet(&[0., v]));
    }
}
