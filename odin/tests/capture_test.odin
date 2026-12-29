package tests

import "core:testing"
import "../input"

@(test)
capture_and_pause :: proc(t: ^testing.T) {
    stereo := [5]f32{1, -1, 0.5, 1, 1}
    mono: [3]f32
    n := input.cv_mono_v1(raw_data(stereo[:]), len(stereo), 2, raw_data(mono[:]), len(mono))
    testing.expect(t, n == 2 && mono[0] == 0 && mono[1] == 0.75)
    pcm: [8000]f32
    pcm[0] = 0.003
    state: [3]int
    ptr := raw_data(pcm[:])
    testing.expect(t, input.cv_pause_v1(ptr, 7999, 8000, &state) == 0)
    testing.expect(t, input.cv_pause_v1(ptr, 8000, 8000, &state) == 1)
    testing.expect(t, input.cv_pause_v1(ptr, 8000, 8000, &state) == 0)
    testing.expect(t, input.cv_quiet_v1(ptr, 8000) == 0)
    testing.expect(t, input.cv_quiet_v1(raw_data(pcm[1:]), 7999) == 1)
}

@(test)
chat_keys :: proc(t: ^testing.T) {
    combo := "Ctrl+Shift+F10"
    testing.expect(t, input.cv_bind_v1(raw_data(combo), len(combo), 0) == (5 << 16 | 0x79))
    testing.expect(t, input.cv_bind_v1(raw_data(combo), len(combo), 1) == 0)
    key := "KeyV"
    testing.expect(t, input.cv_bind_v1(raw_data(key), len(key), 1) == 0x56)
}
