import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';

const app = readFileSync('src/App.svelte', 'utf8');
const overlay = readFileSync('src/Overlay.svelte', 'utf8');
const conf = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
const css = readFileSync('src/style.css', 'utf8');

test('existing settings and labels are preserved', () => {
  for (const label of [
    'Управление', 'Звук и речь', 'Оверлей',
    'Горячие клавиши', 'Голосовой чат', 'Аудиоустройства',
    'Микрофон', 'Выход звука', 'Английская речь', 'Phonon · основные', 'Phonon · персонажи', 'Piper · VCTK', 'Быстрый · OPUS-MT', 'Точный · Hy-MT3',
    'Темп', 'Сленг Cyberpunk', 'Игровое окно', 'Скрывать после озвучки',
    'Открыть оверлей', 'По центру', 'Сбросить клавиши', 'Обновить'
  ]) assert.ok(app.includes(label), `missing label: ${label}`);
});

test('the preview button is added without a new tab or panel', () => {
  assert.match(app, /Прослушать/);
  assert.match(app, /Остановить/);
  assert.match(app, /preview\.toggle\(prefs\.voice,prefs\.speed\)/);
  assert.equal((app.match(/const pages = \[/g) || []).length, 1);
  assert.equal((app.match(/\['audio','Звук и речь'\]/g) || []).length, 1);
});

test('the backend indicator reflects the active backend', () => {
  assert.match(app, /Локально · \{backend\}/);
  assert.match(app, /invoke\('backend'\)/);
});

test('window geometry and overlay flags are unchanged', () => {
  const [main, ov] = conf.app.windows;
  assert.equal(main.width, 928);
  assert.equal(main.height, 676);
  assert.equal(main.minWidth, 810);
  assert.equal(main.minHeight, 620);
  assert.equal(ov.width, 536);
  assert.equal(ov.height, 262);
  assert.equal(ov.alwaysOnTop, true);
  assert.equal(ov.decorations, false);
  assert.equal(ov.skipTaskbar, true);
  assert.equal(ov.focus, false);
  assert.equal(ov.visible, false);
});

test('the overlay keeps its existing structure', () => {
  for (const part of ['class="hud"', 'class="grab"', 'id="ru"', 'id="en"', 'Озвучить', 'Перевести']) {
    assert.ok(overlay.includes(part), `missing overlay part: ${part}`);
  }
});

test('no horizontal scroll or overflow is introduced', () => {
  assert.doesNotMatch(css, /overflow-x:\s*scroll/);
  assert.doesNotMatch(app, /style="[^"]*width:\s*\d{4,}px/);
});
