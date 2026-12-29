package input

// Borrow mono PCM for this call only. Microphone input is a complete
// utterance. Synthesized blocks may be silent and share a duration limit.
@(export)
cv_pcm_v1 :: proc "c" (samples: [^]f32, count, previous: u64, rate, microphone: u32) -> u32 {
    if samples == nil || count == 0 || rate == 0 { return 0 }
    hz := u64(rate)
    if microphone != 0 {
        if rate < 8000 || rate > 192000 || count < hz/5 || count > hz*31 { return 0 }
    } else {
        limit := hz*180
        if previous > limit || count > limit-previous { return 0 }
    }
    audible := microphone == 0
    for i in 0..<count {
        // Reject infinities and all NaN payloads, including after speech.
        bits := transmute(u32)samples[i] & 0x7fff_ffff
        if bits >= 0x7f80_0000 { return 0 }
        if bits >= transmute(u32)f32(0.001) { audible = true }
    }
    return u32(audible)
}

// Process at most one source block. The caller handles queueing and timing.
// pos carries a fractional source index across device buffers.
@(export)
cv_resample_v2 :: proc "c" (src: [^]f32, n: int, dst: [^]f32, capacity, channels: int,
                            step: f64, pos: ^f64, first: ^int) -> int {
    if n <= 0 || channels <= 0 || step <= 0 { return 0 }
    frames := capacity/channels
    written := 0
    onset := -1
    x := pos^
    for written < frames && x >= 0 && x < f64(n) {
        i := int(x)
        a := src[i]
        b := src[min(i+1, n-1)]
        sample := clamp(a + (b-a)*f32(x-f64(i)), -1, 1)
        if onset < 0 && abs(sample) > 0.003 { onset = written }
        for channel in 0..<channels {
            dst[written*channels + channel] = sample
        }
        written += 1
        x += step
    }
    first^ = onset
    pos^ = x
    return written
}
