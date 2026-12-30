<script>
  import {onMount} from 'svelte';
  import {invoke} from '@tauri-apps/api/core';
  import {listen} from '@tauri-apps/api/event';
  import Icon from './Icon.svelte';
  import {defaults,commands,capture,display} from './bindings.js';
  import {createPreview} from './preview.js';

  import {performancePrefs,initialVoice} from './performance.js';
  const pages = [['keyboard','Управление'],['audio','Звук и речь'],['overlay','Оверлей'],['settings','Ресурсы']];
  let prefs = $state(structuredClone(defaults));
  let page = $state(0), editing = $state(-1), saving = $state(false);
  let error = $state(''), note = $state(''), model = $state('Прогрев моделей');
  let inputs = $state([]), outputs = $state([]), last = $state(null);
  let previewState = $state({previewing:false,error:''});
  const preview = createPreview(invoke, patch => Object.assign(previewState, patch));
  let backend = $state('CPU'), available = $state(false), gpu = $state({});
  let dictation=$state(false), voices = $state([]), installed = $state([]), phononCount=$state(43);
  let perf = $state(performancePrefs()), applied = $state('');
  let profile=$state('fast'), switching=$state(true), loaded=$state(false);
  async function selectProfile(next) {
    switching=true;
    profile=next;
    loaded=false;
    model='Загрузка переводчика';
    try {
      const settings=JSON.parse(applied);
      await invoke('select_profile',{profile:next,gpu:{mode:available ? settings.mode : 'cpu',budget:settings.budget}});
      loaded=true;
      localStorage.setItem('translation-profile',next);
    } finally {await refreshBackend();}
  }
  async function changeProfile(next) {
    if(switching)return;
    error='';
    try {await selectProfile(next); model='Переводчик готов';}
    catch(e){model='Проверьте профиль'; error=String(e);}
    finally {switching=false;}
  }
  const cap = $derived(perf.mode==='gaming' ? 640 : perf.mode==='auto' ? 768 : 1024);
  const pending = $derived(applied !== JSON.stringify(perf));
  function storePerf(change) {
    const next=performancePrefs({...perf,...change});
    try {
      localStorage.setItem('voice-performance',JSON.stringify(next));
      perf=next;
      error='';
    } catch(e) {error=String(e);}
  }
  async function refreshBackend() {
    try {
      const current=await invoke('backend');
      available=current.available;
      voices=current.names ?? [];
      installed=current.installed??[];
      dictation=current.dictation===true;
      phononCount=current.phononCount??43;
      gpu=current.status;
      backend=gpu.layers>0?'CPU+GPU':'CPU';
    } catch(e) {error=String(e);}
  }
  const barHeight=i=>2+Math.abs(Math.sin(i*1.9))* (5+36*Math.exp(-((i-17)**2)/35)+18*Math.exp(-((i-31)**2)/24));
  let timer;
  function show(s) {
    note=s; clearTimeout(timer);
    timer=setTimeout(()=>note='',3200);
  }
  async function save(change={},message='Настройки сохранены') {
    saving=true;
    if('voice' in change || 'speed' in change) preview.invalidate();
    const next={...$state.snapshot(prefs),...change};
    try {
      if('voice' in change) {
        try {await invoke('select_voice',{voice:next.voice,speed:next.speed});}
        catch(e){prefs={...prefs}; throw e;}
      }
      await invoke('configure',{settings:next});
      prefs=next;
      localStorage.setItem('voice-config',JSON.stringify(next));
      error='';
      if(message) show(message);
    } catch(e) {
      error=String(e);
      if(editing>=0) await invoke('configure',{settings:$state.snapshot(prefs)}).catch(()=>{prefs.enabled=false;});
    } finally {editing=-1; saving=false;}
  }
  async function edit(i) {
    if(saving) return;
    if(editing===i) return save({},'');
    error=''; note=''; saving=true;
    try {
      await invoke('configure',{settings:{...$state.snapshot(prefs),enabled:false}});
      editing=i;
    } catch(e){error=String(e);}
    finally {saving=false;}
  }
  function bind(e) {
    if(editing<0) return;
    e.preventDefault();
    if(e.repeat || saving) return;
    if(e.code==='Escape') return save({},'');
    try {
      const key=capture(e,editing,prefs.binds);
      if(key) save({binds:prefs.binds.with(editing,key)});
    } catch(e) {error=e.message;}
  }
  async function refresh() {
    try {
      [inputs,outputs]=await Promise.all([true,false].map(input=>invoke('devices',{input})));
    } catch(e){error=String(e);}
  }
  async function panel(action) {
    try {
      await invoke('panel',{action});
      if(action==='center') show('Положение сброшено');
    }catch(e){error=String(e);}
  }
  onMount(()=>{
    let savedVoice;
    try {
      const stored=JSON.parse(localStorage.getItem('voice-config') || localStorage.getItem('sound') || '{}');
      savedVoice=stored.voice;
      for(const k of Object.keys(defaults)) if(k!=='binds' && typeof stored[k]===typeof defaults[k]) prefs[k]=stored[k];
      if(Array.isArray(stored.binds)&&stored.binds.length===5&&stored.binds.every(k=>typeof k==='string')) prefs.binds=stored.binds;
    }catch{}
    try {perf=performancePrefs(JSON.parse(localStorage.getItem('voice-performance')));} catch{}
    try {if(localStorage.getItem('translation-profile')==='accurate')profile='accurate';} catch{}
    applied=JSON.stringify(perf);
    refreshBackend().then(async()=>{
      prefs.voice=initialVoice(savedVoice,voices.length || 7);
      await save({},'');
      if(error){
        const reason=error;
        await save({enabled:false},'');
        error=reason+' Горячие клавиши выключены.';
      }
      refresh();
      const results=await Promise.allSettled([
        selectProfile(profile),
        invoke('warmup',{slang:prefs.slang,ttsThreads:perf.threads,voiceId:prefs.voice,speed:prefs.speed})
      ]);
      const failed=results.filter(r=>r.status==='rejected');
      if(failed.length)throw failed.map(r=>String(r.reason)).join(' · ');
      model='Модели готовы';
    }).catch(e=>{model='Проверьте модели'; error=String(e);})
      .finally(()=>{switching=false;});
    const poll=setInterval(()=>{if(!document.hidden && backend!=='CPU')refreshBackend();},2000);
    const result=listen('report',e=>last=e.payload);
    return ()=>{clearInterval(poll);clearTimeout(timer);result.then(off=>off());};
  });
