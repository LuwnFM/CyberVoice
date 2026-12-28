// Voice preview is independent from the game turn: it always plays on the
// Windows default output and never touches the configured game device.
export const PHRASE =
  "Hey, choom. I've got a job for you. Interested, or should I find someone else?";

export function createPreview(invoke, update) {
  let active = null, sequence = 0;
  const current = id => active?.id === id;

  async function stop() {
    if (!active) return;
    active = null;
    update({previewing: false});
    await invoke('preview_stop').catch(() => {});
  }

  async function toggle(voice, speed) {
    if (active) {
      await stop();
      return;
    }
    const turn = {id: ++sequence, voice, speed};
    active = turn;
    update({previewing: true, error: ''});
    try {
      await invoke('preview', {voice, speed});
    } catch (e) {
      if (current(turn.id)) update({error: String(e)});
    } finally {
      if (current(turn.id)) {
        active = null;
        update({previewing: false});
      }
    }
  }

  // A voice or speed change invalidates the pending preview.
  function invalidate() {
    if (active) stop();
  }

  return {toggle, stop, invalidate};
}
