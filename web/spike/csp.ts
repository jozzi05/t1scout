// Imported first by main.tsx: records CSP violations (eval, new Function, inline <style>, style attributes).
// The measurement script also collects "Refused to …" console messages, which catch anything blocked earlier.
window.__spike = { violations: [], windowUpdates: 0, ready: {} };
document.addEventListener('securitypolicyviolation', (e) => {
  window.__spike.violations.push(
    `${e.effectiveDirective} ${e.blockedURI} ${e.sourceFile}:${String(e.lineNumber)}`,
  );
});
export {};
