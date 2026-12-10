import { useState, type FormEvent } from 'react';
import { Globe, Plus, X } from 'lucide-react';
import { api } from './api';
import type { BrowserSnapshot } from './types';
import { tr } from './i18n';

export function BrowserPanel({ close, attach, hasAttachment, shared, share }: {
  close: () => void;
  attach: (snapshot: BrowserSnapshot) => void;
  hasAttachment: boolean;
  shared: boolean;
  share: () => Promise<void>;
}) {
  const [url, setUrl] = useState('');
  const [snapshot, setSnapshot] = useState<BrowserSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState('');

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setFeedback('');
    try { await action(); }
    catch (error) { setFeedback(String(error)); }
    finally { setBusy(false); }
  }

  async function open(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setSnapshot(null);
    await run(async () => { await api.browserOpen(url.trim()); setFeedback(tr('browser_panel.okno_edge_zostalo_otwarte')); });
  }

  return <section className="integration-toolbox" aria-label={tr('browser_panel.przegladarka')}>
    <div className="section-heading">
      <h2><Globe size={16}/> {tr('browser_panel.przegladarka')}</h2>
      <button type="button" className="icon-button" aria-label={tr('browser_panel.ukryj_panel_przegladarki')} onClick={close}><X size={16}/></button>
    </div>
    <p className="muted">{tr('browser_panel.otworz_strone_i_zaloguj_sie')}</p>
    <form className="browser-controls" onSubmit={event => { void open(event); }}>
      <label className="field"><span>{tr('browser_panel.adres_strony')}</span>
        <input type="url" required maxLength={4096} value={url} placeholder="https://…" onChange={event => setUrl(event.target.value)}/>
      </label>
      <button className="button primary small" disabled={busy}>{tr('browser_panel.otworz_w_edge')}</button>
      <button type="button" className="button secondary small" disabled={busy} onClick={() => { void run(share); }}>
        {shared ? tr('browser_panel.cofnij_udostepnienie') : tr('browser_panel.udostepnij_karte_agentowi')}
      </button>
      <button type="button" className="button secondary small" disabled={busy} onClick={() => { setSnapshot(null); void run(async () => { setSnapshot(await api.browserRead()); }); }}>{tr('browser_panel.odczytaj_karte')}</button>
      <button type="button" className="button secondary small" disabled={busy} onClick={() => { void run(async () => { await api.browserClose(); setSnapshot(null); setFeedback(tr('browser_panel.okno_edge_zostalo_zamkniete')); }); }}>{tr('browser_panel.zamknij_edge')}</button>
    </form>
    {shared && <p className="muted" role="status">{tr('browser_panel.karta_udostepniona_tej_rozmowie')}</p>}
    {feedback && <p role="status" className="muted">{feedback}</p>}
    {snapshot && <>
      <p className="muted">{snapshot.title} · {snapshot.url}{snapshot.truncated ? tr('browser_panel.fragment') : ''}</p>
      <label className="field"><span>{tr('browser_panel.tekst_do_analizy')}</span>
        <textarea rows={4} maxLength={10000} value={snapshot.text} onChange={event => setSnapshot({ ...snapshot, text: event.target.value })}/>
      </label>
      <button type="button" className="button primary small" disabled={hasAttachment || !snapshot.text.trim()}
        onClick={() => attach(snapshot)}><Plus size={14}/>{tr('browser_panel.dolacz_do_wiadomosci')}</button>
      {hasAttachment && <p className="muted">{tr('browser_panel.usun_biezacy_zalacznik_aby_dolaczyc')}</p>}
    </>}
  </section>;
}
