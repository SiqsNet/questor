import { useEffect, useState } from 'react';
import { Archive, Download, KeyRound, LoaderCircle, Power, RotateCcw, Trash2, Upload } from 'lucide-react';
import { backupApi, type BackupOverview, type SshCopyResult, type SshKeys } from './backup_api';
import { currentLocale } from './i18n';
import { tr } from './i18n';

type Feedback = { message: string; error?: boolean } | null;
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
const size = (bytes: number) => bytes >= 1048576 ? `${(bytes / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
const date = (value: string) => value ? new Date(value).toLocaleString(currentLocale(), { dateStyle: 'short', timeStyle: 'medium' }) : '';
function Message({ feedback }: { feedback: Feedback }) {
  return feedback ? <p className={'feedback ' + (feedback.error ? 'error' : 'success')} role="status">{feedback.message}</p> : null;
}
function copySummary(result: SshCopyResult, verb: string) {
  const parts = [`${verb}: ${result.copied.length}`];
  if (result.skipped.length) parts.push(tr('backup.pominieto', { value: result.skipped.map(item => `${item.name} (${item.reason})`).join('; ') }));
  if (result.warnings.length) parts.push(`uwagi: ${result.warnings.join('; ')}`);
  return { message: parts.join('. ') + '.', error: result.copied.length === 0 && result.skipped.length > 0 };
}

export function BackupSettings() {
  const [overview, setOverview] = useState<BackupOverview | null>(null);
  const [busy, setBusy] = useState<string | null>('load');
  const [confirm, setConfirm] = useState<{ name: string; action: 'restore' | 'delete' } | null>(null);
  const [feedback, setFeedback] = useState<Feedback>(null);

  async function run<T>(key: string, work: () => Promise<T>, done: (value: T) => Feedback) {
    setBusy(key); setFeedback(null);
    try { setFeedback(done(await work())); }
    catch (error) { setFeedback({ message: errorText(error), error: true }); }
    finally { setBusy(null); setConfirm(null); }
  }
  useEffect(() => { void run('load', backupApi.list, value => { setOverview(value); return null; }); }, []);
  const apply = (message: string) => (value: BackupOverview) => { setOverview(value); return { message }; };

  return <section className="settings-section">
    <div className="settings-section-title"><Archive size={18}/><div>
      <h2>{tr('backup.kopie_i_eksport_bazy')}</h2>
      <p>{tr('backup.kopia_obejmuje_rozmowy_ustawienia_profile')}</p>
    </div></div>
    <div className="test-buttons">
      <button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void run('create', backupApi.create, apply(tr('backup.utworzono_kopie_bazy'))); }}>{busy === 'create' ? <LoaderCircle size={14} className="spin"/> : <Archive size={14}/>}{tr('backup.utworz_kopie')}</button>
      <button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void run('export', backupApi.exportDatabase, path => path ? { message: tr('backup.wyeksportowano_baze', { path }) } : null); }}>{busy === 'export' ? <LoaderCircle size={14} className="spin"/> : <Download size={14}/>}{tr('backup.eksportuj_baze')}</button>
      <button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void run('import', backupApi.importDatabase, value => { if (!value) return null; setOverview(value); return { message: tr('backup.plik_bazy_jest_sprawdzony_zostanie') }; }); }}>{busy === 'import' ? <LoaderCircle size={14} className="spin"/> : <Upload size={14}/>}{tr('backup.importuj_baze')}</button>
    </div>
    {overview?.pending_restore && <div className="feedback error" role="alert"><div>
      <p><strong>{tr('backup.przywracanie_czeka_na_ponowne_uruchomienie')}</strong> {tr('backup.biezaca_baza_trafi_do_folderu')}</p>
      <div className="test-buttons">
        <button type="button" className="button primary small" disabled={!!busy} onClick={() => { void run('close', backupApi.closeApp, () => null); }}><Power size={14}/>{tr('backup.zamknij_aplikacje_teraz')}</button>
        <button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void run('cancel', backupApi.cancelRestore, apply(tr('backup.anulowano_przywracanie'))); }}>{tr('backup.anuluj_przywracanie')}</button>
      </div>
      <small>{tr('backup.po_zamknieciu_uruchom_aplikacje_ponownie')}</small>
    </div></div>}
    <Message feedback={feedback}/>
    {overview && (overview.backups.length ? <ul className="integration-list">{overview.backups.map(backup => <li key={backup.name}>
      <div><strong>{date(backup.created_at)}</strong><small>{backup.name} · {size(backup.size)}</small></div>
      <div className="ssh-profile-actions">
        {confirm?.name === backup.name ? <>
          <button type="button" className="button secondary small" onClick={() => setConfirm(null)}>{tr('backup.anuluj')}</button>
          {confirm.action === 'restore'
            ? <button type="button" className="button primary small" autoFocus disabled={!!busy} onClick={() => { void run('restore', () => backupApi.restore(backup.name), apply(tr('backup.kopia_zostanie_przywrocona_po_ponownym'))); }}>{tr('backup.potwierdz_przywrocenie')}</button>
            : <button type="button" className="button danger small" autoFocus disabled={!!busy} onClick={() => { void run('delete', () => backupApi.remove(backup.name), apply(tr('backup.usunieto_kopie'))); }}>{tr('backup.usun_kopie')}</button>}
        </> : <>
          <button type="button" className="button secondary small" disabled={!!busy} onClick={() => setConfirm({ name: backup.name, action: 'restore' })}><RotateCcw size={14}/>{tr('backup.przywroc')}</button>
          <button type="button" className="button secondary small" disabled={!!busy} aria-label={tr('backup.usun_kopie_2') + backup.name} onClick={() => setConfirm({ name: backup.name, action: 'delete' })}><Trash2 size={14}/></button>
        </>}
      </div>
    </li>)}</ul> : <p className="muted">{tr('backup.brak_kopii_pierwsza_utworzysz_przyciskiem')}</p>)}
    {overview && <small className="muted">{tr('backup.folder_kopii')} <code>{overview.dir}</code></small>}
  </section>;
}

export function SshFilesSettings({ changed }: { changed: () => void }) {
  const [keys, setKeys] = useState<SshKeys | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [busy, setBusy] = useState<string | null>('load');
  const [feedback, setFeedback] = useState<Feedback>(null);

  async function run<T>(key: string, work: () => Promise<T>, done: (value: T) => Feedback) {
    setBusy(key); setFeedback(null);
    try { setFeedback(done(await work())); }
    catch (error) { setFeedback({ message: errorText(error), error: true }); }
    finally { setBusy(null); }
  }
  useEffect(() => { void run('load', backupApi.sshKeys, value => { setKeys(value); return null; }); }, []);
  const privateSelected = !!keys?.keys.some(key => key.kind === 'private' && selected.includes(key.name));
  const toggle = (name: string) => setSelected(current => current.includes(name) ? current.filter(item => item !== name) : [...current, name]);

  return <section className="settings-section">
    <div className="settings-section-title"><KeyRound size={18}/><div>
      <h2>{tr('backup.import_i_eksport_ssh')}</h2>
      <p>{tr('backup.przenos_profile_ssh_i_klucze')}</p>
    </div></div>
    <h3>{tr('backup.profile_ssh')}</h3>
    <p className="muted">{tr('backup.plik_json_bez_hasel_przy')}</p>
    <div className="test-buttons ssh-files-actions">
      <button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void run('profiles-export', backupApi.exportSshProfiles, path => path ? { message: tr('backup.wyeksportowano_profile', { path }) } : null); }}>{busy === 'profiles-export' ? <LoaderCircle size={14} className="spin"/> : <Download size={14}/>}{tr('backup.eksportuj_profile')}</button>
      <button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void run('profiles-import', backupApi.importSshProfiles, result => { if (!result) return null; if (result.imported) changed(); return { message: tr('backup.dodano_profili_pominieto_istniejacych', { imported: result.imported, skipped: result.skipped, value: result.errors.length ? ' ' + tr('backup.errors', { list: result.errors.join('; ') }) : '' }), error: !result.imported && result.errors.length > 0 }; }); }}>{busy === 'profiles-import' ? <LoaderCircle size={14} className="spin"/> : <Upload size={14}/>}{tr('backup.importuj_profile')}</button>
    </div>
    <h3>{tr('backup.klucze_openssh')}</h3>
    <p className="muted">{tr('backup.klucze_z_folderu')} <code>{keys?.dir ?? '.ssh'}</code>.</p>
    {keys && (keys.keys.length ? <ul className="integration-list">{keys.keys.map(key => <li key={key.name}>
      <label className="integration-check"><input type="checkbox" checked={selected.includes(key.name)} onChange={() => toggle(key.name)}/><span><strong>{key.name}</strong> <small>{key.kind === 'private' ? tr('backup.klucz_prywatny') : tr('backup.klucz_publiczny')} · {size(key.size)}</small></span></label>
    </li>)}</ul> : <p className="muted">{tr('backup.nie_znaleziono_kluczy_w_folderze')}</p>)}
    {privateSelected && <p className="text-warning">{tr('backup.zaznaczono_klucz_prywatny_wyeksportowany_plik')}</p>}
    <div className="test-buttons ssh-files-actions">
      <button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void run('keys-import', backupApi.importSshKeys, value => { if (!value) return null; setKeys(value); return copySummary(value.result, tr('backup.skopiowano_do_ssh')); }); }}>{busy === 'keys-import' ? <LoaderCircle size={14} className="spin"/> : <Upload size={14}/>}{tr('backup.importuj_klucze_do_ssh')}</button>
      <button type="button" className="button secondary small" disabled={!!busy || !selected.length} onClick={() => { void run('keys-export', () => backupApi.exportSshKeys(selected), result => result ? copySummary(result, tr('backup.wyeksportowano')) : null); }}>{busy === 'keys-export' ? <LoaderCircle size={14} className="spin"/> : <Download size={14}/>}{tr('backup.eksportuj_zaznaczone')}{selected.length})…</button>
    </div>
    <Message feedback={feedback}/>
  </section>;
}
