// Only watch the configured keys while the game is foreground. On entry,
// seed the state without firing for a key held across a focus change.
#[derive(Default)]
pub struct Edges {
    pub(super) previous: Option<[bool; 4]>,
    pub(super) recording: bool,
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
