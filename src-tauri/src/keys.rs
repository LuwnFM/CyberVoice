#[cfg(any(test, not(feature = "odin-input")))]
#[path = "rust_edges.rs"]
mod reference;
#[cfg(not(feature = "odin-input"))]
pub use reference::Edges;

#[cfg(feature = "odin-input")]
mod native {
    unsafe extern "C" {
        fn cv_edges_v1(previous: u32, held: u32, eligible: u32, focused: u32) -> u32;
    }
    #[derive(Default)]
    pub struct Edges(pub(super) u32);

    pub(super) fn mask(input: [bool; 4]) -> u32 {
        input
            .into_iter()
            .enumerate()
            .fold(0, |bits, (i, key)| bits | (u32::from(key) << i))
    }
    impl Edges {
        pub fn update(
            &mut self,
            keys: Option<[bool; 4]>,
            eligible: [bool; 4],
            mut fire: impl FnMut(&'static str, bool),
        ) {
            // SAFETY: four by-value u32 inputs, no borrowed memory or callbacks.
            let result = unsafe {
                cv_edges_v1(
                    self.0,
                    keys.map_or(0, mask),
                    mask(eligible),
                    u32::from(keys.is_some()),
                )
            };
            self.0 = result & 63;
            if result & (1 << 12) != 0 {
                fire("record", false);
            }
            for (i, name) in ["text", "record", "confirm", "stop"]
                .into_iter()
                .enumerate()
            {
                if result & (1 << (8 + i)) != 0 {
                    fire(name, true);
                }
            }
        }
    }
}
#[cfg(feature = "odin-input")]
pub use native::Edges;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typing_and_held_keys_cannot_confirm_on_refocus() {
        let mut edges = Edges::default();
        let mut events = vec![];
        let h = Some([false, false, true, false]);
        let idle = Some([false; 4]);
        for keys in [idle, None, None, h, h, idle, h, h, None] {
            edges.update(keys, [true; 4], |a, b| events.push((a, b)));
        }
        assert_eq!(events, [("confirm", true)]);
    }
    #[test]
    fn recording_releases_once_on_focus_loss() {
        let mut edges = Edges::default();
        let mut events = vec![];
        let rec = Some([false, true, false, false]);
        for keys in [
            Some([false; 4]),
            rec,
            rec,
            None,
            None,
            rec,
            Some([false; 4]),
        ] {
            edges.update(keys, [true; 4], |a, b| events.push((a, b)));
        }
        assert_eq!(events, [("record", true), ("record", false)]);
    }

    #[test]
    fn releasing_modifiers_does_not_activate_a_second_action() {
        let mut edges = Edges::default();
        let mut events = vec![];
        let held = Some([true, false, true, false]);
        for (keys, mods) in [
            (Some([false; 4]), [false; 4]),
            (held, [true, false, false, false]),
            (held, [false, false, true, false]),
        ] {
            edges.update(keys, mods, |a, b| events.push((a, b)));
        }
        assert_eq!(events, [("text", true)]);
    }
}

#[cfg(all(test, feature = "odin-input"))]
#[test]
fn odin_matches_rust_for_every_reachable_input_transition() {
    let keys = |n: u32| std::array::from_fn(|i| n & (1 << i) != 0);
    let mut count = 0;
    for old in 0..64 {
        if (old != 0 && old & 16 == 0) || (old & 32 != 0 && old & 2 == 0) {
            continue;
        }
        for held in 0..=16 {
            for allowed in 0..16 {
                let mut rust = reference::Edges {
                    previous: (old != 0).then(|| keys(old)),
                    recording: old & 32 != 0,
                };
                let mut odin = Edges(old);
                let input = (held < 16).then(|| keys(held));
                let mut expected = Vec::new();
                let mut actual = Vec::new();
                rust.update(input, keys(allowed), |n, p| expected.push((n, p)));
                odin.update(input, keys(allowed), |n, p| actual.push((n, p)));
                assert_eq!(actual, expected, "{old} {held} {allowed}");
                let after = rust.previous.map_or(0, |k| 16 | native::mask(k))
                    | (u32::from(rust.recording) << 5);
                assert_eq!(odin.0, after);
                count += 1;
            }
        }
    }
    assert_eq!(count, 6800);
}
