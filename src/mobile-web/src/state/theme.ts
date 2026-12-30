// Light or dark: as the phone, or as chosen on it. `public/look.js` puts the choice before the first
// drawing; `/theme.css` reads it from the root of the page.

import { Store } from './store';

export type Theme = 'auto' | 'light' | 'dark';

const THEME = 'hp.theme';

function kept(): Theme {
  const chosen = localStorage.getItem(THEME);
  return chosen === 'light' || chosen === 'dark' ? chosen : 'auto';
}

export const theme = new Store<Theme>(kept());

/** The bar of the phone over the page: one colour for each theme, as `index.html` gives them. */
const bars = [...document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')].map((meta) => ({ meta, own: meta.content }));

function show(chosen: Theme): void {
  const root = document.documentElement;
  if (chosen === 'auto') delete root.dataset['theme'];
  else root.dataset['theme'] = chosen;
  const [light, dark] = bars;
  for (const { meta, own } of bars) meta.content = (chosen === 'light' ? light?.own : chosen === 'dark' ? dark?.own : own) ?? own;
}

show(theme.get());
theme.subscribe(() => show(theme.get()));
// Chosen in another tab.
addEventListener('storage', (event) => {
  if (event.key === THEME || event.key === null) theme.set(kept());
});

export function chooseTheme(chosen: Theme): void {
  if (chosen === 'auto') localStorage.removeItem(THEME);
  else localStorage.setItem(THEME, chosen);
  theme.set(chosen);
}
