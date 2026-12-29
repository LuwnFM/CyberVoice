export const defaults = {
  binds: ['F6','F8','F10','F9','KeyV'],
  enabled:true, ptt:false, slang:true, hide:true, input:'', output:'', voice:100, speed:1
};
export const commands = [
  ['type', 'Ввести текст', 'Открыть оверлей и поставить курсор в поле ввода'],
  ['mic', 'Записать речь', 'Удерживать во время записи, отпустить для перевода'],
  ['send', 'Озвучить перевод', 'Передать проверенную английскую реплику'],
  ['stop', 'Остановить', 'Прервать запись, перевод или воспроизведение'],
  ['radio', 'Кнопка в игре', 'Та же клавиша, что и в настройках голосового чата']
];
const names = {Backquote:'`', Space:'Пробел',Comma:',',Period:'.',Slash:'/',Semicolon:';',Quote:"'",BracketLeft:'[',BracketRight:']',Backslash:'\\',Minus:'−',Equal:'=',PageDown:'PgDn',PageUp:'PgUp'};
export const display = combo => combo.split('+').map(k=>names[k] ?? k.replace(/^(Key|Digit)/,'').replace('Numpad','Num ')).join(' + ');

export function capture(e,index,binds) {
  const {code,metaKey,ctrlKey,altKey,shiftKey}=e;
  if (/^(Control|Shift|Alt|Meta)(Left|Right)$/.test(code)) return null;
  if (metaKey || !(/^(Key[A-Z]|Digit\d|Numpad\d|F([1-9]|1\d|2[0-4])|Insert|Home|End|Delete|PageUp|PageDown|Arrow(Up|Down|Left|Right))$/.test(code) || Object.hasOwn(names,code)))
    throw Error('Выберите другую клавишу. Esc отменяет назначение.');
  const modifiers=[ctrlKey&&'Ctrl',altKey&&'Alt',shiftKey&&'Shift'].filter(Boolean);
  if (index===4 && (modifiers.length || /^(Insert|Home|End|Delete|Page|Arrow)/.test(code)))
    throw Error('Для чата нажмите одну букву, цифру, знак, пробел или F-клавишу.');
  const value=[...modifiers,code].join('+');
  if (altKey && code==='F4' || ctrlKey && altKey && code==='Delete') throw Error('Это системное сочетание.');
  const conflict=binds.findIndex((v,i)=>i!==index && v===value);
  if (conflict>=0) throw Error('Уже назначено для «'+commands[conflict][1]+'».');
  return value;
}
