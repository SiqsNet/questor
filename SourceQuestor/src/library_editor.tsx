import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { KnowledgeDocument } from './types';
import { tr } from './i18n';

export function warningFieldName(field: string): string {
 const names = { exclusions: tr('library.recommend_exclusions'), inputs: tr('library.recommend_inputs'), steps: tr('library.recommend_steps'), output: tr('library.recommend_output'), verification: tr('library.recommend_verification'), stop: tr('library.recommend_stop') }; return names[field as keyof typeof names] ?? field;
}
export interface ImportConflict { id: string; source_path: string; current: string; incoming: string }
export function LibraryEditor({ document, incoming, close, saved }: { document: KnowledgeDocument; incoming?: string; close: () => void; saved: () => Promise<void> }) {
  const [meta, setMeta] = useState(document.library_meta ?? {});
  const [scope, setScope] = useState(document.scope ?? '');
  const [content, setContent] = useState(incoming ?? document.content ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  async function save() {
    setBusy(true); setError('');
    try { await invoke('save_library_material', { id: document.id, meta, scope, content, expected: document.content ?? '', expectedRevision: document.revision ?? '' }); await saved(); close(); }
    catch (e) { setError(String(e)); } finally { setBusy(false); }
  }
  return <div className="modal-backdrop"><section className="modal library-editor" role="dialog" aria-modal="true" aria-label={tr('library.edit')}>
    <h2>{tr('library.edit')} · {document.title}</h2>
    <p className="muted">{tr('library.edit_hint')}</p>
    {(['description', 'tags', 'source_url', 'product_version', 'reviewed_at'] as const).map(key => <label className="field" key={key}><span>{tr(`library.meta_${key}`)}</span><input value={key === 'tags' ? (meta.tags ?? []).join(', ') : meta[key] ?? ''} onChange={event => setMeta(old => ({ ...old, [key]: key === 'tags' ? event.target.value.split(',').map(s => s.trim()).filter(Boolean) : event.target.value }))}/></label>)}
    <label className="field"><span>{tr('library.meta_scope')}</span><input value={scope} onChange={e => setScope(e.target.value)}/></label>
    {incoming !== undefined && <details open><summary>{tr('library.import_previous')}</summary><pre>{document.content}</pre></details>}
    <label className="field"><span>{incoming !== undefined ? tr('library.import_incoming') : tr('library.meta_content')}</span><textarea rows={12} value={content} onChange={e => setContent(e.target.value)}/></label>
    {!!document.warnings?.length && <ul className="text-warning">{document.warnings.map((w, index) => <li key={index}>{tr(w.kind === 'ignored' ? 'library.warning_ignored' : 'library.warning_recommended', { field: w.kind === 'ignored' ? w.field : warningFieldName(w.field) })}</li>)}</ul>}
    {document.kind === 'skill' && <p className="muted">{tr('library.skill_guidance')}</p>}
    {error && <p className="feedback error" role="alert">{error}</p>}
    <div className="modal-actions"><button className="button secondary" disabled={busy} onClick={close}>{tr('library.keep_close')}</button><button className="button" disabled={busy} onClick={() => { void save(); }}>{tr('library.save_material')}</button></div>
  </section></div>;
}
