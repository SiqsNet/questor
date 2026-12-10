// Stosowanie motywu kolorów z wtyczki: osobny <style> z nadpisanymi tokenami dla palety jasnej i ciemnej.
import type { Plugin } from '../types';

const STYLE_ID = 'quaestor-color-theme';
const SWATCH = ['--bg', '--surface', '--accent', '--text', '--success'];
// Kolory motywu domyślnego (style.css) do podglądu kafelków.
const DEFAULTS: Record<'light' | 'dark', Record<string, string>> = {
  dark: { '--bg': '#18191b', '--surface': '#202124', '--accent': '#d69b7e', '--text': '#e9e8e4', '--success': '#71ba96' },
  light: { '--bg': '#faf9f6', '--surface': '#ffffff', '--accent': '#b56f4c', '--text': '#252824', '--success': '#287a50' },
};

/** Ten sam wzorzec co `valid_color` w plugins.rs: hex albo rgb/rgba/hsl/hsla z cyframi, separatorami i jednostkami kąta. */
function validColor(value: unknown): value is string {
  if (typeof value !== 'string') return false;
  const v = value.trim();
  if (/^#([0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(v)) return true;
  const m = /^(rgb|rgba|hsl|hsla)\((.*)\)$/.exec(v);
  return !!m && /^[0-9 .,%/]*$/.test(m[2].replace(/grad|deg|turn|rad/g, ''));
}

function rules(palette: Record<string, string> | undefined, tokens: string[]): string {
  return Object.entries(palette ?? {}).filter(([token, value]) => tokens.includes(token) && validColor(value))
    .map(([token, value]) => `${token}: ${value};`).join(' ');
}

export function applyColorTheme(plugin: Plugin | null, tokens: string[]): void {
  const existing = document.getElementById(STYLE_ID);
  if (!plugin) { existing?.remove(); return; }
  const data = plugin.payload.data ?? {};
  const css = `:root[data-theme='light'] { ${rules(data.light, tokens)} } :root[data-theme='dark'] { ${rules(data.dark, tokens)} }`;
  const style = existing ?? Object.assign(document.createElement('style'), { id: STYLE_ID });
  style.textContent = css;
  if (!existing) document.head.appendChild(style);
}

/** Pięć kolorów do podglądu kafelka; brakujące tokeny z motywu domyślnego. */
export function themeSwatches(plugin: Plugin | null, mode: 'light' | 'dark'): string[] {
  const palette: Record<string, string> = plugin?.payload.data?.[mode] ?? {};
  return SWATCH.map(token => palette[token] ?? DEFAULTS[mode][token]);
}
