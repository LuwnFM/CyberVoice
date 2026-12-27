import test from 'node:test';
import assert from 'node:assert/strict';
import {createFlow} from '../src/flow.js';

const prefs={ru:'Чумба!',en:'Edited.',voice:3,speed:1,input:'Mic',output:'CABLE Input',slang:true,auto:false};
function fixture(handler) {
  const calls=[],view={};
  const flow=createFlow(async (name,payload)=>{
    if (name==='process') {
      const t=payload.task;
      calls.push(t);
      if (handler) return handler(t);
      return t.kind==='record'?'Привет':'Hi!';
    }
  },patch=>Object.assign(view,patch));
  return {calls,view,flow};
}
test('typed Russian goes straight to translation and selected audio output',async()=>{
  const {flow,calls,view}=fixture();
  await flow.run('send',prefs);
  assert.deepEqual(calls,[{kind:'translate',text:prefs.ru,slang:true},
    {kind:'speak',text:'Hi!',voice:3,speed:1,device:'CABLE Input'}]);
  assert.equal(view.phase,'idle');
});
test('preview never speaks until requested, EN edits are retained',async()=>{
  const {flow,calls}=fixture();
  await flow.run('translate',prefs);
  assert.equal(calls.length,1);
  await flow.run('speak',prefs);
  assert.equal(calls.at(-1).text,'Edited.');
});
test('PTT preview and immediate voice modes',async()=>{
  for (const auto of [true,false]){
    const {flow,calls}=fixture();
    const run=flow.run('record',{...prefs,auto});
    await Promise.resolve();
    flow.release();
    await run;
    assert.equal(calls[1].text,'Привет');
    assert.equal(calls.length,auto?3:2);
  }
});
test('cancel drops a late translation and ignores duplicate sends',async()=>{
  const {flow,calls}=fixture(()=>new Promise(r=>setTimeout(()=>r('Late'),12)));
  const run=flow.run('send',prefs);
  await Promise.resolve();
  await flow.run('send',prefs);
  flow.cancel();
  await run;
  assert.equal(calls.length,1);
});
test('provider failure cannot play stale English',async()=>{
  const {flow,calls,view}=fixture(()=>{throw Error('offline')});
  await flow.run('send',prefs);
  assert.equal(view.error,'offline');
  assert.equal(view.en,'');
  assert.equal(calls.length,1);
});
