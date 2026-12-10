import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { listen } from '@tauri-apps/api/event';
import { Brain, Check, CircleAlert, Edit3, FolderOpen, LoaderCircle, Plus, Trash2, X } from 'lucide-react';
import { useFloatingWindow } from './floating';
import { api } from './api';
import { currentLocale, tr } from './i18n';
import type { MemoryEntry } from './types';

const KINDS = ['user', 'feedback', 'fact', 'reference'] as const;
const kindLabels: Record<string, string> = { get user() { return tr('memory.o_uzytkowniku'); }, get feedback() { return tr('memory.jak_pracowac'); }, get fact() { return tr('memory.fakt'); }, get reference() { return tr('memory.odnosnik'); } };
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
const folderName = (folder: string) => folder.split(/[\\/]/).filter(Boolean).pop() ?? folder;
const sameFolder = (a: string, b: string) => { const norm = (value: string) => value.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase(); return !!b.trim() && norm(a) === norm(b); };
const SUMMARY_MAX = 200, TITLE_MAX = 120, CONTENT_MAX = 4000;

/** Zliczanie szkiców do zatwierdzenia (kropka przy „Pamięć” w panelu bocznym). */
export function useMemoryDrafts(): number {
  const [drafts, setDrafts] = useState(0);
  useEffect(() => {
    let active = true;
    const load = () => { void api.memoryList().then(list => { if (active) setDrafts(list.filter(entry => entry.status === 'draft').length); }).catch(() => {}); };
    load();
    let off: (() => void) | undefined;
    void listen('memory_changed', load).then(fn => { off = fn; }).catch(() => {});
    return () => { active = false; off?.(); };
  }, []);
  return drafts;
}

/** Strona „Pamięć” (menu po lewej): cała pamięć, wszystkie zakresy. */
export function MemoryView({ fail, defaultFolder }: { fail: (message: string) => void; defaultFolder: string }) {
  return <div className="page memory-page">
    <div className="page-heading"><div><div className="eyebrow">{tr('memory.dlugoterminowa')}</div><h1>{tr('memory.pamiec')}</h1><p className="muted">{tr('memory.notatki_ktore_asystent_i_ty')}</p></div></div>
    <MemoryPanel fail={fail} defaultFolder={defaultFolder}/>
  </div>;
}

/** Pływające okno „Pamięć projektu” (jak „Zadania AI”): wpisy tego projektu i ogólne, z zatwierdzaniem szkiców, edycją i usuwaniem. */
export function ProjectMemoryWindow({ folder, close, fail }: { folder: string; close: () => void; fail: (message: string) => void }) {
  const panelRef = useRef<HTMLElement>(null);
  const floating = useFloatingWindow(panelRef);
  return <section ref={panelRef} className="task-runtime task-runtime-floating project-memory-window" aria-label={tr('memory.pamiec_projektu')} tabIndex={-1} style={floating.style}
    onKeyDown={event => { if (event.key === 'Escape' && !(event.target as HTMLElement).closest('input,textarea,select')) { event.stopPropagation(); close(); } }}>
    <div className="task-runtime-heading" {...floating.handle}><div><Brain size={18}/><h2>{tr('memory.pamiec_projektu')}</h2>{folder.trim() && <span className="sqlite-badge" title={folder}>{folderName(folder)}</span>}</div>
      <div><button type="button" className="icon-button" aria-label={tr('memory.zamknij')} onClick={close}><X size={18}/></button></div></div>
    <div className="task-runtime-body">
      <p className="muted task-runtime-description">{folder.trim() ? tr('memory.pamiec_projektu_opis') : tr('memory.pamiec_projektu_bez_folderu')}</p>
      <MemoryPanel fail={fail} defaultFolder={folder} folder={folder}/>
    </div>
  </section>;
}

