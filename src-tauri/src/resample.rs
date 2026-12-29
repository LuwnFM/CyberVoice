#[cfg(feature = "odin-input")]
pub fn fill(src: &[f32], dst: &mut [f32], channels: usize, step: f64, pos: &mut f64) -> usize {
    unsafe extern "C" {
        fn cv_resample_v1(
            src: *const f32,
            n: usize,
            dst: *mut f32,
            capacity: usize,
            channels: usize,
            step: f64,
            pos: *mut f64,
        ) -> usize;
    }
    // SAFETY: slices are disjoint, lengths are in samples. No pointer escapes.
    unsafe {
        cv_resample_v1(
            src.as_ptr(),
            src.len(),
            dst.as_mut_ptr(),
            dst.len(),
            channels,
            step,
            pos,
        )
    }
}

#[cfg(any(test, not(feature = "odin-input")))]
fn reference(src: &[f32], dst: &mut [f32], channels: usize, step: f64, pos: &mut f64) -> usize {
    let mut written = 0;
    for frame in dst.chunks_exact_mut(channels) {
        if *pos >= src.len() as f64 {
            break;
        }
        let i = *pos as usize;
        let a = src[i];
        let b = src.get(i + 1).copied().unwrap_or(a);
        frame.fill((a + (b - a) * ((*pos - i as f64) as f32)).clamp(-1., 1.));
        *pos += step;
        written += 1;
    }
    written
}

#[cfg(not(feature = "odin-input"))]
pub fn fill(src: &[f32], dst: &mut [f32], channels: usize, step: f64, pos: &mut f64) -> usize {
    reference(src, dst, channels, step, pos)
}

#[test]
fn same_output_across_device_buffers() {
    let src = [-1.4, 0.1, 0.2, 0.55, -0.75, 1.3, 0.4];
    for hz in [8000, 16000, 22050, 24000, 44100, 48000, 96000] {
        for channels in [1, 2, 6] {
            let step = 24000. / hz as f64;
            let (mut x, mut y) = (0., 0.);
            for _ in 0..16 {
                let mut actual = [42.; 19];
                let mut expected = actual;
                assert_eq!(
                    fill(&src, &mut actual, channels, step, &mut x),
                    reference(&src, &mut expected, channels, step, &mut y)
                );
                assert_eq!(x, y);
                for (a, b) in actual.iter().zip(expected) {
                    assert!((a - b).abs() <= f32::EPSILON);
                }
            }
        }
    }
}
