import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { Info } from 'lucide-react';
import { api } from './api';
import type { TurnDiagnosticsData } from './types';
import { currentLocale, tr } from './i18n';
import { ContextBreakdown } from './context_breakdown';

export function TurnDiagnostics({ messageId }: { messageId: string }) {
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<TurnDiagnosticsData | null>(null);
  const [error, setError] = useState('');
  const loading = useRef(false);
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLSpanElement>(null);
  const [position, setPosition] = useState<CSSProperties>({});
  useEffect(() => { if (open) panel.current?.showPopover(); }, [open]);
  const tooltipId = `turn-info-${messageId}`;
  async function show() {
    const rect = button.current?.getBoundingClientRect();
    if (rect) setPosition({ left: Math.max(12, Math.min(rect.left - 280, window.innerWidth - 652)),
      ...(rect.top > window.innerHeight / 2 ? { bottom: window.innerHeight - rect.top + 6, top: 'auto' } : { top: rect.bottom + 6, bottom: 'auto' }) });
    setOpen(true);
    if (data || loading.current) return;
    loading.current = true; setError('');
    try { setData(await api.messageDiagnostics(messageId)); }
    catch (e) { setError(String(e)); }
    finally { loading.current = false; }
  }
  return <span className="turn-info" onMouseEnter={() => void show()} onMouseLeave={() => setOpen(false)}
    onFocus={() => void show()} onBlur={event => { if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false); }}
    onKeyDown={event => { if (event.key === 'Escape') { setOpen(false); event.stopPropagation(); } }}>
    <button ref={button} type="button" className="icon-button" aria-label={tr('turn_info.title')} aria-expanded={open} aria-controls={tooltipId}
      onClick={() => void show()}><Info size={15}/></button>
    {open && <span ref={panel} popover="manual" style={position} className="turn-info-panel" id={tooltipId} role="region" aria-label={tr('turn_info.title')}>
      <strong>{tr('turn_info.title')}</strong>
      {error ? <span className="text-error">{error}</span> : !data ? <span>{tr('turn_info.loading')}</span> : <>
        <span className="turn-info-original">{data.content}</span>
        {!data.events?.length && <span>{tr('turn_info.no_logs')}</span>}
        {data.events?.map((event, index) => <span className="turn-info-event" key={index}>
          <strong>{new Date(event.timestamp).toLocaleString(currentLocale())} · {String(event.details?.provider ?? event.provider)} · {event.status}</strong>
          <span>{event.message}</span>
          {event.action === 'budget_plan' && event.details && <ContextBreakdown data={event.details}/>}
          {event.details?.model != null && <span>{tr('turn_info.model')}: {String(event.details.model)}</span>}
          {event.details?.error_type != null && <span>{tr('turn_info.error_type')}: {String(event.details.error_type)}</span>}
          {event.details?.http_status != null && <span>HTTP: {String(event.details.http_status)}</span>}
          {event.details?.duration_ms != null && <span>{tr('turn_info.duration')}: {String(event.details.duration_ms)} ms</span>}
          {event.details && <details><summary>{tr('turn_info.technical')}</summary><pre>{JSON.stringify(event.details, null, 2)}</pre></details>}
        </span>)}
        {data.events?.length >= data.limit && <span>{tr('turn_info.limit', { count: data.limit })}</span>}
      </>}
    </span>}
  </span>;
}
