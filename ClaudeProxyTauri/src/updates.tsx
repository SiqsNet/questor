import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Download, LoaderCircle, RefreshCw, X } from 'lucide-react';
import { tr } from './i18n';

type UpdateStatus = { phase: string; current_release: string; available_release: string | null; message: string; notes: string; downloaded: number; total: number; changed_files: number; checked_at: string | null; endpoint: string };
const size = (n: number) => `${(n / 1048576).toFixed(1)} MB`;

export function UpdateIndicator({ agentBusy }: { agentBusy: boolean }) {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const button = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    let stopped = false, off: (() => void) | undefined;
    const refresh = () => { void invoke<UpdateStatus>('updates_status').then(value => { if (!stopped && value) setStatus(value); }).catch(() => {}); };
    refresh();
    // Potwierdzenie dopiero po uruchomieniu Reacta i poprawnym bootstrapie App.
    void invoke('updates_confirm_ready').catch(() => {});
    void listen<UpdateStatus>('update_status', event => { if (!stopped) setStatus(event.payload); }).then(fn => { if (stopped) fn(); else off = fn; }).catch(() => {});
    const timer = window.setInterval(refresh, 30_000);
    return () => { stopped = true; off?.(); window.clearInterval(timer); };
  }, []);
  useEffect(() => {
    if (!open) return;
    close.current?.focus();
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.preventDefault(); setOpen(false); button.current?.focus(); }
      if (event.key === 'Tab') {
        const items = [...(dialog.current?.querySelectorAll<HTMLElement>('button:not(:disabled),a[href],select:not(:disabled)') ?? [])];
        const first = items[0], last = items.at(-1);
        if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
        else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
      }
    };
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, [open]);
  async function run(command: 'updates_check' | 'updates_download' | 'updates_install') {
    setBusy(true); setError('');
    try { const value = await invoke<UpdateStatus | null>(command); if (value) setStatus(value); }
    catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }
  const phase = status?.phase ?? 'idle';
  const available = phase === 'available' || phase === 'ready';
  const working = phase === 'checking' || phase === 'downloading' || phase === 'installing';
  const label = phase === 'ready' ? tr('updates.ready') : phase === 'available' ? tr('updates.available') : phase === 'downloading' ? tr('updates.downloading') : tr('updates.title');
  const dismiss = () => { setOpen(false); button.current?.focus(); };
  return <>
    <button ref={button} type="button" className={`button secondary small update-indicator${available ? ' update-available' : ''}`} aria-label={tr('updates.title')} aria-haspopup="dialog" aria-expanded={open} title={label} onClick={() => setOpen(true)}>
      {working ? <LoaderCircle size={14} className="spin"/> : <Download size={14}/>}{label}{available && <span className="update-dot"/>}
    </button>
    {open && createPortal(<div className="modal-backdrop update-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) dismiss(); }}>
      <section ref={dialog} className="modal update-dialog" role="dialog" aria-modal="true" aria-label={tr('updates.title')}>
        <div className="modal-heading"><h2>{tr('updates.title')}</h2><button ref={close} type="button" className="icon-button" aria-label={tr('updates.close')} onClick={dismiss}><X size={18}/></button></div>
        <dl className="update-versions"><dt>{tr('updates.installed')}</dt><dd>{status?.current_release ?? '—'}</dd>{status?.available_release && <><dt>{tr('updates.new')}</dt><dd>{status.available_release}</dd></>}</dl>
        <p role="status">{phase === 'current' ? tr('updates.current') : phase === 'checking' ? tr('updates.checking') : phase === 'unsupported' ? tr('updates.windows_only') : status?.message || (available ? tr('updates.found') : tr('updates.hint'))}</p>
        {status?.notes && <p className="update-notes">{status.notes}</p>}
        {!!status?.total && <p className="muted">{tr('updates.files', { count: status.changed_files })} · {size(status.total)}</p>}
        {phase === 'downloading' && <div className="update-progress"><progress aria-label={tr('updates.downloading')} max={Math.max(1, status?.total ?? 1)} value={status?.downloaded ?? 0}/><span>{size(status?.downloaded ?? 0)} / {size(status?.total ?? 0)}</span></div>}
        {phase === 'ready' && <p className="muted">{tr('updates.restart_hint')}{agentBusy && ` ${tr('updates.agent_busy')}`}</p>}
        {error && <p role="alert" className="text-error">{error}</p>}
        <div className="modal-actions update-actions">
          <button type="button" className="button secondary" disabled={busy || working || phase === 'unsupported'} onClick={() => { void run('updates_check'); }}><RefreshCw size={14}/>{tr('updates.check')}</button>
          {(phase === 'available' || (phase === 'error' && status?.available_release)) && <button type="button" className="button" disabled={busy} onClick={() => { void run('updates_download'); }}><Download size={14}/>{tr('updates.download')}</button>}
          {phase === 'ready' && <button type="button" className="button" disabled={busy || agentBusy} onClick={() => { void run('updates_install'); }}>{tr('updates.install')}</button>}
        </div>
        <small className="muted update-endpoint">{status?.endpoint ?? 'https://pomoclider.pl/questor/'}</small>
      </section>
    </div>, document.body)}
  </>;
}
