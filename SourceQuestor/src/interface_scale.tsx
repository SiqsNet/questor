import { useEffect, useSyncExternalStore } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { Minus, Plus } from 'lucide-react';
import { tr } from './i18n';

const KEY = 'quaestor.interface-scale';
const MIN = 80, MAX = 200;
function load() {
  try { const n = Number(localStorage.getItem(KEY)); return Number.isFinite(n) && n >= MIN && n <= MAX ? Math.round(n / 10) * 10 : 100; }
  catch { return 100; }
}
let state = { percent: load(), busy: false, error: '' };
const listeners = new Set<() => void>();
const publish = (next: Partial<typeof state>) => { state = { ...state, ...next }; listeners.forEach(listener => listener()); };
function useScale() {
  return useSyncExternalStore(listener => { listeners.add(listener); return () => { listeners.delete(listener); }; }, () => state);
}
async function setScale(percent: number) {
  if (state.busy) return;
  percent = Math.min(MAX, Math.max(MIN, percent));
  publish({ busy: true, error: '' });
  try {
    // Prawdziwy zoom WebView: skaluje także menu, ikony i panele portalowe.
    // Współrzędne wskaźnika i viewportu pozostają w jednym układzie CSS.
    await getCurrentWebview().setZoom(percent / 100);
    try { localStorage.setItem(KEY, String(percent)); } catch { /* bieżąca sesja */ }
    publish({ percent });
  } catch { publish({ error: tr('interface_scale.failed') }); }
  finally { publish({ busy: false }); }
}

export function InterfaceScaleController() {
  useEffect(() => {
    void setScale(state.percent);
    const keydown = (event: KeyboardEvent) => {
      if ((!event.ctrlKey && !event.metaKey) || event.altKey) return;
      const increase = event.key === '+' || event.key === '=' || event.code === 'NumpadAdd';
      const decrease = event.key === '-' || event.code === 'NumpadSubtract';
      if (!increase && !decrease && event.key !== '0') return;
      event.preventDefault();
      event.stopPropagation();
      void setScale(event.key === '0' ? 100 : state.percent + (increase ? 10 : -10));
    };
    // Przed xterm: te skróty regulują aplikację, nie wysyłają znaków do powłoki.
    window.addEventListener('keydown', keydown, true);
    let lastWheelAt = -Infinity;
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey || event.altKey || event.deltaY === 0) return;
      // Nie przewijaj czatu/terminala i nie uruchamiaj niezależnego zoomu przeglądarki.
      event.preventDefault();
      event.stopPropagation();
      // Gęste zdarzenia gładzika nie powinny od razu przeskakiwać między 80 i 200%.
      if (event.timeStamp - lastWheelAt < 120) return;
      lastWheelAt = event.timeStamp;
      void setScale(state.percent + (event.deltaY < 0 ? 10 : -10));
    };
    window.addEventListener('wheel', wheel, { capture: true, passive: false });
    return () => {
      window.removeEventListener('keydown', keydown, true);
      window.removeEventListener('wheel', wheel, true);
    };
  }, []);
  return null;
}

export function InterfaceScaleSetting() {
  const { percent, busy, error } = useScale();
  return <section className="settings-section interface-scale-setting">
    <h2>{tr('interface_scale.title')}</h2><p className="muted">{tr('interface_scale.description')}</p>
    <div className="interface-scale-controls" role="group" aria-label={tr('interface_scale.title')}>
      <button type="button" className="button secondary" aria-label={tr('interface_scale.decrease')} disabled={busy || percent <= MIN} onClick={() => { void setScale(percent - 10); }}><Minus size={16}/></button>
      <select aria-label={tr('interface_scale.title')} value={percent} disabled={busy} onChange={event => { void setScale(Number(event.target.value)); }}>{Array.from({ length: 13 }, (_, i) => 80 + i * 10).map(n => <option key={n} value={n}>{n}%</option>)}</select>
      <button type="button" className="button secondary" aria-label={tr('interface_scale.increase')} disabled={busy || percent >= MAX} onClick={() => { void setScale(percent + 10); }}><Plus size={16}/></button>
      <button type="button" className="button secondary" disabled={busy || percent === 100} onClick={() => { void setScale(100); }}>{tr('interface_scale.reset')}</button>
    </div>
    <small className="muted">{tr('interface_scale.shortcuts')}</small>
    {error && <p className="text-error" role="alert">{error}</p>}
  </section>;
}
