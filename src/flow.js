// Only confirmation can open a playback device. Preparing speech fills the
// in-memory cache, so preview time can overlap synthesis without sending audio.
export function createFlow(invoke, update) {
  let active, sequence = 0;
  const seconds = ms => (ms / 1000).toFixed(2);
  const current = id => active?.id === id && !active?.cancelled;
  function onset([id,ms]) {
    if (current(id)) update({phase:'speaking',elapsed:seconds(ms)});
  }
  async function run(kind,prefs) {
    if (active || !['record','translate','confirm'].includes(kind)) return false;
    const turn = {kind,id:++sequence};
    active = turn;
    const alive = () => current(turn.id);
    const start = performance.now();
    const speak = kind==='confirm';
    const task = data => invoke('process',{task:data});
    const {en,slang,input,output,voice,speed,ptt} = prefs;
    let {ru} = prefs;
    try {
      update({phase:speak?'preparing':kind==='record'?'recording':'translating',
        error:'',elapsed:'', ...(!speak?{en:'', stats:null}:{})});
      await invoke('begin',{confirm:speak});
      if (!alive()) return false;
      if (speak) {
        if (!en.trim()) throw Error('Сначала получите перевод.');
        const {metrics,first,pcm,ptt:radio,prestarted} = await task({kind:'render',id:turn.id,
          text:en.trim(),transmit:ptt,voice,speed,device:output});
        if (!alive()) return false;
        update({elapsed:seconds(first),stats:{...metrics,pcm,radio,prestarted}});
        return true;
      }
      let asr = null;
      if (kind==='record') {
        if (turn.released) throw Error('Удерживайте клавишу во время записи.');
        const recorded = await task({kind:'record',device:input,slang});
        if (!alive()) return false;
        if (!turn.released) throw Error('Запись завершилась досрочно.');
        ru = typeof recorded==='string' ? recorded : recorded.text;
        asr = typeof recorded==='string'
          ? Math.round(performance.now()-turn.releaseTime)
          : recorded.asr_ms;
        update({ru,phase:'translating'});
      }
      const before = performance.now();
      const translated = await task({kind:'translate',text:ru.trim(),slang});
      if (!alive()) return false;
      update({en:translated,stats:{asr,mt_ms:Math.round(performance.now()-before)},
        elapsed:seconds(performance.now()-(turn.releaseTime ?? start))});
      task({kind:'prepare',text:translated,voice,speed}).catch(()=>{});
      return true;
    } catch (e) {
      if (alive()) update({error:e.message || String(e),elapsed:''});
      return false;
    } finally {
      if (turn.cancelled) await turn.stop;
      if (active===turn) { active=undefined;update({phase:'idle'}); }
    }
  }
  function release() {
    if (active?.kind!=='record'||active.released||active.cancelled) return;
    active.released=true;
    active.releaseTime=performance.now();
    update({phase:'recognizing'});
    invoke('finish',{cancel:false}).catch(e=>update({error:String(e)}));
  }
  function cancel() {
    if (!active||active.cancelled) return;
    active.cancelled=true;
    update({phase:'stopping',elapsed:''});
    active.stop=invoke('finish',{cancel:true}).catch(e=>update({error:String(e)}));
  }
  return {run,release,cancel,onset};
}
