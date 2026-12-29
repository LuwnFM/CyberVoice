package input

// Interleaved float32 in, complete mono frames out. Discard a partial frame.
@(export)
cv_mono_v1 :: proc "c" (src: [^]f32, n, channels: int, dst: [^]f32, capacity: int) -> int {
    if channels <= 0 || n <= 0 || capacity <= 0 { return 0 }
    frames := min(n/channels, capacity)
    for i in 0..<frames {
        sum: f32
        for c in 0..<channels { sum += src[i*channels+c] }
        dst[i] = sum/f32(channels)
    }
    return frames
}

// State contains the scanned length, end of the last sound, and last ASR attempt.
// The input grows monotonically for the lifetime of one recording.
@(export)
cv_pause_v1 :: proc "c" (pcm: [^]f32, n, hz: int, state: ^[3]int) -> u32 {
    checked, sound, attempted := state[0], state[1], state[2]
    if hz <= 0 || n < checked { return 0 }
    for i := n; i > checked; i -= 1 {
        if abs(pcm[i-1]) >= 0.003 {
            sound = i
            break
        }
    }
    state[0], state[1] = n, sound
    if sound > attempted && n-attempted >= hz && n-sound >= hz/6 {
        state[2] = n
        return 1
    }
    return 0
}

@(export)
cv_quiet_v1 :: proc "c" (pcm: [^]f32, n: int) -> u32 {
    for i in 0..<n {
        if !(abs(pcm[i]) < 0.001) { return 0 }
    }
    return 1
}
