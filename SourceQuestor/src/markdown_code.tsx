// Bloki kodu w odpowiedziach modelu (np. INSERT SQL): czysty tekst gotowy do skopiowania, z nagłówkiem języka.
// Naprawia też odpowiedzi, w których model zwrócił dosłowne sekwencje "\n" zamiast nowych linii (podwójnie escapowany JSON).
import { useState, type ReactNode } from 'react';
import { Check, Copy } from 'lucide-react';
import { tr } from './i18n';

type HastNode = { type?: string; value?: string; tagName?: string; properties?: { className?: unknown }; children?: HastNode[] };

function textOf(node?: HastNode): string {
  if (!node) return '';
  if (node.type === 'text') return node.value ?? '';
  return (node.children ?? []).map(textOf).join('');
}

/**
 * Zamienia dosłowne \n, \r\n i \t na znaki tylko w tekście wyglądającym na podwójnie escapowany JSON:
 * brak prawdziwej nowej linii, co najmniej dwa "\n", wzorzec typowy dla escapowania ("\n\n", ";\n", ")\n", ",\n", "\n  ")
 * i brak ścieżek Windows (C:\nowy, \\serwer), które inaczej zostałyby zepsute.
 */
export function repairEscapes(value: string): string {
  if (value.includes('\n')) return value;
  const count = (value.match(/\\n/g) ?? []).length;
  if (count < 2) return value;
  if (/[A-Za-z]:\\|\\\\[A-Za-z0-9]/.test(value)) return value;
  if (!/\\n\\n|[;,)}\]]\\n|\\n {2}/.test(value)) return value;
  return value.replace(/\\r\\n|\\n/g, '\n').replace(/\\t/g, '\t');
}

/** Komponent `pre` dla react-markdown. */
export function CodeBlock(props: { node?: unknown; children?: ReactNode }) {
  const node = props.node as HastNode | undefined;
  const code = node?.children?.find(child => child.tagName === 'code');
  const rawClass = code?.properties?.className;
  const classes = Array.isArray(rawClass) ? rawClass.map(String) : typeof rawClass === 'string' ? rawClass.split(/\s+/) : [];
  const language = classes.find(name => name.startsWith('language-'))?.slice('language-'.length) ?? '';
  const value = repairEscapes(textOf(code ?? node).replace(/\n$/, ''));
  const [state, setState] = useState<'idle' | 'copied' | 'error'>('idle');

  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      setState('copied');
    } catch {
      setState('error');
    }
    setTimeout(() => setState('idle'), 2000);
  }

  return <div className="code-block">
    <div className="code-block-header">
      <span>{language ? language.toUpperCase() : tr('markdown_code.kod')}</span>
      <button type="button" onClick={() => { void copy(); }} title={tr('markdown_code.kopiuj_sam_kod_bez_znacznikow')}>
        {state === 'copied' ? <Check size={13}/> : <Copy size={13}/>}{state === 'copied' ? tr('markdown_code.skopiowano') : state === 'error' ? tr('markdown_code.blad_kopiowania') : tr('markdown_code.kopiuj')}
      </button>
    </div>
    <pre><code className={classes.join(' ') || undefined}>{value}</code></pre>
  </div>;
}

/** Polecenie albo treść z kart (Claude Code, odczyt debaty, podgląd pracy): ten sam wygląd co blok kodu, z „Kopiuj”. */
export function CommandBlock({ value, language = '' }: { value: string; language?: string }) {
  const [state, setState] = useState<'idle' | 'copied' | 'error'>('idle');
  async function copy() {
    try { await navigator.clipboard.writeText(value); setState('copied'); } catch { setState('error'); }
    setTimeout(() => setState('idle'), 2000);
  }
  return <div className="code-block command-block">
    <div className="code-block-header">
      <span>{language ? language.toUpperCase() : tr('markdown_code.kod')}</span>
      <button type="button" onClick={() => { void copy(); }} title={tr('markdown_code.kopiuj')}>
        {state === 'copied' ? <Check size={13}/> : <Copy size={13}/>}{state === 'copied' ? tr('markdown_code.skopiowano') : state === 'error' ? tr('markdown_code.blad_kopiowania') : tr('markdown_code.kopiuj')}
      </button>
    </div>
    <pre><code>{value}</code></pre>
  </div>;
}
