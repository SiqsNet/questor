import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { listen } from '@tauri-apps/api/event';
import { Activity, ArrowRight, CheckCircle2, ChevronDown, CircleAlert, Clock3, GitBranch, LoaderCircle, Plus, RefreshCw, Square, X } from 'lucide-react';
import ReactMarkdown from 'react-markdown';
import { useFloatingWindow } from './floating';
import { ContextBreakdown } from './context_breakdown';
import { StagePlans } from './stage_plans';
import { CodeBlock, repairEscapes } from './markdown_code';
import remarkGfm from 'remark-gfm';
import { api } from './api';
import type { ContextBudgetPolicy, RuntimeTask, RuntimeTaskEvent } from './types';
import { currentLocale } from './i18n';
import { tr } from './i18n';

const labels: Record<string, string> = { get queued() { return tr('task_runtime.w_kolejce'); }, get running() { return tr('task_runtime.w_toku'); }, get waiting_approval() { return tr('task_runtime.czeka_na_zatwierdzenie'); }, get steering() { return tr('task_runtime.zmiana_kierunku'); }, get cancelling() { return tr('task_runtime.zatrzymywanie'); }, get completed() { return tr('task_runtime.gotowe'); }, get failed() { return tr('task_runtime.blad'); }, get cancelled() { return tr('task_runtime.zatrzymano'); }, get interrupted() { return tr('task_runtime.przerwano'); } };
const eventNames: Record<string, string> = {
  get "process.watch"() { return tr('process_watch.nadzor_procesu'); },
  get "model.request"() { return tr('task_runtime.zapytanie_do_modelu'); }, get "model.response"() { return tr('task_runtime.odpowiedz_modelu'); }, get "model.interrupted"() { return tr('task_runtime.przerwano_oczekiwanie'); }, get "tool.proposed"() { return tr('task_runtime.propozycja_do_zatwierdzenia'); }, get "tool.started"() { return tr('task_runtime.uruchomiono_narzedzie'); }, get "tool.finished"() { return tr('task_runtime.wynik_narzedzia'); }, get "tool.rejected"() { return tr('task_runtime.odrzucono_propozycje'); }, get "context.assembled"() { return tr('task_runtime.przygotowano_kontekst'); },
  get "agent.turn.start"() { return tr('task_runtime.rozpoczeto_ture'); }, get "agent.turn.end"() { return tr('task_runtime.zakonczono_ture'); },
  get "claude_code.init"() { return tr('task_runtime.claude_code_polaczono'); }, get "claude_code.text"() { return tr('task_runtime.claude_code_wypowiedz'); }, get "claude_code.tool_use"() { return tr('task_runtime.claude_code_narzedzie'); },
  get "claude_code.tool_result"() { return tr('task_runtime.claude_code_wynik_narzedzia'); }, get "claude_code.result"() { return tr('task_runtime.claude_code_koniec_pracy'); },
  get "agent.llm.request"() { return tr('task_runtime.zapytanie_do_modelu'); }, get "agent.llm.response"() { return tr('task_runtime.odpowiedz_modelu'); },
  get "agent.context.compress"() { return tr('task_runtime.kompresja_historii'); }, get "agent.context.assembled"() { return tr('task_runtime.przygotowano_kontekst'); },
  get "agent.tool.approval"() { return tr('task_runtime.propozycja_do_zatwierdzenia'); }, get "agent.tool.exec_start"() { return tr('task_runtime.uruchomiono_narzedzie'); },
  get "agent.tool.exec_end"() { return tr('task_runtime.wynik_narzedzia'); }, get "agent.tool.exec_skipped"() { return tr('task_runtime.pominieto_narzedzie'); },
  get "agent.steering.queued"() { return tr('task_runtime.przyjeto_zmiane_kierunku'); }, get "agent.steering.injected"() { return tr('task_runtime.zastosowano_zmiane_kierunku'); },
  get "agent.subturn.spawn"() { return tr('task_runtime.utworzono_podzadanie'); }, get "agent.subturn.end"() { return tr('task_runtime.zakonczono_podzadanie'); },
  get "agent.error"() { return tr('task_runtime.blad_zadania'); }, get "task.created"() { return tr('task_runtime.utworzono_zadanie'); }, get "task.cancelled"() { return tr('task_runtime.zatrzymano_zadanie'); },
  get "task.queued"() { return tr('task_runtime.zadanie_w_kolejce'); }, get "task.started"() { return tr('task_runtime.rozpoczeto_zadanie'); }, get "task.finished"() { return tr('task_runtime.zakonczono_zadanie'); }, get "task.interrupted"() { return tr('task_runtime.przerwano_zadanie'); },
  get "steering.queued"() { return tr('task_runtime.przyjeto_zmiane_kierunku'); }, get "steering.applied"() { return tr('task_runtime.zastosowano_zmiane_kierunku'); },
};

