import test from 'node:test';
import assert from 'node:assert/strict';
import {performancePrefs} from '../src/performance.js';
import {createFlow} from '../src/flow.js';

test('legacy config is CPU only and malformed VRAM budgets fail closed',()=>{
  assert.deepEqual(performancePrefs(null),{mode:'cpu',budget:768,threads:null});
  for(const budget of [-1,0,257,1025,2048,'768',NaN,Infinity])
    assert.equal(performancePrefs({mode:'gpu',budget}).mode,'cpu');
  for(const mode of ['cpu','auto','gpu']) for(let budget=256;budget<=1024;budget+=64) {
    const p={mode,budget,threads:2};
    assert.deepEqual(performancePrefs(JSON.parse(JSON.stringify(p))),p);
  }
  assert.equal(performancePrefs({threads:64}).threads,null);
});

test('long translations prepare silently and only confirmed edits render',async()=>{
  const text='Hey, choom! '.repeat(18),tasks=[],starts=[];
  const flow=createFlow(async(name,payload)=>{
    if(name==='begin')starts.push(payload.confirm);
    if(name!=='process')return;
    const t=payload.task;
    tasks.push(t);
    if(t.kind==='translate')return text;
    if(t.kind==='render')return {metrics:{},first:50};
  },()=>{});
  const prefs={ru:'Чумба!',voice:3,speed:1.05};
  await flow.run('translate',prefs);
  assert.deepEqual(tasks.map(t=>t.kind),['translate','prepare']);
  assert.equal(tasks[1].text,text);
  await flow.run('confirm',{...prefs,en:'Changed!',voice:4});
  assert.deepEqual(starts,[false,true]);
  assert.equal(tasks[2].text,'Changed!');
  assert.equal(tasks[2].voice,4);
});

import {initialVoice} from '../src/performance.js';
test('Phonon defaults only on fresh installs and keeps voice IDs stable',()=>{
  assert.equal(initialVoice(undefined,true,7),100);
  assert.equal(initialVoice(undefined,false,7),0);
  for(const id of [0,5,10,100,103,106]){
    assert.equal(initialVoice(id,true,7),id);
    assert.equal(initialVoice(id,false,7),id);
  }
  assert.equal(initialVoice(99,false,7),0);
});
