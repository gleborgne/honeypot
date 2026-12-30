// Before anything is drawn: the theme chosen on this phone (src/state/theme.ts).
try {
  const chosen = localStorage.getItem('hp.theme');
  if (chosen === 'light' || chosen === 'dark') document.documentElement.dataset.theme = chosen;
} catch {
  // The theme of the phone, then.
}