const watchLabels: Record<string, string> = {
  get started() { return tr('task_runtime.rozpoczeto_zadanie'); },
  get progress() { return tr('task_runtime.w_toku'); },
  get waiting() { return tr('process_watch.oczekiwanie'); },
  get success() { return tr('task_runtime.gotowe'); },
  get error() { return tr('task_runtime.blad'); },
  get timeout() { return tr('process_watch.limit_czasu'); },
};
const activeStatuses = new Set(['queued', 'running', 'waiting_approval', 'steering']);
const errorText = (value: unknown) => value instanceof Error ? value.message : String(value);
const when = (value: string) => new Date(value).toLocaleString(currentLocale(), { dateStyle: 'short', timeStyle: 'medium' });

const agentNames: Record<string, string> = { claude_code: 'Claude Code', codex: 'Codex', openai: 'OpenAI', openrouter: 'OpenRouter' };
/** Zlecenie dla agenta: nazwa i koszt (zadania delegate z src-tauri/src/task_runtime.rs). */
function delegateLabel(task: RuntimeTask) {
  const cost = typeof task.cost_usd === 'number' ? ' · ' + (task.agent === 'openai' ? '≈ ' : '') + task.cost_usd.toLocaleString(currentLocale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 }) + ' USD' : '';
  return tr('task_runtime.zlecenie') + (agentNames[task.agent ?? ''] ?? task.agent ?? 'agent') + cost;
}

