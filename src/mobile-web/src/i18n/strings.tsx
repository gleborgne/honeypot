// The `mobile.*` strings of the catalogs, served by the PC. The page holds no sentence of its own.
// The last set is remembered, so that the installed app can say the PC does not answer.

import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import { setRequestLanguage, startWith, tagOf } from '../api/http';
import { keepNotice } from '../state/push';
import { Store, useStore } from '../state/store';

export type Lang = 'en' | 'fr';

const LANG = 'hp.lang';

export function detectLang(): Lang {
  const chosen = localStorage.getItem(LANG);
  if (chosen === 'en' || chosen === 'fr') return chosen;
  return navigator.language.toLowerCase().startsWith('fr') ? 'fr' : 'en';
}

export const language = new Store<Lang>('en');

export function chooseLanguage(lang: Lang): void {
  localStorage.setItem(LANG, lang);
  language.set(lang);
}

export type Strings = Record<string, string>;
type Args = Record<string, string | number>;

export function translate(strings: Strings, key: string, args: Args = {}): string {
  const text = strings[key] ?? key;
  return text.replace(/%\{(\w+)\}/g, (whole, name: string) => String(args[name] ?? whole));
}

export interface Words {
  lang: Lang;
  t(key: string, args?: Args): string;
  /** A key with `one` and `other` forms. French counts 0 as one, like the Rust side. */
  plural(key: string, count: number): string;
}

export function words(lang: Lang, strings: Strings): Words {
  const t = (key: string, args?: Args) => translate(strings, key, args);
  return {
    lang,
    t,
    plural: (key, count) => {
      const one = lang === 'fr' ? count === 0 || count === 1 : count === 1;
      return t(`${key}.${one ? 'one' : 'other'}`, { count });
    },
  };
}

const Context = createContext<Words>(words('en', {}));

export const useWords = (): Words => useContext(Context);
export const WordsProvider = Context.Provider;

function remembered(lang: Lang): Strings | null {
  try {
    const map = JSON.parse(localStorage.getItem(`hp.strings.${lang}`) ?? 'null') as Strings | null;
    const tag = localStorage.getItem(`hp.strings.${lang}.tag`);
    // Said to the PC, which sends the texts again only when they changed.
    if (map && tag) startWith('/api/strings', tag, map);
    return map;
  } catch {
    return null;
  }
}

/** Loads the strings of the chosen language, then draws the page. */
export function WordsLoader({ children, waiting }: { children: ReactNode; waiting: (failed: boolean, retry: () => void) => ReactNode }) {
  const lang = useStore(language);
  const [strings, setStrings] = useState<{ lang: Lang; map: Strings } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [failed, setFailed] = useState(false);

  setRequestLanguage(lang);

  useEffect(() => {
    let stale = false;
    setFailed(false);
    document.documentElement.lang = lang;
    const before = remembered(lang);
    if (before) setStrings({ lang, map: before });
    api.strings().then(
      (map) => {
        if (stale) return;
        localStorage.setItem(`hp.strings.${lang}`, JSON.stringify(map));
        const tag = tagOf('/api/strings');
        if (tag) localStorage.setItem(`hp.strings.${lang}.tag`, tag);
        setStrings({ lang, map });
        void keepNotice(map).catch(() => {});
      },
      () => !stale && setFailed(true),
    );
    return () => {
      stale = true;
    };
  }, [lang, attempt]);

  const value = useMemo(() => (strings ? words(strings.lang, strings.map) : null), [strings]);
  if (!value) return waiting(failed, () => setAttempt(attempt + 1));
  return <WordsProvider value={value}>{children}</WordsProvider>;
}
