#[cfg(feature = "odin-input")]
pub fn fill(
    src: &[f32],
    dst: &mut [f32],
    channels: usize,
    step: f64,
    pos: &mut f64,
) -> (usize, Option<usize>) {
    unsafe extern "C" {
        fn cv_resample_v2(
            src: *const f32,
            n: usize,
            dst: *mut f32,
            capacity: usize,
            channels: usize,
            step: f64,
            pos: *mut f64,
            first: *mut isize,
        ) -> usize;
    }
    let mut first: isize = -1;
    // SAFETY: slices are disjoint, lengths are in samples. No pointer escapes.
    let written = unsafe {
        cv_resample_v2(
            src.as_ptr(),
            src.len(),
            dst.as_mut_ptr(),
            dst.len(),
            channels,
            step,
            pos,
            &mut first,
        )
    };
    (written, usize::try_from(first).ok())
}

#[cfg(any(test, not(feature = "odin-input")))]
fn reference(
    src: &[f32],
    dst: &mut [f32],
    channels: usize,
    step: f64,
    pos: &mut f64,
) -> (usize, Option<usize>) {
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
    let first = dst[..written * channels]
        .chunks_exact(channels)
        .position(|frame| frame[0].abs() > 0.003);
    (written, first)
}

#[cfg(not(feature = "odin-input"))]
pub fn fill(
    src: &[f32],
    dst: &mut [f32],
    channels: usize,
    step: f64,
    pos: &mut f64,
) -> (usize, Option<usize>) {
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

#[test]
fn first_sound_is_relative_to_written_frames() {
    let src = [0., 0.003, -0.003, -0.004, 0.2];
    let mut pos = 0.;
    let mut stereo = [1.; 4];
    assert_eq!(fill(&src, &mut stereo, 2, 1., &mut pos), (2, None));
    assert_eq!(fill(&src, &mut stereo, 2, 1., &mut pos), (2, Some(1)));
    assert_eq!(fill(&src, &mut stereo, 2, 1., &mut pos), (1, Some(0)));
    assert_eq!(fill(&src, &mut stereo, 2, 1., &mut pos), (0, None));
}
