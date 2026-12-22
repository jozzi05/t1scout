// Blocking head script: apply the device override before the first paint.
(() => {
  try {
    const scheme = localStorage.getItem('t1scout.colorScheme');
    if (scheme === 'light' || scheme === 'dark') {
      document.documentElement.dataset.colorScheme = scheme;
    }
  } catch {
    // Storage is unavailable. CSS follows the system preference.
  }
})();
