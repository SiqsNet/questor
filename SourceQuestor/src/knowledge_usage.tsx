// Okno „Materiały”: które skille i referencje trafiły do kontekstu w kolejnych turach rozmowy (backend: knowledge::for_turn, komenda knowledge_usage).
import { useEffect, useRef, useState } from 'react';
import { useFloatingWindow } from './floating';
import { listen } from '@tauri-apps/api/event';
import { BookOpen, Eye, FileText, Layers3, LoaderCircle, Pin, X } from 'lucide-react';
import { api } from './api';
import type { KnowledgeDocument, KnowledgeUsage } from './types';
import { currentLocale } from './i18n';
import { tr } from './i18n';

const paths: Record<string, string> = {
  ai_proxy: 'AI Proxy', ai_proxy_chat: 'AI Proxy', codex: 'Codex', get team() { return tr('knowledge_usage.analiza_zespolowa'); }, claude_code: 'Claude Code', get debate() { return tr('knowledge_usage.debata'); },
  get openai_chat() { return tr('knowledge_usage.openai_czat'); }, get openai_agent() { return tr('knowledge_usage.openai_agent'); }, get openrouter_chat() { return tr('knowledge_usage.openrouter_czat'); }, get openrouter_agent() { return tr('knowledge_usage.openrouter_agent'); },
};
const time = (value: string) => { const date = new Date(value); return Number.isNaN(date.getTime()) ? value : date.toLocaleString(currentLocale(), { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' }); };

export function KnowledgeUsagePanel({ conversationId, close, openLibrary }: { conversationId: string | null; close: () => void; openLibrary: () => void }) {
  const [rows, setRows] = useState<KnowledgeUsage[] | null>(null);
  const [library, setLibrary] = useState<KnowledgeDocument[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [preview, setPreview] = useState<KnowledgeDocument | null>(null);
  useEffect(() => {
    let current = true;
    const load = () => Promise.all([conversationId ? api.knowledgeUsage(conversationId) : Promise.resolve([]), api.documents()])
      .then(([usage, documents]) => { if (!current) return; setRows(usage); setLibrary(documents.filter(item => !item.builtin)); setSelected(previous => previous && usage.some(row => row.id === previous) ? previous : usage[0]?.id ?? null); })
      .catch(() => { if (current) setRows([]); });
    void load();
    let off: (() => void) | undefined;
    void listen('knowledge_used', () => { void load(); }).then(fn => { off = fn; }).catch(() => {});
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') { if (preview) setPreview(null); else close(); } };
    window.addEventListener('keydown', onKey);
    return () => { current = false; off?.(); window.removeEventListener('keydown', onKey); };
  }, [conversationId, close, preview]);
  const panelRef = useRef<HTMLElement>(null);
  const floating = useFloatingWindow(panelRef);
  const row = rows?.find(item => item.id === selected) ?? null;
  const enabled = library.filter(item => item.enabled);
  return <section ref={panelRef} className="task-runtime task-runtime-floating knowledge-usage" aria-label={tr('knowledge_usage.uzyte_materialy')} tabIndex={-1} style={floating.style}>
    <div className="task-runtime-heading" {...floating.handle}><div><Layers3 size={16}/><strong>{tr('knowledge_usage.materialy_w_rozmowie')}</strong></div><button type="button" className="icon-button" aria-label={tr('knowledge_usage.zamknij')} onClick={close}><X size={16}/></button></div>
    <div className="task-runtime-body">
      <p className="knowledge-usage-summary"><span>{tr('knowledge_usage.w_bibliotece')} <strong>{library.length}</strong> {tr('knowledge_usage.wlaczone')} <strong>{enabled.length}</strong> {tr('knowledge_usage.zawsze_dolaczane')} <strong>{enabled.filter(item => item.always).length}</strong></span>
        <button type="button" className="button secondary small" onClick={openLibrary}><BookOpen size={13}/>{tr('knowledge_usage.otworz_biblioteke')}</button></p>
      <p className="muted knowledge-usage-hint">{tr('knowledge_usage.do_kazdej_tury_trafiaja_tylko')}</p>
      {rows === null ? <p className="muted"><LoaderCircle size={14} className="spin"/> {tr('knowledge_usage.wczytywanie')}</p>
        : !rows.length ? <div className="knowledge-usage-empty"><Layers3 size={26}/><strong>{tr('knowledge_usage.w_tej_rozmowie_nie_uzyto')}</strong><span>{library.length ? tr('knowledge_usage.zaden_wlaczony_material_nie_pasowal') : tr('knowledge_usage.biblioteka_jest_pusta_dodaj_skille')}</span></div>
        : <div className="task-runtime-grid">
          <div className="task-runtime-list" aria-label={tr('knowledge_usage.tury_z_materialami')}>{rows.map(item => <button type="button" key={item.id} className={`task-runtime-item${item.id === selected ? ' active' : ''}`} onClick={() => setSelected(item.id)}>
            <strong>{paths[item.path] ?? item.path}</strong><span className="muted">{time(item.created_at)} · {item.sources.length} {item.sources.length === 1 ? tr('knowledge_usage.material') : tr('knowledge_usage.materialy')}</span><small>{item.query}</small></button>)}</div>
          <div className="task-runtime-detail">{row && <>
            <div className="task-runtime-selected"><h3>{paths[row.path] ?? row.path}</h3><span className="muted">{tr('knowledge_usage.znakow_w_kontekscie', { value: time(row.created_at), value2: row.chars.toLocaleString(currentLocale()), value3: row.truncated ? ' · ' + tr('knowledge_usage.truncated_part') : '' })}</span></div>
            <p className="knowledge-usage-query"><span className="muted">{tr('knowledge_usage.wiadomosc')}</span> {row.query}</p>
            <ul className="knowledge-usage-sources">{row.sources.map(source => <li key={source.id}>
              <span className={`document-kind ${source.kind}`}>{source.kind === 'skill' ? <BookOpen size={15}/> : <FileText size={15}/>}</span>
              <div><strong>{source.title}</strong><small>{source.kind === 'skill' ? tr('knowledge_usage.skill') : tr('knowledge_usage.referencja')}{source.index_only ? ' · ' + tr('context.index_only') : ''} · {source.always ? <><Pin size={11}/> zawsze</> : tr('knowledge_usage.trafien', { score: source.score ?? 0 })} · {(source.chars ?? 0).toLocaleString(currentLocale())} {tr('knowledge_usage.znakow')}{source.cut ? tr('knowledge_usage.fragmenty') : ''}</small>{source.revision || source.delivery ? <details><summary>{tr('library.read_details')}</summary><pre>{JSON.stringify({ delivery: source.delivery, outcome: source.outcome, revision: source.revision, offset: source.offset, next_offset: source.next_offset, reason: source.reason, provider: source.provider, task_id: source.task_id, turn_id: source.turn_id, estimated_tokens: source.estimated_tokens }, null, 2)}</pre></details> : <small>{tr('library.legacy_record')}</small>}</div>
              <button type="button" className="icon-button" aria-label={tr('knowledge_usage.podglad', { title: source.title })} onClick={() => { if (source.fragment !== undefined) setPreview({ id: source.id, title: source.title, kind: source.kind, source_path: source.file ?? '', content: source.fragment, revision: source.revision, chars: source.chars, enabled: true, updated_at: row.created_at }); else void api.document(source.id).then(doc => setPreview({ ...doc, content: '[' + tr('library.current_preview') + ']\n' + (doc.content ?? '') })).catch(() => {}); }}><Eye size={15}/></button>
            </li>)}</ul>
          </>}</div>
        </div>}
    </div>
    {preview && <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) setPreview(null); }}><section className="modal knowledge-preview" role="dialog" aria-label={tr('knowledge_usage.podglad', { title: preview.title })}>
      <header className="debate-modal-head"><FileText size={16}/><h2>{preview.title}</h2><button type="button" className="icon-button" aria-label={tr('knowledge_usage.zamknij_podglad')} onClick={() => setPreview(null)}><X size={15}/></button></header>
      <pre>{preview.content}</pre></section></div>}
  </section>;
}
