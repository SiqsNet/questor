import { useEffect, useRef, useSyncExternalStore } from 'react';
import { tr } from './i18n';

const KEY = 'quaestor.terminal-dock-width';
let saved = 0;
try { const n = Number(localStorage.getItem(KEY)); if (Number.isFinite(n) && n > 0) saved = n; } catch { /* bieżąca sesja */ }
const listeners = new Set<() => void>();
let width = 0;
export function dockBounds() {
  const sidebar = document.querySelector('.sidebar')?.getBoundingClientRect().width ?? 0;
  const available = Math.max(0, window.innerWidth - sidebar);
  const min = Math.min(320, Math.floor(available / 2));
  return { min, max: Math.max(min, available - 320) };
}
function fitWidth(value = saved || window.innerWidth * 0.4) {
  const { min, max } = dockBounds();
  const next = Math.round(Math.min(max, Math.max(min, value)));
  document.documentElement.style.setProperty('--terminal-dock-width', `${next}px`);
  if (next !== width) { width = next; listeners.forEach(listener => listener()); }
}
function setWidth(value: number) {
  fitWidth(value);
  saved = width;
  try { localStorage.setItem(KEY, String(saved)); } catch { /* bieżąca sesja */ }
}
export function useTerminalDockWidth(sidebarHidden: boolean, docked: boolean) {
  useEffect(() => {
    const sync = () => fitWidth();
    sync();
    window.addEventListener('resize', sync);
    return () => window.removeEventListener('resize', sync);
  }, [sidebarHidden, docked]);
}

export function TerminalSplitter() {
  const current = useSyncExternalStore(listener => { listeners.add(listener); return () => { listeners.delete(listener); }; }, () => width);
  const dragging = useRef(false);
  const { min, max } = dockBounds();
  return <div className="terminal-splitter" role="separator" tabIndex={0} aria-orientation="vertical"
    aria-label={tr('terminal_splitter.label')} title={tr('terminal_splitter.hint')} aria-valuemin={min} aria-valuemax={max} aria-valuenow={current}
    onPointerDown={event => { if (event.button !== 0) return; event.preventDefault(); event.stopPropagation(); dragging.current = true; event.currentTarget.setPointerCapture(event.pointerId); }}
    onPointerMove={event => { if (dragging.current) setWidth(window.innerWidth - event.clientX); }}
    onPointerUp={event => { dragging.current = false; if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId); }}
    onPointerCancel={() => { dragging.current = false; }} onLostPointerCapture={() => { dragging.current = false; }}
    onDoubleClick={() => setWidth(window.innerWidth * 0.4)}
    onKeyDown={event => {
      const step = event.shiftKey ? 50 : 10;
      if (!['ArrowLeft', 'ArrowRight', 'Home', 'End', 'Enter'].includes(event.key)) return;
      event.preventDefault(); event.stopPropagation();
      setWidth(event.key === 'Home' ? min : event.key === 'End' ? max : event.key === 'Enter' ? window.innerWidth * 0.4 : current + (event.key === 'ArrowLeft' ? step : -step));
    }}><span/></div>;
}
