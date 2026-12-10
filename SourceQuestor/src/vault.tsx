import { useEffect, useRef, useState, type FormEvent } from 'react';
import { KeyRound, Pencil, Plus, Trash2 } from 'lucide-react';
import { api } from './api';
import { currentLocale, tr } from './i18n';
import type { Credential } from './types';

const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
type Form = { id?: string; name: string; kind: 'login' | 'token'; origin: string; username: string; secret: string };
const empty: Form = { name: '', kind: 'login', origin: '', username: '', secret: '' };

/**
 * Sejf poświadczeń (Ustawienia): login i hasło albo token przypisane do jednej strony. Wartości trafiają tylko do szyfrowanego magazynu i nigdy nie wracają do
 * interfejsu ani do modelu; agent używa ich przez odwołania {{secret:nazwa}} wyłącznie na przypisanej domenie.
 */
export function VaultSettings() {
  const [items, setItems] = useState<Credential[]>([]);
  const [form, setForm] = useState<Form | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<{ message: string; error?: boolean } | null>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  useEffect(() => { void api.vaultList().then(setItems).catch(error => setFeedback({ message: errorText(error), error: true })); }, []);
  useEffect(() => { if (form) nameRef.current?.focus(); }, [form?.id, form === null]);
  async function save(event: FormEvent) {
    event.preventDefault();
    if (!form || busy) return;
    setBusy(true); setFeedback(null);
    try {
      setItems(await api.vaultSave(form.id ?? null, form.name, form.kind, form.origin, form.kind === 'login' ? form.username : '', form.secret));
      setForm(null);
      setFeedback({ message: tr('vault.zapisano') });
    } catch (error) { setFeedback({ message: errorText(error), error: true }); } finally { setBusy(false); }
  }
  async function remove(id: string) {
    setBusy(true); setFeedback(null);
    try { setItems(await api.vaultDelete(id)); setConfirming(null); setFeedback({ message: tr('vault.usunieto') }); }
    catch (error) { setFeedback({ message: errorText(error), error: true }); } finally { setBusy(false); }
  }
  const when = (value: string | null) => value ? new Date(value).toLocaleString(currentLocale(), { dateStyle: 'short', timeStyle: 'short' }) : tr('vault.nie_uzywano');
  return <section className="settings-section vault-settings">
    <div className="section-heading"><h2><KeyRound size={16}/> {tr('vault.sejf_poswiadczen')}</h2>
      {!form && <button type="button" className="button primary small" onClick={() => { setForm({ ...empty }); setFeedback(null); }}><Plus size={14}/>{tr('vault.dodaj')}</button>}</div>
    <p className="muted">{tr('vault.opis')}</p>
    {feedback && <p className={`feedback ${feedback.error ? 'error' : 'success'}`} role={feedback.error ? 'alert' : 'status'}>{feedback.message}</p>}
    {!form && <ul className="integration-list">{items.map(item => <li key={item.id}>
      <div><strong>{item.name}</strong> <span className="memory-badge">{item.kind === 'login' ? tr('vault.rodzaj_login') : tr('vault.rodzaj_token')}</span>
        <small>{item.origin}{item.kind === 'login' ? ` · ${item.username}` : ''} · {tr('vault.ostatnio_uzyto', { date: when(item.last_used_at) })}</small></div>
      <div className="vault-actions">
        <button type="button" className="icon-button" aria-label={tr('vault.edytuj', { name: item.name })} disabled={busy} onClick={() => { setForm({ id: item.id, name: item.name, kind: item.kind, origin: item.origin, username: item.username, secret: '' }); setFeedback(null); }}><Pencil size={15}/></button>
        {confirming === item.id
          ? <button type="button" className="button danger small" disabled={busy} onClick={() => { void remove(item.id); }}>{tr('vault.potwierdz_usuniecie')}</button>
          : <button type="button" className="icon-button" aria-label={tr('vault.usun', { name: item.name })} disabled={busy} onClick={() => setConfirming(item.id)}><Trash2 size={15}/></button>}
      </div>
    </li>)}{!items.length && <li className="muted">{tr('vault.pusto')}</li>}</ul>}
    {form && <form className="vault-editor" onSubmit={event => { void save(event); }}>
      <h3>{form.id ? tr('vault.edycja') : tr('vault.nowe')}</h3>
      <label className="field"><span>{tr('vault.nazwa')}</span><input ref={nameRef} required maxLength={40} pattern="[a-zA-Z0-9][a-zA-Z0-9_\-]*" placeholder="grafana-admin" value={form.name} onChange={event => setForm({ ...form, name: event.target.value })}/><small className="muted">{tr('vault.nazwa_podpowiedz')}</small></label>
      <label className="field"><span>{tr('vault.rodzaj')}</span><select value={form.kind} onChange={event => setForm({ ...form, kind: event.target.value as Form['kind'] })}>
        <option value="login">{tr('vault.rodzaj_login')}</option><option value="token">{tr('vault.rodzaj_token')}</option></select></label>
      <label className="field"><span>{tr('vault.adres')}</span><input required maxLength={300} placeholder="https://grafana.example" value={form.origin} onChange={event => setForm({ ...form, origin: event.target.value })}/><small className="muted">{tr('vault.adres_podpowiedz')}</small></label>
      {form.kind === 'login' && <label className="field"><span>{tr('vault.login')}</span><input required maxLength={120} autoComplete="off" value={form.username} onChange={event => setForm({ ...form, username: event.target.value })}/></label>}
      <label className="field"><span>{form.kind === 'login' ? tr('vault.haslo') : tr('vault.token')}</span><input type="password" autoComplete="new-password" required={!form.id} maxLength={4000} placeholder={form.id ? tr('vault.zostaw_puste') : ''} value={form.secret} onChange={event => setForm({ ...form, secret: event.target.value })}/></label>
      <p className="muted">{tr('vault.ukryte_info')}</p>
      <div className="modal-actions"><button type="button" className="button secondary" disabled={busy} onClick={() => setForm(null)}>{tr('vault.anuluj')}</button><button className="button primary" disabled={busy}>{tr('vault.zapisz')}</button></div>
    </form>}
  </section>;
}
