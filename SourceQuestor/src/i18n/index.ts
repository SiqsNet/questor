// Tłumaczenia interfejsu (i18next). Polski jest wbudowany i jest językiem zapasowym;
// pozostałe języki przychodzą z wtyczek typu `language` (id wtyczki = kod języka i18next).
import i18next from 'i18next';
import { initReactI18next } from 'react-i18next';
import pl from './pl.json';
import type { Plugin } from '../types';

export const i18n = i18next;
/** Tłumaczenie poza hookiem (komponenty odświeżają się, bo App subskrybuje zmianę języka przez useTranslation). */
export const tr = ((...args: unknown[]) => (i18next.t as unknown as (...a: unknown[]) => string)(...args)) as unknown as typeof i18next.t;
const locales: Record<string, string> = { pl: 'pl-PL' };

void i18n.use(initReactI18next).init({
  lng: 'pl', fallbackLng: 'pl', resources: { pl: { translation: pl } },
  interpolation: { escapeValue: false }, returnNull: false, keySeparator: false, nsSeparator: false,
  // Id wtyczek to kody języków (np. `pt-br`, `lang-en`): bez normalizacji wielkości liter i bez szukania słownika „rodzica” (`lang`).
  lowerCaseLng: true, load: 'currentOnly',
  initAsync: false,
});

/** Kod locale bezpieczny dla `Intl` (zły kod z wtyczki → `pl-PL`, zamiast wyjątku w renderze). */
function safeLocale(value: unknown): string {
  try { return typeof value === 'string' && value ? Intl.getCanonicalLocales(value)[0] ?? 'pl-PL' : 'pl-PL'; } catch { return 'pl-PL'; }
}

const registered = new Map<string, string>();

/** Rejestruje słowniki z włączonych wtyczek językowych. Słownik rejestruje się ponownie tylko po zmianie wtyczki
 *  (nowa wersja/import) i wtedy w całości zastępuje poprzedni; aktywny język odświeża interfejs od razu. */
export function registerLanguages(plugins: Plugin[]): void {
  for (const plugin of plugins) {
    if (plugin.type !== 'language' || !plugin.enabled) continue;
    const id = plugin.id.toLowerCase();
    const stamp = `${plugin.version}|${plugin.updated_at}`;
    if (registered.get(id) === stamp) continue;
    const data = plugin.payload.data ?? {};
    locales[id] = safeLocale(data.locale);
    if (i18n.hasResourceBundle(id, 'translation')) i18n.removeResourceBundle(id, 'translation');
    i18n.addResourceBundle(id, 'translation', data.strings ?? {}, false, true);
    registered.set(id, stamp);
    if (i18n.language === id) i18n.emit('languageChanged', id);
  }
}

/** Przełącza język; nieznany albo niezarejestrowany → polski. Ustawia `lang` na <html>. */
export async function setLanguage(id: string): Promise<void> {
  id = id.toLowerCase();
  const target = id === 'pl' || i18n.hasResourceBundle(id, 'translation') ? id : 'pl';
  if (i18n.language !== target) await i18n.changeLanguage(target);
  document.documentElement.lang = (locales[target] ?? 'pl').split('-')[0];
}

/** Locale do `Intl` dla aktywnego języka (np. `pl-PL`, `en`). */
export function currentLocale(): string { return locales[i18n.language] ?? 'pl-PL'; }
