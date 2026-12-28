import test from 'node:test';
import assert from 'node:assert/strict';
import {createFlow} from '../src/flow.js';
import {defaults,capture,display} from '../src/bindings.js';

const prefs={...defaults,ru:'Чумба!',en:'Edited.',voice:3,input:'Mic',output:'CABLE Input',ptt:true};
function fixture(handler) {
  const calls=[],view={};
  const flow=createFlow(async (name,payload)=>{
    if (name==='process') {
      const t=payload.task;
      calls.push(t);
      if (handler) return handler(t);
      if (t.kind==='render') return {first:1245,metrics:{mt_ms:0,tts_ms:870}};
      return t.kind==='record'?'Привет':'Hi!';
    }
  },patch=>Object.assign(view,patch));
  return {calls,view,flow};
}
test('typed Russian previews without opening any playback device',async()=>{
  const {flow,calls,view}=fixture();
  await flow.run('translate',prefs);
  assert.deepEqual(calls.map(c=>c.kind),['translate','prepare']);
  assert.equal(view.en,'Hi!');
  assert.equal(view.phase,'idle');
});
test('confirmation only speaks the reviewed text on the selected output',async()=>{
  const {flow,calls,view}=fixture();
  await flow.run('confirm',prefs);
  assert.deepEqual(calls,[{kind:'render',id:1,text:prefs.en,transmit:true,
    voice:3,speed:1,device:'CABLE Input'}]);
  assert.equal(view.elapsed,'1.25');
  assert.equal(view.stats.tts_ms,870);
});
test('an empty preview and legacy send cannot transmit',async()=>{
  const {flow,calls}=fixture();
  await flow.run('confirm',{...prefs,en:'  '});
  await flow.run('send',prefs);
  assert.deepEqual(calls,[]);
});
test('disabled PTT only outputs audio',async()=>{
  const {flow,calls}=fixture();
  await flow.run('confirm',{...prefs,ptt:false});
  assert.equal(calls[0].transmit,false);
});
test('cancel drops a late translation and ignores duplicate sends',async()=>{
  const {flow,calls,view}=fixture(()=>new Promise(r=>setTimeout(()=>r('Late'),12)));
  const run=flow.run('translate',prefs);
  await Promise.resolve();
  await flow.run('confirm',prefs);
  flow.cancel();
  await run;
  assert.equal(calls.length,1);
  assert.equal(view.en,'');
});
test('provider failure cannot play stale English',async()=>{
  const {flow,calls,view}=fixture(()=>{throw Error('offline')});
  await flow.run('translate',prefs);
  assert.equal(view.error,'offline');
  assert.equal(view.en,'');
  assert.equal(calls.length,1);
});
test('late audio cannot override cancellation or the next turn',async()=>{
  let finish;
  const {flow,view}=fixture(()=>new Promise(r=>{finish=r;}));
  const run=flow.run('confirm',prefs);
  await Promise.resolve();
  flow.onset([1,1000]);
  assert.equal(view.elapsed,'1.00');
  flow.cancel();
  flow.onset([1,2800]);
  finish({metrics:{},first:10});
  await run;
  assert.equal(view.elapsed,'');
  const next=flow.run('confirm',prefs);
  await Promise.resolve();
  flow.onset([1,10]);
  assert.equal(view.elapsed,'');
  finish({metrics:{},first:300});
  await next;
  assert.equal(view.elapsed,'0.30');
});
test('recording waits for release and always stops at preview',async()=>{
  let endCapture;
  const {flow,calls,view}=fixture(t=>t.kind==='record'
    ? new Promise(resolve=>{endCapture=resolve;})
    : 'Hi!');
  const run=flow.run('record',{...prefs,auto:true,slang:false});
  await Promise.resolve();
  assert.deepEqual(calls.map(t=>t.kind),['record']);
  flow.release();
  endCapture('Привет!');
  await run;
  assert.deepEqual(calls.map(t=>t.kind),['record','translate','prepare']);
  assert.equal(calls[0].slang,false);
  assert.equal(calls[1].slang,false);
  assert.equal(view.en,'Hi!');
});
test('physical key combinations work regardless of keyboard language',()=>{
  const key=capture({code:'KeyR',key:'к',ctrlKey:true,shiftKey:true},0,defaults.binds);
  assert.equal(key,'Ctrl+Shift+KeyR');
  assert.equal(display(key),'Ctrl + Shift + R');
  assert.equal(capture({code:'KeyT'},4,defaults.binds),'KeyT');
  assert.equal(capture({code:'ShiftLeft'},3,defaults.binds),null);
});
test('rejects duplicate, reserved and unsupported game bindings',()=>{
  const keys=defaults.binds;
  assert.throws(()=>capture({code:'F8'},0,keys));
  assert.throws(()=>capture({code:'KeyV'},2,keys));
  assert.throws(()=>capture({code:'KeyT',ctrlKey:true},4,keys));
  assert.throws(()=>capture({code:'F4',altKey:true},0,keys));
});
test('dictation and translation share the same slang setting throughout a turn',async()=>{
  let endCapture;
  const {flow,calls}=fixture(t=>t.kind==='record'
    ? new Promise(resolve=>{endCapture=resolve;})
    : 'Hey, choom!');
  const settings={...prefs,slang:true};
  const run=flow.run('record',settings);
  await Promise.resolve();
  settings.slang=false;
  flow.release();
  endCapture('Привет, чумба!');
  await run;
  assert.deepEqual(calls.slice(0,2),[
    {kind:'record',device:'Mic',slang:true},
    {kind:'translate',text:'Привет, чумба!',slang:true}
  ]);
});
