// Each turn owns its microphone, preview and output. Never send a late result
// to the speaker after the user has cancelled or started another turn.
export function createFlow(invoke, update) {
  let active;
  const set = patch => update(patch);

  async function run(kind, prefs) {
    if (active) return;
    const turn = {kind, released:false};
    active = turn;
    const alive = () => active === turn && !turn.cancelled;
    const start = performance.now();
    const stage = phase => set({phase, error:'', elapsed:''});
    try {
      stage(kind === 'record' ? 'recording' : kind === 'speak' ? 'speaking' : 'translating');
      await invoke('begin');
      if (!alive()) return;
      let {ru, en, slang, auto, input, output, voice, speed} = prefs;
      const task = data => invoke('process', {task:data});
      if (kind === 'record') {
        if (turn.released) throw new Error('Удерживайте кнопку во время записи');
        ru = await task({kind:'record', device:input});
        if (!alive()) return;
        set({ru, en:''});
      }
      if (kind !== 'speak') {
        stage('translating');
        set({en:''});
        en = await task({kind:'translate',text:ru,slang});
        if (!alive()) return;
        set({en});
      }
      if (kind === 'speak' || kind === 'send' || (kind === 'record' && auto)) {
        stage('speaking');
        await task({kind:'speak',text:en,voice,speed,device:output});
      }
      if (alive()) set({elapsed:((performance.now()-start)/1000).toFixed(1)});
    } catch (e) {
      if (alive()) set({error:e.message || String(e)});
    } finally {
      if (turn.cancelled) await turn.stop;
      if (active === turn) {active = undefined; set({phase:'idle'});}
    }
  }
  function release() {
    if (active?.kind !== 'record' || active.released || active.cancelled) return;
    active.released = true;
    set({phase:'recognizing'});
    invoke('finish',{cancel:false}).catch(e=>set({error:String(e)}));
  }
  function cancel() {
    if (!active || active.cancelled) return;
    active.cancelled = true;
    set({phase:'stopping'});
    active.stop = invoke('finish',{cancel:true}).catch(e=>set({error:String(e)}));
  }
  return {run,release,cancel};
}
