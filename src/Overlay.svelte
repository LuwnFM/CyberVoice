<script>
  import {onMount,tick} from 'svelte';
  import {invoke} from '@tauri-apps/api/core';
  import {listen} from '@tauri-apps/api/event';
  import {createFlow} from './flow.js';
  import {defaults,display} from './bindings.js';
  import Icon from './Icon.svelte';
  let prefs = $state(structuredClone(defaults));
  let view = $state({phase:'idle',ru:'',en:'',elapsed:'',stats:null,error:''});
  let input, prepareTimer;
  function discard() {
    clearTimeout(prepareTimer);
    invoke('discard_audio').catch(()=>{});
  }
  function edited() {
    sent=false;
    view.error='';
    discard();
    prepareTimer=setTimeout(()=>{
      if(open&&!busy&&view.en.trim()) {
        invoke('process',{task:{kind:'prepare',text:view.en.trim(),voice:prefs.voice,speed:prefs.speed}}).catch(()=>{});
      }
    },350);
  }
  let held='', open=$state(false), pending=$state(false), sent=$state(false);
  let busy=$derived(view.phase!=='idle'||pending);
  const flow=createFlow(invoke,patch=>Object.assign(view,patch));
  const states={recording:'Запись',recognizing:'Распознавание',translating:'Перевод',preparing:'Подготовка звука',speaking:'Озвучка',stopping:'Остановка'};
  const panel=action=>invoke('panel',{action});
  function clearEnglish() {discard();view.en='';view.stats=null;view.elapsed='';view.error='';sent=false;}
  function snapshot() {return {...prefs,ru:view.ru.trim(),en:view.en.trim()};}
  async function record(source) {
    if(busy||held) return;
    held=source;
    open=true;
    view.ru='';clearEnglish();
    panel('record').catch(e=>{view.error=String(e);flow.cancel();});
    try {await flow.run('record',snapshot());} finally {held='';}
  }
  function release(source) { if(source===held) flow.release(); }
  async function hide() {
    open=false;
    flow.cancel();
    clearEnglish();view.ru='';
    await panel('hide');
  }
  async function execute(kind) {
    if(!open || busy || !(kind==='confirm'?view.en:view.ru).trim())return;
    clearTimeout(prepareTimer);
    pending=true;
    try {
      await panel('return');
      if(!open) return;
      sent=false;
      pending=false;
      const ok=await flow.run(kind,snapshot());
      if(ok&&open&&kind==='confirm') {
        sent=true;
        const m=view.stats;
        const text='До звука '+view.elapsed+' с · Ожидание PCM '+m.pcm+' мс · PTT '+m.radio+' мс · Синтез '+m.tts_ms+' мс · Очередь '+m.queue_ms+' мс'+(m.cached?' · Из кеша':m.prestarted?' · Подготовлено заранее':'');
        invoke('report',{text}).catch(()=>{});
        if(prefs.hide) await hide();
      }
    } finally {pending=false;}
  }
  async function action([name,pressed]) {
    if(name==='stop') {await hide();return;}
    if(name==='record') {if(pressed) await record('key');else release('key');return;}
    if(!pressed||busy) return;
    if(name==='confirm') {await execute('confirm');return;}
    if(name==='open'||name==='text') {
      if(sent) {view.ru='';clearEnglish();}
      open=true;
      await panel('text');
      await tick();
      input?.focus(); input?.select();
    }
  }
  function keys(e) {
    if(e.isComposing||e.repeat) return;
    if(e.key==='Escape'){ e.preventDefault();hide(); }
    else if(e.key==='Enter'&&e.target===input&&!e.shiftKey){e.preventDefault();execute('translate');}
  }
  onMount(()=>{
    const subs=[
      listen('settings',e=>{
        const changed=prefs.voice!==e.payload.voice||prefs.speed!==e.payload.speed;
        prefs=e.payload;
        if(changed&&open&&!busy&&view.en.trim()&&!sent)edited();
      }),
      listen('action',e=>action(e.payload).catch(err=>view.error=String(err))),
      listen('onset',e=>flow.onset(e.payload))
    ];
    invoke('options').then(v=>{if(v)prefs=v;});
    return ()=>subs.forEach(sub=>sub.then(off=>off()));
  });
</script>
<svelte:window onkeydown={keys} onblur={()=>release('pointer')}/>
<div class="hud">
  <header>
    <button class="grab" aria-label="Переместить оверлей" onmousedown={e=>{if(e.button===0)panel('drag');}}>
      <Icon name="move" size={16}/> <span>RU</span><Icon name="arrow" size={16}/><span>EN</span>
      <span class="phase"><i class={{warn:busy}}></i>{states[view.phase] || (sent?'Озвучено':view.en?'Проверьте перевод':'Ввод реплики')}</span>
    </button>
    <button class="tool" aria-label="Настройки" onclick={()=>panel('settings')}><Icon name="settings" size={17}/></button>
    <button class="tool" aria-label="Отменить и скрыть" onclick={hide}><Icon name="close"/></button>
  </header>
  <div class="field">
    <label for="ru">RU</label>
    <textarea id="ru" lang="ru" bind:this={input} bind:value={view.ru} maxlength="400" readonly={busy} oninput={clearEnglish} placeholder="Введите реплику и нажмите Enter"></textarea>
    <button class={["tool",{live:view.phase==='recording'}]} title="Удерживайте для записи" aria-label="Записать речь"
      disabled={busy && view.phase!=='recording'}
      onpointerdown={e=>{if(e.button===0){e.currentTarget.setPointerCapture(e.pointerId);record('pointer');}}}
      onpointerup={()=>release('pointer')} onlostpointercapture={()=>release('pointer')} onpointercancel={hide}
      onkeydown={e=>{if(e.code==='Space'&&!e.repeat)record('button');}} onkeyup={()=>release('button')} onblur={()=>release('button')}>
      <Icon name="mic" size={19}/>
    </button>
  </div>
  <div class="field english">
    <label for="en">EN</label>
    <textarea id="en" lang="en" bind:value={view.en} maxlength="900" readonly={busy||!view.ru.trim()} oninput={edited} placeholder="Здесь появится перевод"></textarea>
  </div>
  <footer>
    <div role="status" class={{error:view.error}} title={view.error}>
      {#if view.error}{view.error}
      {:else if view.phase==='recording'}Отпустите для перевода · до 30 с
      {:else if view.phase==='speaking'}До звука {view.elapsed} с
      {:else if view.en}
        <Icon name={prefs.ptt?'radio':'headset'} size={15}/>
        {prefs.ptt?'Чат · '+display(prefs.binds[4]):'Без нажатия кнопки чата'}
      {:else if prefs.enabled}<kbd>{display(prefs.binds[1])}</kbd> Диктовка
      {:else}Горячие клавиши отключены{/if}
    </div>
    {#if busy}
      <button class="danger" onclick={hide}>Стоп {#if prefs.enabled}<kbd>{display(prefs.binds[3])}</kbd>{/if}</button>
    {:else if view.en.trim()}
      <button class="primary" onclick={()=>execute('confirm')}><Icon name="send" size={16}/>Озвучить {#if prefs.enabled}<kbd>{display(prefs.binds[2])}</kbd>{/if}</button>
    {:else}
      <button class="primary" disabled={!view.ru.trim()} onclick={()=>execute('translate')}>Перевести <kbd>Enter</kbd></button>
    {/if}
  </footer>
</div>