/** Wspólna lista pamięci (strona i okno projektu). Z `folder` pokazuje wpisy tego projektu i ogólne, a nowy wpis domyślnie dotyczy projektu. */
export function MemoryPanel({ fail, defaultFolder, folder }: { fail: (message: string) => void; defaultFolder: string; folder?: string }) {
  const projectMode = folder !== undefined;
  const [entries, setEntries] = useState<MemoryEntry[]>([]);
  const [scope, setScope] = useState<'all' | 'global' | 'project'>('all');
  const [search, setSearch] = useState('');
  const [editing, setEditing] = useState<MemoryEntry | 'new' | null>(null);
  const [deleting, setDeleting] = useState<MemoryEntry | null>(null);
  const [busy, setBusy] = useState(false);
  const [localError, setLocalError] = useState('');

  const load = useCallback(async () => { try { setEntries(await api.memoryList()); } catch (error) { fail(errorText(error)); } }, [fail]);
  useEffect(() => {
    void load();
    let off: (() => void) | undefined;
    void listen('memory_changed', () => { void load(); }).then(fn => { off = fn; }).catch(() => {});
    return () => off?.();
  }, [load]);

  async function work(task: () => Promise<void>) {
    setBusy(true); setLocalError('');
    try { await task(); await load(); } catch (error) { const message = errorText(error); setLocalError(message); fail(message); } finally { setBusy(false); }
  }

  const relevant = useMemo(() => projectMode ? entries.filter(entry => entry.scope === 'global' || sameFolder(entry.folder, folder ?? '')) : entries, [entries, projectMode, folder]);
  const drafts = relevant.filter(entry => entry.status === 'draft');
  const active = useMemo(() => relevant.filter(entry => entry.status === 'active'
    && (scope === 'all' || entry.scope === scope)
    && `${entry.title} ${entry.summary} ${entry.content} ${entry.folder}`.toLocaleLowerCase(currentLocale()).includes(search.toLocaleLowerCase(currentLocale()))), [relevant, scope, search]);

  const card = (entry: MemoryEntry) => <article className={`memory-card${entry.status === 'draft' ? ' draft' : ''}`} key={entry.id}>
    <div className="memory-card-head">
      <strong>{entry.title}</strong>
      <span className={`memory-badge kind-${entry.kind}`}>{kindLabels[entry.kind] ?? entry.kind}</span>
      <span className="memory-badge" title={entry.folder || undefined}>{entry.scope === 'project' ? `${tr('memory.projekt')}: ${folderName(entry.folder)}` : tr('memory.ogolne')}</span>
      {entry.source === 'model' && <span className="memory-badge">{tr('memory.zapisal_asystent')}</span>}
    </div>
    {entry.summary && entry.summary !== entry.content && <p className="memory-summary">{entry.summary}</p>}
    <p className="memory-content">{entry.content}</p>
    <div className="memory-card-foot">
      <small className="muted">{tr('memory.zmieniono_uzyto', { date: new Date(entry.updated_at).toLocaleString(currentLocale(), { dateStyle: 'short', timeStyle: 'short' }), uses: entry.uses })}</small>
      <div>
        {entry.status === 'draft' && <button className="button primary small" disabled={busy} onClick={() => { void work(() => api.memorySetStatus(entry.id, 'active')); }}><Check size={13}/>{tr('memory.zatwierdz')}</button>}
        <button className="icon-button" aria-label={tr('memory.edytuj_wpis', { title: entry.title })} disabled={busy} onClick={() => setEditing(entry)}><Edit3 size={15}/></button>
        <button className="icon-button" aria-label={tr('memory.usun_wpis', { title: entry.title })} disabled={busy} onClick={() => setDeleting(entry)}><Trash2 size={15}/></button>
      </div>
    </div>
  </article>;

  return <div className="memory-panel">
    {localError && <div className="feedback error"><CircleAlert size={14}/>{localError}</div>}
    {drafts.length > 0 && <section className="memory-drafts"><h2>{tr('memory.szkice_do_zatwierdzenia', { count: drafts.length })}</h2><p className="muted">{tr('memory.szkice_opis')}</p>{drafts.map(card)}</section>}
    <div className="memory-toolbar">
      <div className="memory-tabs" role="tablist">{(['all', 'global', 'project'] as const).map(value => <button key={value} role="tab" aria-selected={scope === value} className={scope === value ? 'active' : ''} onClick={() => setScope(value)}>{value === 'all' ? (projectMode ? tr('memory.ten_projekt_i_ogolne') : tr('memory.wszystkie')) : value === 'global' ? tr('memory.ogolne') : (projectMode ? tr('memory.tylko_ten_projekt') : tr('memory.projekt'))}</button>)}</div>
      <button className="button primary small" disabled={busy} onClick={() => setEditing('new')}><Plus size={14}/>{tr('memory.nowy_wpis')}</button>
      <input className="memory-search" aria-label={tr('memory.szukaj_w_pamieci')} placeholder={tr('memory.szukaj_w_pamieci')} value={search} onChange={event => setSearch(event.target.value)}/>
    </div>
    <div className="memory-list">{active.map(card)}{!active.length && <div className="empty-small"><p>{entries.some(entry => entry.status === 'active') ? tr('memory.brak_wynikow') : tr('memory.pusto')}</p></div>}</div>
    {editing && <MemoryEditor entry={editing === 'new' ? null : editing} defaultFolder={defaultFolder} defaultScope={projectMode && defaultFolder.trim() ? 'project' : 'global'} close={() => setEditing(null)} saved={async () => { setEditing(null); await load(); }} fail={fail}/>}
    {deleting && <div className="modal-backdrop"><section className="modal" role="dialog" aria-modal="true" aria-label={tr('memory.usunac_wpis')} onKeyDown={event => { if (event.key === 'Escape' && !busy) setDeleting(null); }}>
      <div className="section-heading"><h2>{tr('memory.usunac_wpis')}</h2><button className="icon-button" aria-label={tr('memory.zamknij')} disabled={busy} onClick={() => setDeleting(null)}><X size={18}/></button></div>
      <p className="modal-description muted">{tr('memory.usunac_wpis_opis', { title: deleting.title })}</p>
      <div className="modal-actions"><button className="button secondary" disabled={busy} onClick={() => setDeleting(null)}>{tr('memory.anuluj')}</button>
        <button className="button danger" autoFocus disabled={busy} onClick={() => { void work(async () => { await api.memoryDelete(deleting.id); setDeleting(null); }); }}>{tr('memory.usun')}</button></div>
    </section></div>}
  </div>;
}

