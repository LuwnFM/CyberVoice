package input

// C ABI. Low four bits are text, record, confirm and stop. State bit 4
// means focused, bit 5 means a recording was actually started. Return
// the next state in the low byte, presses in bits 8..11 and release in bit 12.
@(export)
cv_edges_v1 :: proc "c" (previous, held, eligible, focused: u32) -> u32 {
    RECORD :: 2
    FOCUSED :: 16
    RECORDING :: 32
    RELEASE :: 1 << 12
    next: u32
    if previous & RECORDING != 0 {
        if focused == 0 || held & RECORD == 0 {
            next |= RELEASE
        } else {
            next |= RECORDING
        }
    }
    if focused != 0 {
        next |= FOCUSED | (held & 15)
        // Seed the current keys on focus gain. A held key is not a new press.
        if previous & FOCUSED != 0 {
            presses := held & eligible &~ previous & 15
            next |= presses << 8
            if presses & RECORD != 0 {
                next |= RECORDING
            }
        }
    }
    return next
}
