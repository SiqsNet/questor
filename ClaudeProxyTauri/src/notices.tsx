import { useCallback, useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { CircleAlert, Info, TriangleAlert, X } from 'lucide-react';
import { api } from './api';
import { tr } from './i18n';
import type { AppNotice } from './types';

const INFO_HIDE_MS = 12000;
const VISIBLE = 5;
const icon = (level: AppNotice['level']) => level === 'error' ? <CircleAlert size={16}/> : level === 'warning' ? <TriangleAlert size={16}/> : <Info size={16}/>;

/**
 * Powiadomienia aplikacji w prawym górnym rogu (jak systemowe): wyniki przeglądu zadań i crona po starcie, błędne zadania, uszkodzone ustawienia.
 * Backend trzyma je w pamięci (`notices_list`), więc te sprzed otwarcia okna też się pojawiają. `error` i `warning` zostają do zamknięcia
 * albo do naprawy problemu (`app_notice_dismissed`), `info` znika po kilkunastu sekundach.
 */
export function NoticeStack() {
  const [items, setItems] = useState<AppNotice[]>([]);
  const put = useCallback((notice: AppNotice) => setItems(previous => [...previous.filter(item => item.key !== notice.key), notice]), []);
  const drop = useCallback((key: string) => setItems(previous => previous.filter(item => item.key !== key)), []);
  useEffect(() => {
    let disposed = false;
    const offs: (() => void)[] = [];
    void api.noticesList().then(list => { if (!disposed) setItems(list ?? []); }).catch(() => {});
    void listen<AppNotice>('app_notice', event => put(event.payload)).then(off => { if (disposed) off(); else offs.push(off); }).catch(() => {});
    void listen<{ key: string }>('app_notice_dismissed', event => drop(event.payload.key)).then(off => { if (disposed) off(); else offs.push(off); }).catch(() => {});
    return () => { disposed = true; offs.forEach(off => off()); };
  }, [put, drop]);
  useEffect(() => {
    const timers = items.filter(item => item.level === 'info').map(item => window.setTimeout(() => { drop(item.key); void api.noticeDismiss(item.key).catch(() => {}); }, INFO_HIDE_MS));
    return () => timers.forEach(timer => window.clearTimeout(timer));
  }, [items, drop]);
  if (!items.length) return null;
  const close = (key: string) => { drop(key); void api.noticeDismiss(key).catch(() => {}); };
  const shown = items.slice(-VISIBLE).reverse();
  const hidden = items.length - shown.length;
  return <div className="notice-stack" role="region" aria-label={tr('notices.powiadomienia')} aria-live="polite">
    {shown.map(item => <article key={item.key} className={`notice notice-${item.level}`} role={item.level === 'error' ? 'alert' : 'status'}>
      <span className="notice-icon">{icon(item.level)}</span>
      <div className="notice-body"><strong>{item.title}</strong>{item.text && <p>{item.text}</p>}</div>
      <button type="button" className="notice-close" aria-label={tr('notices.zamknij_powiadomienie')} onClick={() => close(item.key)}><X size={14}/></button>
    </article>)}
    {(hidden > 0 || items.length > 1) && <div className="notice-footer">
      {hidden > 0 && <span>{tr('notices.i_jeszcze', { count: hidden })}</span>}
      <button type="button" className="notice-clear" onClick={() => items.forEach(item => close(item.key))}>{tr('notices.zamknij_wszystkie')}</button>
    </div>}
  </div>;
}
