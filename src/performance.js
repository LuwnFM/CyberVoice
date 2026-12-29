export function performancePrefs(value) {
  const {mode, budget, threads} = value ?? {};
  const profile = mode==='gpu' ? 'hybrid' : mode;
  const valid = Number.isInteger(budget) && budget>=256 && budget<=1024 && budget%64===0;
  return {
    mode: value==null ? 'auto' : valid && ['auto','hybrid','gaming'].includes(profile) ? profile : 'cpu',
    budget: valid ? budget : 768,
    threads: [1,2,3,4].includes(threads) ? threads : null
  };
}

// Keep valid presets even when the model pack needs repair.
export function initialVoice(saved,count) {
  return Number.isInteger(saved) && saved>=100 && saved<100+count ? saved : 100;
}
