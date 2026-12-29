package tests

import "core:testing"
import "../input"

@(test)
pcm_boundaries :: proc(t: ^testing.T) {
    data: [1600]f32
    p := raw_data(data[:])
    validate :: input.cv_pcm_v1
    testing.expect(t, validate(p, 1600, 0, 8000, 1) == 0)
    data[0] = -0.001
    testing.expect(t, validate(p, 1600, 0, 8000, 1) == 1)
    testing.expect(t, validate(p, 1599, 0, 8000, 1) == 0)
    testing.expect(t, validate(p, 1600, 0, 7999, 1) == 0)
    testing.expect(t, validate(p, 1, 24000*180-1, 24000, 0) == 1)
    testing.expect(t, validate(p, 2, 24000*180-1, 24000, 0) == 0)
    testing.expect(t, validate(p, 1, ~u64(0), 24000, 0) == 0)
    bad := [3]u32{0x7fc0_0000, 0xff80_0000, 0x7f80_0000}
    for bits in bad {
        data[1599] = transmute(f32)bits
        testing.expect(t, validate(p, 1600, 0, 8000, 1) == 0)
        testing.expect(t, validate(p, 1600, 0, 24000, 0) == 0)
    }
}