function MemoryEditor({ entry, defaultFolder, defaultScope, close, saved, fail }: { entry: MemoryEntry | null; defaultFolder: string; defaultScope: 'global' | 'project'; close: () => void; saved: () => Promise<void>; fail: (message: string) => void }) {
  const [scope, setScope] = useState<'global' | 'project'>(entry?.scope ?? defaultScope);
  const [folder, setFolder] = useState(entry?.folder ?? defaultFolder);
  const [kind, setKind] = useState(entry?.kind ?? 'fact');
  const [title, setTitle] = useState(entry?.title ?? '');
  const [summary, setSummary] = useState(entry?.summary === entry?.content ? '' : entry?.summary ?? '');
  const [content, setContent] = useState(entry?.content ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  async function chooseFolder() { try { const picked = await api.pickWorkingDirectory(folder); if (picked) setFolder(picked); } catch (reason) { setError(errorText(reason)); } }
  async function submit(event: FormEvent) {
    event.preventDefault(); setBusy(true); setError('');
    try {
      if (entry) await api.memoryUpdate(entry.id, kind, title.trim(), summary.trim(), content.trim());
      else await api.memorySave(scope, kind, title.trim(), summary.trim(), content.trim(), scope === 'project' ? folder.trim() : undefined);
      await saved();
    } catch (reason) { const message = errorText(reason); setError(message); fail(message); } finally { setBusy(false); }
  }
  return <div className="modal-backdrop"><section className="modal" role="dialog" aria-modal="true" aria-label={entry ? tr('memory.edytuj_wpis_tytul') : tr('memory.nowy_wpis')} onKeyDown={event => { if (event.key === 'Escape' && !busy) close(); }}>
    <div className="section-heading"><h2>{entry ? tr('memory.edytuj_wpis_tytul') : tr('memory.nowy_wpis')}</h2><button className="icon-button" aria-label={tr('memory.zamknij')} disabled={busy} onClick={close}><X size={18}/></button></div>
    <form onSubmit={submit}>
      {!entry && <div className="form-row"><label className="field"><span>{tr('memory.zakres')}</span><select value={scope} onChange={event => setScope(event.target.value as 'global' | 'project')}><option value="global">{tr('memory.ogolne_wszedzie')}</option><option value="project">{tr('memory.projekt_folder')}</option></select></label>
        <label className="field"><span>{tr('memory.rodzaj')}</span><select value={kind} onChange={event => setKind(event.target.value as MemoryEntry['kind'])}>{KINDS.map(value => <option key={value} value={value}>{kindLabels[value]}</option>)}</select></label></div>}
      {entry && <label className="field"><span>{tr('memory.rodzaj')}</span><select value={kind} onChange={event => setKind(event.target.value as MemoryEntry['kind'])}>{KINDS.map(value => <option key={value} value={value}>{kindLabels[value]}</option>)}</select></label>}
      {!entry && scope === 'project' && <label className="field"><span>{tr('memory.folder_projektu')}</span><div className="input-with-button"><input value={folder} onChange={event => setFolder(event.target.value)}/><button type="button" className="button secondary small" onClick={() => { void chooseFolder(); }}><FolderOpen size={14}/>{tr('memory.wybierz_folder')}</button></div></label>}
      <label className="field"><span>{tr('memory.tytul')}</span><input autoFocus required maxLength={TITLE_MAX} value={title} onChange={event => setTitle(event.target.value)}/></label>
      <label className="field"><span>{tr('memory.opis_do_indeksu')}</span><input maxLength={SUMMARY_MAX} value={summary} placeholder={tr('memory.opis_domyslny')} onChange={event => setSummary(event.target.value)}/></label>
      <label className="field"><span>{tr('memory.tresc')}</span><textarea required rows={6} maxLength={CONTENT_MAX} value={content} onChange={event => setContent(event.target.value)}/><small className="muted">{content.length}/{CONTENT_MAX}</small></label>
      <p className="muted job-editor-note">{tr('memory.bez_hasel')}</p>
      {error && <div className="feedback error"><CircleAlert size={14}/>{error}</div>}
      <div className="modal-actions"><button className="button secondary" type="button" disabled={busy} onClick={close}>{tr('memory.anuluj')}</button>
        <button className="button primary" disabled={busy}>{busy && <LoaderCircle className="spin" size={14}/>}{tr('memory.zapisz')}</button></div>
    </form>
  </section></div>;
}
