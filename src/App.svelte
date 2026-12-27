<script>
  import {onMount} from 'svelte';
  import {invoke} from '@tauri-apps/api/core';
  import {listen} from '@tauri-apps/api/event';
  import {createFlow} from './flow.js';
  import './style.css';

  const states = {idle:'Готово', recording:'Запись', recognizing:'Распознавание', translating:'Перевод', speaking:'Озвучка', stopping:'Остановка'};
  let view = $state({phase:'idle',ru:'',en:'',error:'',elapsed:''});
  let busy = $derived(view.phase !== 'idle');
  let prefs = $state({input:'',output:'',voice:0,speed:1,slang:true,auto:false});
  let inputs = $state([]), outputs = $state([]), keys = $state(false), pending = $state(false);
  let holder = '';
  let flow = createFlow(invoke, patch => Object.assign(view,patch));
  function run(kind) {
    return flow.run(kind,{...prefs,ru:view.ru.trim(),en:view.en.trim()});
  }
  function hold(source) {
    if (busy || holder) return;
    holder=source;
    run('record').finally(()=>holder='');
  }
  function release(source) {
    if (holder === source) { holder=''; flow.release(); }
  }
  async function toggleKeys() {
    pending=true;
    try {
      await invoke('shortcuts',{enabled:!keys});
      keys=!keys;
      view.error='';
    } catch(e) { keys=false; view.error=String(e); }
    finally { pending=false; }
  }
  async function refresh() {
    try {
      view.error='';
      outputs=await invoke('devices',{input:false});
      inputs=await invoke('devices',{input:true});
    } catch(e) { view.error=String(e); }
  }
  onMount(()=>{
    try {
      const saved=JSON.parse(localStorage.getItem('sound')||'{}');
      for (const k of Object.keys(prefs)) if (typeof saved[k]===typeof prefs[k] && k!=='auto') prefs[k]=saved[k];
    } catch {}
    refresh();
    const subs=[
      listen('ptt',e=>{if(keys) e.payload ? hold('key') : release('key');}),
      listen('cancel',()=>flow.cancel())
    ];
    return ()=>subs.forEach(sub=>sub.then(off=>off()));
  });
  $effect(()=>{localStorage.setItem('sound',JSON.stringify({...prefs,auto:false}));});
  function shortcut(e) {
    if (e.key==='Escape') flow.cancel();
    if (!busy && !e.repeat && e.key==='Enter' && e.ctrlKey && view.ru.trim()){
      e.preventDefault(); run('send');
    }
  }
</script>

<svelte:window onkeydown={shortcut} onblur={()=>{if(holder==='pointer') flow.cancel();}}/>
<div class="shell">
  <header>
    <div class="brand">
      <svg width="35" height="38" viewBox="0 0 35 38" aria-hidden="true">
        <path d="M3 15v8m7-15v22m7-27v32m7-24v16m7-12v8" stroke="currentColor" stroke-width="4" stroke-linecap="round"/>
      </svg>
      <h1>Cyber<span>Voice</span></h1>
    </div>
    <div class={["state",{live:busy}]} role="status"><i></i>{states[view.phase]}{view.elapsed ? ' · '+view.elapsed+' с':''}</div>
  </header>

  <div class="toolbar">
    <label class="toggle"><input type="checkbox" bind:checked={prefs.slang} disabled={busy}/> Сленг Cyberpunk</label>
    <button class="link" aria-pressed={keys} disabled={busy||pending} onclick={toggleKeys}>{keys?'Отключить':'Включить'} F8 / F9</button>
  </div>
  <section class="pair">
    <div class="pane">
      <div class="row"><label for="ru"><b>RU</b> Русская реплика</label><small>{view.ru.length} / 400</small></div>
      <textarea id="ru" lang="ru" maxlength="400" placeholder="Напиши фразу или зажми микрофон…" bind:value={view.ru} readonly={busy} oninput={()=>{view.en='';view.elapsed='';}}></textarea>
      <div class="row">
        <button class={["mic",{active:view.phase==="recording"}]} disabled={busy && view.phase!=='recording'}
          onpointerdown={e=>{if(e.button===0){e.currentTarget.setPointerCapture(e.pointerId);hold('pointer');}}}
          onpointerup={()=>release('pointer')} onlostpointercapture={()=>release('pointer')}
          onpointercancel={()=>flow.cancel()}
          onkeydown={e=>{if(e.key===' '||e.key==='Enter'){e.preventDefault();if(!e.repeat) hold('button');}}}
          onkeyup={()=>release('button')} onblur={()=>release('button')}>
          <svg width="16" height="18" viewBox="0 0 16 18" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"><rect x="5" y="1" width="6" height="10" rx="3"/><path d="M2 7v1a6 6 0 0 0 12 0V7M8 14v3"/></svg>
          {view.phase==='recording'?'Отпусти для перевода':'Держи для записи'}
        </button>
        <button disabled={busy || !view.ru.trim()} onclick={()=>run('translate')}>Перевести</button>
      </div>
    </div>
    <div class="pane out">
      <div class="row"><label for="en"><b>EN</b> Перевод</label>
        <button class="link" disabled={busy||!view.en.trim()} onclick={()=>run('speak')}>▷ Озвучить EN</button>
      </div>
      <textarea id="en" lang="en" maxlength="900" placeholder="Здесь можно поправить перевод перед озвучкой" bind:value={view.en} readonly={busy}></textarea>
      <button class="primary" disabled={busy || !view.ru.trim()} onclick={()=>run('send')}>Перевести и озвучить <kbd>Ctrl ↵</kbd></button>
    </div>
  </section>
  <div class="row status">
    {#if view.error}<span role="alert">{view.error}</span>
    {:else if busy}<span>{view.phase==='recording'?'До 30 секунд. Отпусти кнопку, когда закончишь.':'Первый запуск моделей может занять время.'}</span>
    {:else}<span>{keys?'F8 — держать для записи · F9 — стоп во всех окнах':'Микрофон включается только на время записи.'}</span>{/if}
    <button class="stop" disabled={!busy} onclick={flow.cancel}>■ Стоп</button>
  </div>
  <section class="settings">
    <div class="row"><h2>Звук</h2><button class="link" disabled={busy} onclick={refresh}>Обновить устройства</button></div>
    <div class="grid">
      {#each ['input','output'] as key}
        <label>{key==='input'?'Микрофон':'Куда озвучивать'}
          <select bind:value={prefs[key]} disabled={busy}>
            <option value="">По умолчанию в Windows</option>
            {#if prefs[key] && !(key==="input"?inputs:outputs).includes(prefs[key])}<option value={prefs[key]}>Недоступно · {prefs[key]}</option>{/if}
            {#each (key==="input"?inputs:outputs) as device}<option value={device}>{device}</option>{/each}
          </select>
        </label>
      {/each}
      <label>Голос Kokoro
        <select bind:value={prefs.voice} disabled={busy}>
          {#each Array(11) as _,i}<option value={i}>Голос {i+1}</option>{/each}
        </select>
      </label>
      <label>Темп · {prefs.speed.toFixed(2)}×
        <input type="range" min="0.75" max="1.35" step="0.05" bind:value={prefs.speed} disabled={busy}/>
      </label>
    </div>
    <label class="toggle"><input type="checkbox" bind:checked={prefs.auto} disabled={busy}/> Озвучивать сразу после записи</label>
  </section>
  <footer>Локально · CPU <span>LuwnFM &nbsp; / &nbsp; 0.1.0</span></footer>
</div>