export function TaskRuntimePanel({ conversationId, archived = false, close, onSteering }: { conversationId: string | null; archived?: boolean; close: () => void; onSteering?: (conversationId: string) => void }) {
  const [tasks, setTasks] = useState<RuntimeTask[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [events, setEvents] = useState<RuntimeTaskEvent[]>([]);
  const [prompt, setPrompt] = useState('');
  const [steering, setSteering] = useState('');
  const [child, setChild] = useState(false);
  const [allConversations, setAllConversations] = useState(false);
  const [operation, setOperation] = useState('');
  const [error, setError] = useState('');
  const [feedback, setFeedback] = useState('');
  const [loading, setLoading] = useState(true);
  const [policy, setPolicy] = useState<ContextBudgetPolicy | null>(null);
  const [contextTokens, setContextTokens] = useState(262144);
  const [outputReserve, setOutputReserve] = useState(4096);
  const promptRef = useRef<HTMLTextAreaElement>(null);
  const panelRef = useRef<HTMLElement>(null);
  const floating = useFloatingWindow(panelRef);
  const sequence = useRef(0);
  const selectedRef = useRef<string | null>(null);
  const cursor = useRef(0);
  selectedRef.current = selectedId;
  const selected = tasks.find(task => task.id === selectedId);

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    panelRef.current?.focus({ preventScroll: true });
    return () => { if (previous?.isConnected) previous.focus({ preventScroll: true }); };
  }, []);

  useEffect(() => {
    let stopped = false; setPolicy(null);
    if (conversationId) void api.contextPolicy(conversationId).then(value => {
      if (!stopped) { setPolicy(value); setContextTokens(value.context_tokens); setOutputReserve(value.output_reserve); }
    }).catch(reason => { if (!stopped) setError(errorText(reason)); });
    return () => { stopped = true; };
  }, [conversationId]);

  const refresh = useCallback(async () => {
    const current = ++sequence.current;
    const rows = await api.runtimeTasks(allConversations ? null : conversationId);
    if (current !== sequence.current) return;
    setTasks(rows);
    setSelectedId(previous => previous && rows.some(row => row.id === previous) ? previous : rows[0]?.id ?? null);
    setLoading(false);
  }, [allConversations, conversationId]);

  useEffect(() => {
    setLoading(true); setError(''); setFeedback('');
    void refresh().catch(reason => { setError(errorText(reason)); setLoading(false); });
    const timer = window.setInterval(() => { void refresh().catch(reason => setError(errorText(reason))); }, 2500);
    const listener = listen<RuntimeTaskEvent>('task_event', () => { void refresh().catch(reason => setError(errorText(reason))); });
    return () => { window.clearInterval(timer); ++sequence.current; void listener.then(unlisten => unlisten()); };
  }, [refresh]);

  useEffect(() => {
    cursor.current = 0; setEvents([]); setSteering(''); setChild(false);
    if (!selectedId) return;
    let stopped = false;
    let running = false;
    const load = async () => {
      if (running) return;
      running = true;
      try {
        const rows = await api.runtimeEvents(selectedId, cursor.current, 100);
        if (stopped || selectedRef.current !== selectedId) return;
        if (rows.length) {
          cursor.current = Math.max(cursor.current, ...rows.map(row => row.id));
          setEvents(previous => [...previous, ...rows.filter(row => !previous.some(item => item.id === row.id))].slice(-400));
        }
      } catch (reason) { if (!stopped) setError(errorText(reason)); }
      finally { running = false; }
    };
    void load(); const timer = window.setInterval(() => { void load(); }, 1500);
    return () => { stopped = true; window.clearInterval(timer); };
  }, [selectedId]);

  async function act(name: string, callback: () => Promise<void>) {
    if (operation) return;
    setOperation(name); setError(''); setFeedback('');
    try { await callback(); await refresh(); }
    catch (reason) { setError(errorText(reason)); }
    finally { setOperation(''); }
  }

  function start(event: FormEvent) {
    event.preventDefault();
    if (!conversationId || !prompt.trim()) return;
    void act('start', async () => {
      const task = await api.startBackgroundTask(conversationId, prompt.trim(), child ? selectedId : null);
      setPrompt(''); setChild(false); setSelectedId(task.id); setFeedback(tr('task_runtime.zadanie_dodano_do_kolejki_mozesz'));
    });
  }

  return <section ref={panelRef} className="task-runtime task-runtime-floating" aria-label={tr('task_runtime.zadania_ai_i_os_czasu')} tabIndex={-1}
    style={floating.style}
    onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); close(); } }}>
    <div className="task-runtime-heading" {...floating.handle}><div><Activity size={18}/><h2>{tr('task_runtime.zadania_ai')}</h2><span className="sqlite-badge">{tasks.filter(task => activeStatuses.has(task.status)).length} aktywnych</span></div><div><button type="button" className="icon-button" aria-label={tr('task_runtime.odswiez_zadania_ai')} disabled={!!operation} onClick={() => { void refresh().catch(reason => setError(errorText(reason))); }}><RefreshCw size={15}/></button><button type="button" className="icon-button" aria-label={tr('task_runtime.zamknij_panel_zadan_ai')} onClick={close}><X size={17}/></button></div></div>
    <div className="task-runtime-body">
    {conversationId && <StagePlans key={conversationId} conversationId={conversationId} archived={archived}/>}
    <p className="muted task-runtime-description">{tr('task_runtime.podzadania_analizuja_przekazany_kontekst_nie')}</p>
    <label className="task-runtime-filter"><input type="checkbox" checked={allConversations} onChange={event => setAllConversations(event.target.checked)}/>{tr('task_runtime.pokaz_zadania_ze_wszystkich_rozmow')}</label>
    {error && <div className="feedback error" role="alert"><CircleAlert size={15}/>{error}</div>}
    {feedback && <div className="feedback success" role="status"><CheckCircle2 size={15}/>{feedback}</div>}
    <div className="task-runtime-grid"><div className="task-runtime-list" aria-label={tr('task_runtime.lista_zadan_ai')}>{loading ? <p className="muted"><LoaderCircle size={14} className="spin"/> {tr('task_runtime.wczytywanie_zadan')}</p> : tasks.length ? tasks.map(task => <button type="button" key={task.id} className={`task-runtime-item ${selectedId === task.id ? 'selected' : ''}`} onClick={() => setSelectedId(task.id)}>
      <span>{task.parent_task_id ? <GitBranch size={14}/> : <Activity size={14}/>}<strong>{task.title || tr('task_runtime.zadanie_ai')}</strong></span><span className={`status-badge ${task.status}`}>{labels[task.status] ?? task.status}</span><small>{task.mode === 'foreground' ? tr('task_runtime.rozmowa') : task.mode === 'delegate' ? delegateLabel(task) : tr('task_runtime.w_tle')} · {when(task.updated_at)}</small>
    </button>) : <p className="muted">{tr('task_runtime.brak_zadan_w_tym_widoku')}</p>}</div>
    <div className="task-runtime-detail">{selected ? <>
      <div className="task-runtime-selected"><h3>{selected.title || tr('task_runtime.zadanie_ai')}</h3><div className="task-runtime-selected-actions"><button type="button" className="button secondary small" disabled={!conversationId || archived || selected.conversation_id !== conversationId} onClick={() => { setChild(true); promptRef.current?.focus(); }}><GitBranch size={13}/>{tr('task_runtime.podzadanie')}</button>{activeStatuses.has(selected.status) && <button type="button" className="button secondary small" disabled={!!operation} onClick={() => { void act('cancel', async () => { await api.cancelBackgroundTask(selected.id); setFeedback(tr('task_runtime.zlecono_zatrzymanie_zadania')); }); }}><Square size={13}/>{tr('task_runtime.zatrzymaj')}</button>}</div></div>
      <small className="muted">{when(selected.created_at)}{selected.parent_task_id && tr('task_runtime.podzadanie_2')}{selected.mode === 'delegate' && ' · ' + delegateLabel(selected)} · {labels[selected.status] ?? selected.status}</small>
      {selected.status === 'waiting_approval' && <p className="text-warning">{tr('task_runtime.dzialanie_czeka_na_zwykle_zatwierdzenie')}</p>}
      {selected.error && <p className="feedback error">{selected.error}</p>}
      {selected.result && <details className="task-runtime-result" open><summary><CheckCircle2 size={14}/>{tr('task_runtime.wynik_analizy')}<ChevronDown size={14}/></summary><div className="markdown"><ReactMarkdown remarkPlugins={[remarkGfm]} skipHtml components={{ a: ({ children }) => <span>{children}</span>, pre: CodeBlock }}>{repairEscapes(selected.result)}</ReactMarkdown></div></details>}
      {activeStatuses.has(selected.status) && <form className="task-runtime-steering" onSubmit={event => { event.preventDefault(); if (steering.trim()) void act('steer', async () => { onSteering?.(selected.conversation_id); await api.steerTask(selected.id, steering.trim()); setSteering(''); setFeedback(tr('task_runtime.zmiana_kierunku_zostala_przyjeta_zostanie')); }); }}><label className="field"><span>{tr('task_runtime.zmien_kierunek_tego_zadania')}</span><textarea aria-label={tr('task_runtime.zmiana_kierunku_zadania')} rows={2} maxLength={5000} value={steering} onChange={event => setSteering(event.target.value)} placeholder={tr('task_runtime.np_pomin_katalogi_uzytkownika_i')}/></label><button type="submit" className="button secondary small" disabled={!!operation || !steering.trim()}><ArrowRight size={13}/>{tr('task_runtime.przekaz_zmiane')}</button><small className="muted">{tr('task_runtime.nie_cofa_juz_wykonanych_dzialan')}</small></form>}
      <details className="task-runtime-timeline" open><summary><Clock3 size={14}/>{tr('task_runtime.os_czasu_zadania')}<ChevronDown size={14}/></summary><ol>{events.map(event => <li key={event.id}><span className={`task-event-dot ${event.status}`}/><div><strong>{eventNames[event.kind] ?? event.kind}</strong><small>{when(event.timestamp_utc)} · {labels[event.status] ?? watchLabels[event.status] ?? event.status}</small>{event.kind === 'context.budget' && <ContextBreakdown data={event.details ?? {}}/>}{Object.keys(event.details ?? {}).length > 0 && <details><summary>{tr('task_runtime.szczegoly')}</summary><pre>{JSON.stringify(event.details, null, 2)}</pre></details>}</div></li>)}</ol>{!events.length && <p className="muted">{tr('task_runtime.oczekiwanie_na_zdarzenia_zadania')}</p>}{events.length >= 400 && <small className="muted">{tr('task_runtime.pokazano_ostatnie_400_odczytanych_zdarzen')}</small>}</details>
    </> : <p className="muted">{tr('task_runtime.wybierz_zadanie_aby_zobaczyc_wynik')}</p>}</div></div>
    <form className="task-runtime-create" onSubmit={start}><label className="field"><span>{tr('task_runtime.analiza_ai_w_tle')}</span><textarea ref={promptRef} aria-label={tr('task_runtime.polecenie_analizy_w_tle')} rows={2} maxLength={20000} disabled={!conversationId || archived} value={prompt} onChange={event => setPrompt(event.target.value)} placeholder={conversationId ? tr('task_runtime.opisz_osobny_temat_do_przeanalizowania') : tr('task_runtime.najpierw_utworz_lub_wybierz_rozmowe')}/></label><div className="task-runtime-actions"><label><input type="checkbox" checked={child} disabled={!selectedId || selected?.conversation_id !== conversationId} onChange={event => setChild(event.target.checked)}/><GitBranch size={13}/>{tr('task_runtime.podzadanie_wybranej_analizy')}</label><button type="submit" className="button primary small" disabled={!!operation || !conversationId || archived || !prompt.trim()}>{operation === 'start' ? <LoaderCircle size={14} className="spin"/> : <Plus size={14}/>}{tr('task_runtime.uruchom_w_tle')}</button></div></form>
    {conversationId && <details className="task-context-policy"><summary>{tr('task_runtime.budzet_kontekstu_i_kompresja_historii')}<ChevronDown size={14}/></summary><p className="muted">{tr('task_runtime.tokeny_sa_szacowane_starsza_ukonczona')}</p>{policy ? <form onSubmit={event => { event.preventDefault(); void act('policy', async () => { const saved = await api.saveContextPolicy(conversationId, contextTokens, outputReserve); setPolicy(saved); setFeedback(tr('task_runtime.zapisano_budzet_dla_nastepnego_przygotowania')); }); }}><div className="task-policy-fields"><label className="field"><span>{tr('task_runtime.okno_kontekstu')}</span><input aria-label={tr('task_runtime.budzet_kontekstu_w_tokenach')} type="number" min={4096} max={262144} step={1024} required value={contextTokens} onChange={event => setContextTokens(Number(event.target.value))}/></label><label className="field"><span>{tr('task_runtime.rezerwa_odpowiedzi')}</span><input aria-label={tr('task_runtime.rezerwa_tokenow_odpowiedzi')} type="number" min={256} max={32768} step={256} required value={outputReserve} onChange={event => setOutputReserve(Number(event.target.value))}/></label></div><small className="muted">{tr('task_runtime.rezerwa_instrukcji_szacowanych_tokenow', { value: policy.system_reserve.toLocaleString(currentLocale()) })}</small><button type="submit" className="button secondary small" disabled={!!operation || archived}>{tr('task_runtime.zapisz_budzet')}</button></form> : <p className="muted">{tr('task_runtime.wczytywanie_budzetu')}</p>}</details>}
    </div>
  </section>;
}