</script>
<svelte:window onkeydown={bind} onblur={()=>{if(editing>=0&&!saving)save({},'');}}/>
{#snippet toggle(field,title)}
  <button class="switch" role="switch" aria-label={title} aria-checked={prefs[field]} disabled={saving||editing>=0}
    onclick={()=>save({[field]:!prefs[field]})}><span></span></button>
{/snippet}
{#snippet binding(i)}

  <div class={["binding",{learning:editing===i}]}>
    <Icon name={commands[i][0]} />
    <div><strong>{commands[i][1]}</strong><p>{commands[i][2]}</p></div>
    <button aria-label={commands[i][1]+' · '+display(prefs.binds[i])} class="bind" disabled={saving} onclick={()=>edit(i)}>
      {editing===i?'Нажмите…':display(prefs.binds[i])}
    </button>
  </div>
{/snippet}
<div class="desk">
  <aside>
    <div class="brand"><div class="mark"><Icon name="audio" size={27}/></div>CyberVoice</div>
    <div class="label">Настройки</div>
    <nav>
      {#each pages as item,i}
        <button class={{chosen:page===i}} disabled={editing>=0} onclick={()=>{page=i;error='';note='';}}>
          <Icon name={item[0]} size={19}/>{item[1]}
        </button>
      {/each}
    </nav>
    <div class="aside-tail">
      <svg class="wave" viewBox="0 0 170 55" aria-hidden="true">
        {#each Array(48) as _,i}
          <path stroke="currentColor" stroke-width="1.6" d={'M'+(2+i*3.5)+' '+(27-barHeight(i)/2)+'v'+barHeight(i)}/>
        {/each}
      </svg>
      <div class="statusline"><i class={{warn:!loaded||switching||Boolean(error)}}></i>{model}</div>
      <div class="fine">Локально · {backend}</div>
    </div>
    <div class="credit">LuwnFM <span>0.1.3</span></div>
  </aside>
  <div class="content">
    <header>
      <h1>{page===3?'Производительность':pages[page][1]}</h1>
      <button class="primary" disabled={editing>=0||saving} onclick={()=>panel('open')}><Icon name="open" size={16}/>Открыть оверлей</button>
    </header>
    {#if page===0}
      <section>
        <div class="section-title"><h2>Горячие клавиши</h2>{@render toggle('enabled','Только в Cyberpunk 2077')}</div>
        {#each [0,1,2,3] as i}{@render binding(i)}{/each}
      </section>
      <section>
        <div class="section-title"><h2>Голосовой чат</h2>{@render toggle('ptt','Удерживать кнопку голосового чата')}</div>
        {@render binding(4)}
        <p class="explain">{prefs.ptt?'После подтверждения клавиша удерживается на время озвучки в Cyberpunk 2077.':'Автонажатие выключено. Звук пойдёт только на выбранный выход.'}</p>
      </section>
    {:else if page===1}
      <section>
        <div class="section-title"><h2>Аудиоустройства</h2><button class="flat" onclick={refresh}><Icon name="reset" size={15}/>Обновить</button></div>
        {#each ['input','output'] as field}
          <label class="line"><Icon name={field==='input'?'mic':'headset'}/>{field==='input'?'Микрофон':'Выход звука'}
            <select value={prefs[field]} disabled={saving} onchange={e=>save({[field]:e.currentTarget.value})}>
              <option value="">По умолчанию в Windows</option>
              {#if prefs[field]&&!(field==="input"?inputs:outputs).includes(prefs[field])}<option value={prefs[field]}>Недоступно · {prefs[field]}</option>{/if}
              {#each [...new Set(field==='input'?inputs:outputs)] as d}<option value={d}>{d}</option>{/each}
            </select>
          </label>
        {/each}
        <p class="explain">Для передачи в игру выберите CABLE Input здесь и CABLE Output как микрофон в игре.</p>
      </section>
      <section>
        <div class="section-title"><h2>Английская речь</h2>
          <button class="flat" disabled={saving||switching} onclick={()=>preview.toggle(prefs.voice,prefs.speed)}>
            <Icon name={previewState.previewing?'stop':'play'} size={15}/>{previewState.previewing?'Остановить':'Прослушать'}
          </button>
        </div>
        <label class="line"><Icon name="audio"/>Голос
          <select value={prefs.voice} disabled={saving||switching} onchange={e=>save({voice:Number(e.currentTarget.value)})}>
            {#each [['Phonon · основные',0,7],['Phonon · США',7,18],['Phonon · Британия',18,31],['Phonon · персонажи',31,phononCount],['Piper · VCTK',phononCount,voices.length]] as group}
              <optgroup label={group[0]}>
                {#each voices.map((name,index)=>({name,index})).slice(group[1],group[2]) as {name,index}}
                  <option value={100+index} disabled={!installed[index]}>{index>=phononCount?'Piper':'Phonon'} · {index===0?'Основной':name}{installed[index]?'':' (нет)'}</option>
                {/each}
              </optgroup>
            {/each}
          </select>
        </label>
        {#if installed.includes(false)}<p class="explain">Добавить голоса · setup.cmd -VoicesOnly -MoreVoices</p>{/if}
        <label class="line"><Icon name="arrow"/>Темп · ≈{prefs.speed.toFixed(2)}×
          <input type="range" min="0.75" max="1.35" step="0.05" value={prefs.speed}
            oninput={e=>{prefs.speed=Number(e.currentTarget.value);preview.invalidate();}} onchange={()=>save({speed:prefs.speed})}/>
        </label>
        <div class="line"><Icon name="type"/>Сленг Cyberpunk · диктовка и перевод {@render toggle('slang','Сленг Cyberpunk')}</div>
      </section>
    {:else if page===3}
      <section>
        <div class="section-title"><h2>Вычисления</h2><button class="flat" onclick={refreshBackend}><Icon name="reset" size={15}/>Обновить</button></div>
        <label class="line"><Icon name="type"/>Профиль
          <select value={profile} disabled={switching} onchange={e=>changeProfile(e.currentTarget.value)}>
            <option value="fast">Быстрый · OPUS-MT</option>
            <option value="accurate">Точный · Hy-MT3</option>
          </select>
        </label>
        {#if !loaded && !switching}<button class="flat" onclick={()=>changeProfile(profile)}>Повторить загрузку</button>{/if}
        {#if profile==='accurate'}
        <label class="line"><Icon name="type"/>Перевод Hy-MT3
          <select value={perf.mode} onchange={e=>storePerf({mode:e.currentTarget.value})}>
            <option value="cpu">CPU</option>
            <option value="auto">Авто</option>
            <option disabled={!available} value="hybrid">Гибрид · CPU + GPU</option>
            <option disabled={!available} value="gaming">Игровой</option>
          </select>
        </label>
        <label class="line"><Icon name="arrow"/>VRAM · {Math.min(perf.budget,cap)} МиБ
          <input type="range" min="256" max={cap} step="64" value={Math.min(perf.budget,cap)} disabled={perf.mode==='cpu'||!available}
            oninput={e=>storePerf({budget:Number(e.currentTarget.value)})}/>
        </label>
        {/if}
        <label class="line"><Icon name="audio"/>Потоки озвучки
          <select value={perf.threads??0} onchange={e=>storePerf({threads:Number(e.currentTarget.value)})}>
            <option value={0}>CPU · по умолчанию</option>
            {#each [1,2,3,4] as n}<option value={n}>CPU · {n} {n===1?'поток':'потока'}</option>{/each}
          </select>
        </label>
        <p class="explain">{profile==='fast'?'Перевод на CPU. При смене профиля прежний переводчик выгружается.':available?'Бюджет расчётный. Пиковое потребление может быть выше. Игровой режим проверяет запас 2 ГиБ.':'Без пакета ускорения перевод работает на CPU.'}</p>
      </section>
      <section>
        <div class="section-title"><h2>Сейчас</h2><span class="fine">{backend}</span></div>
        <p class="explain">{switching?'Загрузка':!loaded?'Переводчик не загружен':profile==='fast'?'OPUS-MT':'Hy-MT3'} · {gpu.layers ? gpu.device+' · слоёв на GPU '+gpu.layers : 'CPU'}<br/>
          {dictation?'GigaAM и ':''}{prefs.voice>=100+phononCount?'Piper':'Phonon'} · CPU
          {#if gpu.layers}<br/>VRAM перевода · {gpu.used??'—'} МиБ · пик {gpu.peak??'—'} МиБ · оценка {gpu.estimate} МиБ{/if}
          {#if gpu.reason}<br/>{gpu.reason}{/if}</p>
      </section>
    {:else}
      <section>
        <div class="section-title"><h2>Игровое окно</h2><button class="flat" onclick={()=>panel('center')}><Icon name="move" size={16}/>По центру</button></div>
        <div class="line"><Icon name="overlay"/>Скрывать после озвучки {@render toggle('hide','Скрывать после озвучки')}</div>
        <p class="explain">Перетащите окно за верхнюю полосу. Положение сохранится. Для игры выберите оконный режим без рамки.</p>
      </section>
      <section>
        <div class="section-title"><h2>Как передать реплику</h2></div>
        <ol>
          <li>Нажмите <kbd>{display(prefs.binds[0])}</kbd>, напишите по-русски и нажмите Enter. Для диктовки удерживайте <kbd>{display(prefs.binds[1])}</kbd>.</li>
          <li>Проверьте английский текст. Его можно отредактировать перед озвучкой.</li>
          <li>Нажмите <kbd>{display(prefs.binds[2])}</kbd> для передачи или <kbd>{display(prefs.binds[3])}</kbd> для отмены.</li>
        </ol>
      </section>
      {#if last}<p class="report">{last}</p>{/if}
    {/if}
    <footer>
      <span class={{error:error||previewState.error}} role="status">{error||previewState.error||(page===3?(pending?'Настройки сохранены. Перезапустите CyberVoice для применения.':'Изменения вступят в силу после перезапуска CyberVoice.'):editing>=0?'Нажмите клавишу или сочетание · Esc для отмены':note || (page===0?'Вне игры и при вводе текста бинды не срабатывают.':'Изменения сохраняются автоматически.'))}</span>
      {#if page===0}<button class="flat" disabled={saving||editing>=0} onclick={()=>save({binds:defaults.binds})}><Icon name="reset" size={15}/>Сбросить клавиши</button>{/if}
    </footer>
  </div>
</div>
