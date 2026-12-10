import { useEffect, useState, useSyncExternalStore } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Copy, Minus, Square, X } from 'lucide-react';
import quaestorMark from './assets/quaestor-mark.png';
import { tr } from './i18n';
import { isWindows } from './platform';

// Własny pasek tytułu w kolorach motywu aplikacji. Okno startuje bez dekoracji systemowych (tauri.conf.json: decorations=false);
// ustawienie „Systemowy pasek tytułu” przywraca belkę systemu (zapis w localStorage, bez zmian w backendzie).
const KEY = 'quaestor.native-titlebar';
const listeners = new Set<() => void>();
let state = { native: nativeTitlebar(), applied: false, busy: false, error: '' };
function publish(update: Partial<typeof state>) {
  state = { ...state, ...update };
  listeners.forEach(listener => listener());
}
function useTitlebarState() {
  return useSyncExternalStore(listener => { listeners.add(listener); return () => { listeners.delete(listener); }; }, () => state);
}

export function nativeTitlebar(): boolean {
  try { return localStorage.getItem(KEY) === '1'; } catch { return false; }
}
export async function setNativeTitlebar(value: boolean) {
  if (state.busy) return;
  const win = currentWindow();
  publish({ busy: true, error: '' });
  try {
    if (win && await win.isDecorated() !== value) {
      // Windows musi przeliczyć obszar klienta poza stanem zmaksymalizowanym.
      // Nie chowamy belki aplikacji przed zakończeniem zmiany dekoracji.
      const restoreMaximized = isWindows && await win.isMaximized();
      if (restoreMaximized) await win.unmaximize();
      try { await win.setDecorations(value); }
      finally { if (restoreMaximized) await win.maximize(); }
    }
    try { localStorage.setItem(KEY, value ? '1' : '0'); } catch { /* działa też bez localStorage */ }
    publish({ native: value, applied: value });
  } catch {
    // Synchronizuj UI z rzeczywistym stanem również przy częściowym niepowodzeniu.
    const applied = await win?.isDecorated().catch(() => state.applied) ?? state.applied;
    publish({ native: applied, applied, error: tr('titlebar.change_failed') });
  } finally { publish({ busy: false }); }
}
export function useNativeTitlebar(): [boolean, (value: boolean) => void] {
  return [useTitlebarState().native, value => { void setNativeTitlebar(value); }];
}

function currentWindow() {
  try { return getCurrentWindow(); } catch { return null; }
}

export function TitleBar() {
  const { applied: native } = useTitlebarState();
  const [maximized, setMaximized] = useState(false);
  const win = currentWindow();

  useEffect(() => { void setNativeTitlebar(state.native); }, []);

  // Belka jest częścią układu, a panele pływające znają jej wysokość.
  useEffect(() => {
    if (!win) return;
    document.documentElement.dataset.titlebar = native ? 'native' : 'custom';
    return () => { delete document.documentElement.dataset.titlebar; };
  }, [native]);

  useEffect(() => {
    if (!win) return;
    let disposed = false;
    let off: (() => void) | undefined;
    const sync = () => { void win.isMaximized().then(value => { if (!disposed) setMaximized(value); }).catch(() => {}); };
    sync();
    void win.onResized(sync).then(fn => { if (disposed) fn(); else off = fn; }).catch(() => {});
    return () => { disposed = true; off?.(); };
  }, []);

  if (!win || native) return null;
  const run = (action: () => Promise<void>) => () => { void action().catch(() => {}); };
  return <header className="titlebar" data-tauri-drag-region>
    <div className="titlebar-title" data-tauri-drag-region><img src={quaestorMark} alt="" draggable={false} data-tauri-drag-region/><strong data-tauri-drag-region>Quaestor</strong></div>
    <div className="titlebar-controls">
      <button type="button" aria-label={tr('titlebar.minimalizuj')} title={tr('titlebar.minimalizuj')} onClick={run(() => win.minimize())}><Minus size={15}/></button>
      <button type="button" aria-label={maximized ? tr('titlebar.przywroc') : tr('titlebar.maksymalizuj')} title={maximized ? tr('titlebar.przywroc') : tr('titlebar.maksymalizuj')} onClick={run(() => win.toggleMaximize())}>{maximized ? <Copy size={13}/> : <Square size={13}/>}</button>
      <button type="button" className="titlebar-close" aria-label={tr('titlebar.zamknij')} title={tr('titlebar.zamknij')} onClick={run(() => win.close())}><X size={16}/></button>
    </div>
  </header>;
}

export function TitlebarSetting() {
  const [native, setNative] = useNativeTitlebar();
  const { busy, error } = useTitlebarState();
  return <div className="titlebar-setting"><label className="checkbox-label"><input type="checkbox" checked={native} disabled={busy} onChange={event => setNative(event.target.checked)}/><span><strong>{tr('titlebar.systemowy_pasek_tytulu')}</strong><span className="muted"> {tr('titlebar.systemowy_pasek_opis')}</span></span></label>{error && <p className="text-error" role="alert">{error}</p>}</div>;
}
