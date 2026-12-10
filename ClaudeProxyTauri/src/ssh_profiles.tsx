import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import { Pencil, Plus, Terminal, Trash2, X } from 'lucide-react';
import { api } from './api';
import type { SshProfile } from './types';
import { tr } from './i18n';

const emptyProfile: SshProfile = {
  id: null, name: '', group: '', target: '', password: false, username: '', port: null, host_key: '', identity_file: '',
};

export function groupSshProfiles(profiles: SshProfile[]) {
  const groups = new Map<string, { name: string; profiles: SshProfile[] }>();
  for (const profile of profiles) {
    const key = profile.group.toLocaleLowerCase('pl');
    const group = groups.get(key);
    if (group) group.profiles.push(profile);
    else groups.set(key, { name: profile.group, profiles: [profile] });
  }
  return [...groups.values()];
}

export function SshProfilesSettings() {
  const [profiles, setProfiles] = useState<SshProfile[]>([]);
  const [form, setForm] = useState<SshProfile>(emptyProfile);
  const [original, setOriginal] = useState<SshProfile | null>(null);
  const [credential, setCredential] = useState('');
  const [clearPassword, setClearPassword] = useState(false);
  const [keyMode, setKeyMode] = useState(false);
  const [busy, setBusy] = useState(true);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<{ message: string; error?: boolean } | null>(null);
  const groups = groupSshProfiles(profiles);
  const editing = !!form.id;
  const bindingChanged = !!original && (original.target.trim() !== form.target.trim() || original.username.trim() !== form.username.trim() || original.port !== form.port || original.host_key.trim() !== form.host_key.trim() || (original.identity_file ?? '') !== (form.identity_file ?? ''));
  const mode: 'auto' | 'password' | 'key' = form.password ? 'password' : (keyMode || !!form.identity_file) ? 'key' : 'auto';
  const modalRef = useRef<HTMLElement>(null);
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!editing) return;
    const previous = document.activeElement as HTMLElement | null;
    nameRef.current?.focus({ preventScroll: true });
    return () => { if (previous?.isConnected) previous.focus({ preventScroll: true }); };
  }, [editing]);

  async function pickIdentity() {
    try {
      const path = await api.pickSshIdentityFile(form.identity_file || null);
      if (path) setForm(current => ({ ...current, identity_file: path }));
    } catch (error) { setFeedback({ message: error instanceof Error ? error.message : String(error), error: true }); }
  }
  function closeEditor() { if (!busy) { setKeyMode(false); setForm(emptyProfile); setOriginal(null); setCredential(''); setClearPassword(false); setFeedback(null); } }
  function editorKeys(event: KeyboardEvent<HTMLElement>) {
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); closeEditor(); return; }
    if (event.key !== 'Tab') return;
    const controls = Array.from(modalRef.current?.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled])') ?? []).filter(element => element.getClientRects().length > 0);
    if (!controls.length) { event.preventDefault(); modalRef.current?.focus(); return; }
    if (event.shiftKey && (document.activeElement === controls[0] || document.activeElement === modalRef.current)) { event.preventDefault(); controls.at(-1)?.focus(); }
    else if (!event.shiftKey && (document.activeElement === controls.at(-1) || document.activeElement === modalRef.current)) { event.preventDefault(); controls[0].focus(); }
  }

  useEffect(() => {
    let current = true;
    void api.listSshProfiles().then(rows => { if (current) setProfiles(rows); })
      .catch(error => { if (current) setFeedback({ message: String(error), error: true }); })
      .finally(() => { if (current) setBusy(false); });
    return () => { current = false; };
  }, []);

  async function change(work: () => Promise<SshProfile[]>, message: string) {
    setBusy(true);
    setFeedback(null);
    try {
      setProfiles(await work());
      setFeedback({ message });
      return true;
    } catch (error) {
      setFeedback({ message: String(error), error: true });
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (await change(() => api.saveSshProfile(form, credential, clearPassword), tr('ssh_profiles.profil_ssh_zapisany'))) {
      setKeyMode(false); setForm({ ...emptyProfile, group: form.group.trim() }); setOriginal(null); setCredential(''); setClearPassword(false);
    }
  }

  async function remove(id: string) {
    if (await change(() => api.removeSshProfile(id), tr('ssh_profiles.profil_ssh_usuniety'))) {
      setDeleting(null);
      if (form.id === id) setForm(emptyProfile);
    }
  }

  return <section className="settings-section">
    <div className="settings-section-title"><Terminal size={18}/><div>
      <h2>{tr('ssh_profiles.profile_sesji_ssh')}</h2>
      <p>{tr('ssh_profiles.profile_beda_dostepne_na_liscie')}</p>
    </div></div>
    {groups.map(group => <div className="ssh-profile-group" key={group.name}>
      <h3>{group.name}</h3>
      <ul className="integration-list">{group.profiles.map(profile => <li key={profile.id}>
        <div><strong>{profile.name}</strong><small>{profile.username ? profile.username + '@' : ''}{profile.target}{profile.identity_file ? tr('ssh_profiles.klucz') : ''}{profile.port ? tr('ssh_profiles.port') + profile.port : ''}</small></div>
        <div className="ssh-profile-actions">
          {deleting === profile.id ? <>
            <button type="button" className="button secondary small" onClick={() => setDeleting(null)}>{tr('ssh_profiles.anuluj')}</button>
            <button type="button" className="button danger small" autoFocus disabled={busy} onClick={() => { void remove(profile.id!); }}>{tr('ssh_profiles.usun_profil')}</button>
          </> : <>
            <button type="button" className="button secondary small" disabled={busy} onClick={() => { setFeedback(null); setDeleting(null); setKeyMode(!!profile.identity_file); setForm({ ...profile }); setOriginal({ ...profile }); setCredential(''); setClearPassword(false); }} aria-label={tr('ssh_profiles.edytuj_profil') + profile.name}><Pencil size={14}/>{tr('ssh_profiles.edytuj')}</button>
            <button type="button" className="button secondary small" disabled={busy} onClick={() => setDeleting(profile.id)} aria-label={tr('ssh_profiles.usun_profil_2') + profile.name}><Trash2 size={14}/></button>
          </>}
        </div>
      </li>)}</ul>
    </div>)}
    {editing ? <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) closeEditor(); }}><section ref={modalRef} className="modal ssh-profile-editor-modal" role="dialog" aria-modal="true" aria-labelledby="ssh-profile-editor-title" tabIndex={-1} onKeyDown={editorKeys}>
      <div className="section-heading"><h2 id="ssh-profile-editor-title">{tr('ssh_profiles.edycja_profilu_ssh')}</h2><button type="button" className="icon-button" aria-label={tr('ssh_profiles.zamknij_edycje_profilu_ssh')} disabled={busy} onClick={closeEditor}><X size={18}/></button></div>
      <p className="muted modal-description">{tr('ssh_profiles.zmien_parametry_zapisanego_profilu_zapis')}</p>
      {feedback?.error && <div className="feedback error" role="alert">{feedback.message}</div>}
      <form className="ssh-profile-editor" onSubmit={event => { void save(event); }}>
      <div className="form-row">
        <label className="field"><span>{tr('ssh_profiles.nazwa_profilu_ssh')}</span><input ref={nameRef} required maxLength={80} value={form.name}
          onChange={event => setForm({ ...form, name: event.target.value })}/></label>
        <label className="field"><span>{tr('ssh_profiles.grupa')}</span><input required maxLength={80} list="ssh-profile-groups" value={form.group}
          onChange={event => setForm({ ...form, group: event.target.value })} placeholder={tr('ssh_profiles.np_linux')}/>
          <small>{tr('ssh_profiles.wybierz_grupe_lub_wpisz_nazwe')}</small>
        </label>
        <datalist id="ssh-profile-groups">{groups.map(group => <option key={group.name} value={group.name}/>)}</datalist>
      </div>
      <div className="form-row">
        <label className="field"><span>{form.password ? tr('ssh_profiles.host_lub_alias_ssh') : tr('ssh_profiles.alias_ssh_lub_uzytkownik_host')}</span>
          <input required maxLength={253} value={form.target} onChange={event => setForm({ ...form, target: event.target.value })}/></label>
        <label className="field narrow"><span>{tr('ssh_profiles.port_ssh')}</span><input type="number" min={1} max={65535} value={form.port ?? ''}
          placeholder="z OpenSSH" onChange={event => setForm({ ...form, port: event.target.value ? Number(event.target.value) : null })}/></label>
      </div>
      <div className="form-row">
        <label className="field"><span>{tr('ssh_profiles.logowanie')}</span><select value={mode}
          onChange={event => { const next = event.target.value; setKeyMode(next === 'key'); setForm({ ...form, password: next === 'password', identity_file: next === 'key' ? form.identity_file ?? '' : '' }); if (next !== 'password') { setCredential(''); setClearPassword(!!original?.password_present); } }}>
          <option value="auto">{tr('ssh_profiles.konfiguracja_openssh')}</option><option value="password">{tr('ssh_profiles.uzytkownik_i_haslo')}</option><option value="key">{tr('ssh_profiles.klucz_prywatny_plik')}</option>
        </select></label>
        
      </div>
      <div className="ssh-profile-credentials"><h3>{mode === 'key' ? tr('ssh_profiles.uzytkownik_i_klucz_prywatny') : tr('ssh_profiles.uzytkownik_i_haslo')}</h3><div className="form-row">
        <label className="field"><span>{mode === 'key' ? tr('ssh_profiles.uzytkownik_ssh_opcjonalnie') : tr('ssh_profiles.uzytkownik_ssh')}</span><input required={form.password} maxLength={80} autoComplete="username" value={form.username} onChange={event => setForm({ ...form, username: event.target.value, password: credential ? true : form.password })}/></label>
        {mode === 'key' ? <label className="field"><span>{tr('ssh_profiles.sciezka_do_klucza_prywatnego')}</span><span className="ssh-identity-input"><input required maxLength={1024} value={form.identity_file ?? ''} placeholder={tr('ssh_profiles.c_users_nazwa_ssh_id')} onChange={event => setForm({ ...form, identity_file: event.target.value })}/><button type="button" className="button secondary small" disabled={busy} onClick={() => { void pickIdentity(); }}>{tr('ssh_profiles.wybierz_plik')}</button></span></label> : <label className="field"><span>{tr('ssh_profiles.haslo_ssh')} {original?.password_present && <span className="inline-success">{tr('ssh_profiles.zapisane')}</span>}</span><input type="password" autoComplete="new-password" maxLength={1000} disabled={clearPassword} value={credential} onChange={event => { setCredential(event.target.value); if (event.target.value) setForm({ ...form, password: true }); }} placeholder={original?.password_present ? tr('ssh_profiles.pozostaw_puste_aby_zachowac') : tr('ssh_profiles.opcjonalne_zapisz_do_automatycznego_logowania')}/></label>}
      </div>{mode === 'key' ? <p className="muted">{tr('ssh_profiles.wskaz_plik_klucza_prywatnego_nie')} <code>ssh -i</code>{tr('ssh_profiles.haslo_do_klucza_openssh_zapyta')}</p> : <p className="muted">{tr('ssh_profiles.login_i_haslo_wybieraja_logowanie')}</p>}
      {original?.password_present && <label className="integration-check"><input type="checkbox" checked={clearPassword} onChange={event => setClearPassword(event.target.checked)}/>{tr('ssh_profiles.usun_zapisane_haslo_przy_zapisie')}</label>}
      {original?.password_present && bindingChanged && !credential && !clearPassword && <p className="text-warning">{tr('ssh_profiles.zmiana_hosta_loginu_portu_lub')}</p>}</div>
      <label className="field"><span>{tr('ssh_profiles.zweryfikowany_publiczny_klucz_hosta_opcjonalnie')}</span><input value={form.host_key}
        maxLength={8250} placeholder="ssh-ed25519 AAAA…" onChange={event => setForm({ ...form, host_key: event.target.value })}/></label>
      <div className={editing ? "modal-actions" : "ssh-profile-actions"}>
        <button className="button primary small" disabled={busy}>{editing ? <Pencil size={14}/> : <Plus size={14}/>} {editing ? tr('ssh_profiles.zapisz_zmiany') : tr('ssh_profiles.dodaj_profil_ssh')}</button>
        {form.id && <button type="button" className="button secondary small" disabled={busy} onClick={closeEditor}>{tr('ssh_profiles.anuluj')}</button>}
      </div>
    </form>
    </section></div> : <form className="ssh-profile-editor" onSubmit={event => { void save(event); }}>
      <div className="form-row">
        <label className="field"><span>{tr('ssh_profiles.nazwa_profilu_ssh')}</span><input ref={nameRef} required maxLength={80} value={form.name}
          onChange={event => setForm({ ...form, name: event.target.value })}/></label>
        <label className="field"><span>{tr('ssh_profiles.grupa')}</span><input required maxLength={80} list="ssh-profile-groups" value={form.group}
          onChange={event => setForm({ ...form, group: event.target.value })} placeholder={tr('ssh_profiles.np_linux')}/>
          <small>{tr('ssh_profiles.wybierz_grupe_lub_wpisz_nazwe')}</small>
        </label>
        <datalist id="ssh-profile-groups">{groups.map(group => <option key={group.name} value={group.name}/>)}</datalist>
      </div>
      <div className="form-row">
        <label className="field"><span>{form.password ? tr('ssh_profiles.host_lub_alias_ssh') : tr('ssh_profiles.alias_ssh_lub_uzytkownik_host')}</span>
          <input required maxLength={253} value={form.target} onChange={event => setForm({ ...form, target: event.target.value })}/></label>
        <label className="field narrow"><span>{tr('ssh_profiles.port_ssh')}</span><input type="number" min={1} max={65535} value={form.port ?? ''}
          placeholder="z OpenSSH" onChange={event => setForm({ ...form, port: event.target.value ? Number(event.target.value) : null })}/></label>
      </div>
      <div className="form-row">
        <label className="field"><span>{tr('ssh_profiles.logowanie')}</span><select value={mode}
          onChange={event => { const next = event.target.value; setKeyMode(next === 'key'); setForm({ ...form, password: next === 'password', identity_file: next === 'key' ? form.identity_file ?? '' : '' }); if (next !== 'password') { setCredential(''); setClearPassword(!!original?.password_present); } }}>
          <option value="auto">{tr('ssh_profiles.konfiguracja_openssh')}</option><option value="password">{tr('ssh_profiles.uzytkownik_i_haslo')}</option><option value="key">{tr('ssh_profiles.klucz_prywatny_plik')}</option>
        </select></label>
        
      </div>
      <div className="ssh-profile-credentials"><h3>{mode === 'key' ? tr('ssh_profiles.uzytkownik_i_klucz_prywatny') : tr('ssh_profiles.uzytkownik_i_haslo')}</h3><div className="form-row">
        <label className="field"><span>{mode === 'key' ? tr('ssh_profiles.uzytkownik_ssh_opcjonalnie') : tr('ssh_profiles.uzytkownik_ssh')}</span><input required={form.password} maxLength={80} autoComplete="username" value={form.username} onChange={event => setForm({ ...form, username: event.target.value, password: credential ? true : form.password })}/></label>
        {mode === 'key' ? <label className="field"><span>{tr('ssh_profiles.sciezka_do_klucza_prywatnego')}</span><span className="ssh-identity-input"><input required maxLength={1024} value={form.identity_file ?? ''} placeholder={tr('ssh_profiles.c_users_nazwa_ssh_id')} onChange={event => setForm({ ...form, identity_file: event.target.value })}/><button type="button" className="button secondary small" disabled={busy} onClick={() => { void pickIdentity(); }}>{tr('ssh_profiles.wybierz_plik')}</button></span></label> : <label className="field"><span>{tr('ssh_profiles.haslo_ssh')} {original?.password_present && <span className="inline-success">{tr('ssh_profiles.zapisane')}</span>}</span><input type="password" autoComplete="new-password" maxLength={1000} disabled={clearPassword} value={credential} onChange={event => { setCredential(event.target.value); if (event.target.value) setForm({ ...form, password: true }); }} placeholder={original?.password_present ? tr('ssh_profiles.pozostaw_puste_aby_zachowac') : tr('ssh_profiles.opcjonalne_zapisz_do_automatycznego_logowania')}/></label>}
      </div>{mode === 'key' ? <p className="muted">{tr('ssh_profiles.wskaz_plik_klucza_prywatnego_nie')} <code>ssh -i</code>{tr('ssh_profiles.haslo_do_klucza_openssh_zapyta')}</p> : <p className="muted">{tr('ssh_profiles.login_i_haslo_wybieraja_logowanie')}</p>}
      {original?.password_present && <label className="integration-check"><input type="checkbox" checked={clearPassword} onChange={event => setClearPassword(event.target.checked)}/>{tr('ssh_profiles.usun_zapisane_haslo_przy_zapisie')}</label>}
      {original?.password_present && bindingChanged && !credential && !clearPassword && <p className="text-warning">{tr('ssh_profiles.zmiana_hosta_loginu_portu_lub')}</p>}</div>
      <label className="field"><span>{tr('ssh_profiles.zweryfikowany_publiczny_klucz_hosta_opcjonalnie')}</span><input value={form.host_key}
        maxLength={8250} placeholder="ssh-ed25519 AAAA…" onChange={event => setForm({ ...form, host_key: event.target.value })}/></label>
      <div className={editing ? "modal-actions" : "ssh-profile-actions"}>
        <button className="button primary small" disabled={busy}>{editing ? <Pencil size={14}/> : <Plus size={14}/>} {editing ? tr('ssh_profiles.zapisz_zmiany') : tr('ssh_profiles.dodaj_profil_ssh')}</button>
        {form.id && <button type="button" className="button secondary small" disabled={busy} onClick={closeEditor}>{tr('ssh_profiles.anuluj')}</button>}
      </div>
    </form>}

    {!editing && feedback && <p className={'feedback ' + (feedback.error ? 'error' : 'success')} role="status">{feedback.message}</p>}
  </section>;
}
