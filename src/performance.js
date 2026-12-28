export function performancePrefs(value) {
  const {mode, budget, threads} = value ?? {};
  const valid = Number.isInteger(budget) && budget>=256 && budget<=1024 && budget%64===0;
  return {
    mode: valid && ['auto','gpu'].includes(mode) ? mode : 'cpu',
    budget: valid ? budget : 768,
    threads: [1,2,3,4].includes(threads) ? threads : null
  };
}

// Existing installations keep their voice. Never silently transmit a line
// in another voice if a previously installed voice pack has disappeared.
export function initialVoice(saved,installed,count) {
  if(Number.isInteger(saved) && ((saved>=0 && saved<11)||(saved>=100 && saved<100+count))) return saved;
  return installed && count>0 ? 100 : 0;
}
