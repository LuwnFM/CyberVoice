import test from 'node:test';
import assert from 'node:assert/strict';
import {createPreview, PHRASE} from '../src/preview.js';

function fixture(handler) {
  const calls = [], state = {previewing: false, error: ''};
  const preview = createPreview(async (name, payload) => {
    calls.push([name, payload]);
    // Stopping must always resolve immediately, otherwise a second click
    // would wait for the synthesis it is trying to cancel.
    if (name === 'preview_stop') return;
    if (handler) return handler(name, payload);
  }, patch => Object.assign(state, patch));
  return {calls, state, preview};
}

test('preview uses the fixed phrase and the current voice and speed', async () => {
  assert.equal(
    PHRASE,
    "Hey, choom. I've got a job for you. Interested, or should I find someone else?"
  );
  const {calls, state, preview} = fixture();
  await preview.toggle(3, 1.15);
  assert.deepEqual(calls, [['preview', {voice: 3, speed: 1.15}]]);
  assert.equal(state.previewing, false);
});

test('a second click stops the running preview', async () => {
  let finish;
  const {calls, state, preview} = fixture(() => new Promise(r => { finish = r; }));
  const run = preview.toggle(0, 1);
  await Promise.resolve();
  assert.equal(state.previewing, true);
  await preview.toggle(0, 1);
  assert.equal(state.previewing, false);
  assert.deepEqual(calls.map(c => c[0]), ['preview', 'preview_stop']);
  finish();
  await run;
  assert.equal(state.previewing, false);
});

test('changing voice or speed cancels the pending preview', async () => {
  let finish;
  const {calls, state, preview} = fixture(() => new Promise(r => { finish = r; }));
  const run = preview.toggle(2, 1);
  await Promise.resolve();
  preview.invalidate();
  assert.equal(state.previewing, false);
  assert.deepEqual(calls.map(c => c[0]), ['preview', 'preview_stop']);
  finish();
  await run;
});

test('a stale preview cannot start after invalidation', async () => {
  const resolvers = [];
  const {calls, preview} = fixture(() => new Promise(r => resolvers.push(r)));
  const first = preview.toggle(1, 1);
  await Promise.resolve();
  preview.invalidate();
  const second = preview.toggle(4, 1.2);
  await Promise.resolve();
  resolvers.forEach(r => r());
  await Promise.all([first, second]);
  assert.deepEqual(
    calls.filter(c => c[0] === 'preview').map(c => c[1]),
    [{voice: 1, speed: 1}, {voice: 4, speed: 1.2}]
  );
});

test('a backend error is shown and clears the button', async () => {
  const {state, preview} = fixture(() => {
    throw Error('Системное устройство похоже на виртуальный кабель');
  });
  await preview.toggle(0, 1);
  assert.equal(state.previewing, false);
  assert.match(state.error, /виртуальный кабель/);
});
