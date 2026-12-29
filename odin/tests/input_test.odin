package tests

import "core:testing"
import "../input"

// Structural port of keys.rs following the Rust-to-Odin guide. The production
// ABI packs flags so that neither side relies on the other's struct layout.
Keys :: [4]bool
Optional_Keys :: union { Keys }
Edges :: struct {
    previous: Optional_Keys,
    recording: bool,
}

update :: proc(e: ^Edges, keys: Optional_Keys, eligible: Keys) -> (events: u32) {
    before, had_focus := e.previous.(Keys)
    now, focused := keys.(Keys)
    e.previous = keys
    if e.recording && (!focused || !now[1]) {
        e.recording = false
        events |= 16
    }
    if focused && had_focus {
        for pressed, i in now {
            if eligible[i] && pressed && !before[i] {
                if i == 1 { e.recording = true }
                events |= 1 << uint(i)
            }
        }
    }
    return
}

unpack :: proc(bits: u32) -> (keys: Keys) {
    for _, i in keys { keys[i] = bits & (1 << uint(i)) != 0 }
    return
}

@(test)
every_transition :: proc(t: ^testing.T) {
    count := 0
    for old in u32(0)..<64 {
        // Only reachable states. Unfocused implies zero. A recording requires key 1.
        if old != 0 && old & 16 == 0 { continue }
        if old & 32 != 0 && old & 2 == 0 { continue }
        for current in u32(0)..<17 {
            for allowed in u32(0)..<16 {
                e := Edges{recording = old & 32 != 0}
                if old != 0 { e.previous = unpack(old) }
                keys: Optional_Keys
                if current < 16 { keys = unpack(current) }
                expected := update(&e, keys, unpack(allowed)) << 8
                if keys != nil { expected |= current | 16 }
                if e.recording { expected |= 32 }
                actual := input.cv_edges_v1(old, current & 15, allowed, u32(current < 16))
                testing.expect_value(t, actual, expected)
                count += 1
            }
        }
    }
    testing.expect_value(t, count, 6800)
}
