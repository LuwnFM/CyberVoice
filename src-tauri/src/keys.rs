// Only watch the configured keys while the game is foreground. On entry,
// seed the state without firing for a key held across a focus change.
#[derive(Default)]
pub struct Edges {
    previous: Option<[bool; 4]>,
    recording: bool,
}
impl Edges {
    pub fn update(
        &mut self,
        keys: Option<[bool; 4]>,
        eligible: [bool; 4],
        mut fire: impl FnMut(&'static str, bool),
    ) {
        let old = self.previous;
        self.previous = keys;
        if self.recording && !keys.is_some_and(|k| k[1]) {
            self.recording = false;
            fire("record", false);
        }
        let (Some(before), Some(now)) = (old, keys) else {
            return;
        };
        for (i, name) in ["text", "record", "confirm", "stop"]
            .into_iter()
            .enumerate()
        {
            if eligible[i] && now[i] && !before[i] {
                if i == 1 {
                    self.recording = true;
                }
                fire(name, true);
            }
        }
    }
}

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
