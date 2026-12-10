// Podgląd pracy Claude Code na żywo: pasek statusu (faza, czas, krok, bieżące narzędzie, brak sygnału),
// rozwijany transkrypt i surowy stream-json. Backend: src-tauri/src/claude_code_live.rs, komenda claude_code_live.
import { useEffect, useRef, useState } from 'react';
import { Bot, CheckCircle2, ChevronDown, CircleAlert, Copy, ExternalLink, Info, LoaderCircle, MessageSquare, Square, Wrench, XCircle } from 'lucide-react';
import { api } from './api';
import type { ClaudeCodeLive as Snapshot } from './types';
import { CommandBlock } from './markdown_code';
import { currentLocale } from './i18n';
import { tr } from './i18n';

const phases: Record<string, string> = {
  get running() { return tr('claude_code_live.claude_code_pracuje'); }, get starting() { return tr('claude_code_live.uruchamianie_claude_code'); }, get connected() { return tr('claude_code_live.polaczono_z_claude_code'); }, get thinking() { return tr('claude_code_live.claude_code_mysli'); }, get tool() { return tr('claude_code_live.tool_running'); },
  get waiting_approval() { return tr('claude_code_live.czeka_na_twoja_zgode'); }, get finished() { return tr('claude_code_live.claude_code_zakonczyl_prace'); }, get error() { return tr('claude_code_live.claude_code_zakonczyl_sie_bledem'); }, get cancelled() { return tr('claude_code_live.zatrzymano_claude_code'); },
};
/** Po tylu sekundach bez żadnej linii ze strumienia pokazujemy ostrzeżenie (model może jednak długo myśleć). */
const STALE_SECONDS = 60;

const clock = (ms: number) => { const s = Math.max(0, Math.floor(ms / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };
const usd = (value: number) => value.toLocaleString(currentLocale(), { minimumFractionDigits: 2, maximumFractionDigits: 4 }) + ' USD';

function Item({ item }: { item: Snapshot['transcript'][number] }) {
  if (item.kind === 'text') return <li className="cc-live-item text"><MessageSquare size={13}/><div className="cc-live-text">{item.text}</div></li>;
  if (item.kind === 'tool') return <li className="cc-live-item tool"><Wrench size={13}/><div><strong>{item.name}</strong> <code>{item.summary}</code>
    {item.input && <details><summary>{tr('claude_code_live.argumenty')}</summary><CommandBlock value={item.input} language="json"/></details>}</div></li>;
  if (item.kind === 'result') return <li className={`cc-live-item result ${item.ok ? 'ok' : 'failed'}`}>{item.ok ? <CheckCircle2 size={13}/> : <XCircle size={13}/>}
    <details><summary>{item.ok ? tr('claude_code_live.wynik_narzedzia') : tr('claude_code_live.blad_narzedzia')}</summary><pre>{item.text}</pre></details></li>;
  return <li className={`cc-live-item ${item.kind}`}>{item.kind === 'error' ? <CircleAlert size={13}/> : <Info size={13}/>}<span>{item.text}</span></li>;
}

/** `toolRunId` — karta zlecenia; `conversationId` — rozmowa z dostawcą Claude Code. `active` — czy spodziewamy się pracy (odpytujemy także przed startem procesu). */
function LocalAgentLive({ toolRunId, conversationId, active, openConversation, agent = 'claude_code' }: {
  agent?: 'claude_code' | 'codex'; toolRunId?: string; conversationId?: string; active: boolean; openConversation?: (id: string) => void;
}) {
  const name = agent === 'codex' ? 'Codex' : 'Claude Code';
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<'chat' | 'json'>('chat');
  const [copied, setCopied] = useState(false);
  const [stopping, setStopping] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);
  const running = snapshot?.running ?? false;
  const poll = active || running;

  useEffect(() => {
    let stopped = false;
    const load = async () => {
      try {
        const next = await (agent === 'codex' ? api.codexLive : api.claudeCodeLive)({ toolRunId, conversationId, raw: open && tab === 'json' });
        if (!stopped) setSnapshot(next);
      } catch { /* podgląd jest pomocniczy: błąd odczytu nie przerywa rozmowy */ }
    };
    void load();
    if (!poll) return () => { stopped = true; };
    const timer = window.setInterval(() => { void load(); }, 1000);
    return () => { stopped = true; window.clearInterval(timer); };
  }, [agent, toolRunId, conversationId, poll, open, tab]);

  useEffect(() => {
    const list = listRef.current;
    if (list && list.scrollHeight - list.scrollTop - list.clientHeight < 80) list.scrollTop = list.scrollHeight;
  }, [snapshot?.transcript.length, snapshot?.raw?.length, open, tab]);

  if (!snapshot) return active ? <div className="cc-live" role="status"><div className="cc-live-bar"><LoaderCircle size={14} className="spin"/><strong>{tr('claude_code_live.uruchamianie', { name })}</strong></div></div> : null;

  const elapsed = (running ? snapshot.now_ms : snapshot.updated_ms) - snapshot.started_ms;
  const silent = Math.floor((snapshot.now_ms - snapshot.updated_ms) / 1000);
  const stale = running && snapshot.phase !== 'waiting_approval' && silent >= STALE_SECONDS;
  const copy = async () => {
    const text = tab === 'json' ? (snapshot.raw ?? []).join('\n') : snapshot.transcript.map(item => item.kind === 'tool' ? `[${item.name}] ${item.summary}` : `[${item.kind}] ${item.text ?? ''}`).join('\n');
    try { await navigator.clipboard.writeText(text); setCopied(true); window.setTimeout(() => setCopied(false), 1500); } catch { /* brak dostępu do schowka */ }
  };
  const stop = async () => { setStopping(true); try { await api.cancelBackgroundTask(snapshot.task_id); } catch { setStopping(false); } };

  return <div className={`cc-live phase-${snapshot.phase}`} role="status" aria-label={tr('claude_code_live.postep_pracy') + name}>
    <div className="cc-live-bar">
      {running ? <LoaderCircle size={14} className="spin"/> : snapshot.phase === 'finished' ? <CheckCircle2 size={14}/> : <CircleAlert size={14}/>}
      <strong>{(phases[snapshot.phase] ?? snapshot.phase).replaceAll('Claude Code', name)}</strong>
      <span className="cc-live-meta">{tr('claude_code_live.krok', { value: clock(elapsed), steps: snapshot.steps, value2: snapshot.model ? ' · ' + snapshot.model : '', value3: typeof snapshot.cost_usd === 'number' ? ' · ' + usd(snapshot.cost_usd) : '' })}</span>
      {running && snapshot.current && <span className="cc-live-current" title={snapshot.current}>teraz: <code>{snapshot.current}</code></span>}
      {stale && <span className="cc-live-stale">{tr('claude_code_live.brak_sygnalu_od_s_model', { silent })}</span>}
      {running && snapshot.delegate && <button type="button" className="button secondary small" disabled={stopping} onClick={() => { void stop(); }}><Square size={12}/>{stopping ? tr('claude_code_live.zatrzymywanie') : tr('claude_code_live.zatrzymaj')}</button>}
    </div>
    {!running && snapshot.message && snapshot.phase !== 'finished' && <p className="text-error cc-live-message">{snapshot.message}</p>}
    <details className="cc-live-details" open={open} onToggle={event => setOpen((event.target as HTMLDetailsElement).open)}>
      <summary title={open ? tr('claude_code_live.zwin_podglad') : tr('claude_code_live.rozwin_podglad')}><Bot size={13}/>{tr('claude_code_live.podglad_pracy')}{snapshot.transcript.length})<span className="cc-live-toggle">{open ? tr('claude_code_live.zwin') : tr('claude_code_live.rozwin')}<ChevronDown size={14} className="cc-live-chevron"/></span></summary>
      <div className="cc-live-tabs" role="tablist">
        <button type="button" role="tab" aria-selected={tab === 'chat'} className={tab === 'chat' ? 'active' : ''} onClick={() => setTab('chat')}>{tr('claude_code_live.rozmowa')}</button>
        <button type="button" role="tab" aria-selected={tab === 'json'} className={tab === 'json' ? 'active' : ''} onClick={() => setTab('json')}>JSON ({snapshot.raw_total})</button>
        <button type="button" className="cc-live-action" onClick={() => { void copy(); }}><Copy size={12}/>{copied ? tr('claude_code_live.skopiowano') : tr('claude_code_live.kopiuj')}</button>
        {openConversation && snapshot.worker_conversation_id !== snapshot.conversation_id
          && <button type="button" className="cc-live-action" onClick={() => openConversation(snapshot.worker_conversation_id)}><ExternalLink size={12}/>{tr('claude_code_live.otworz_rozmowe_robocza')}</button>}
      </div>
      <div className="cc-live-scroll" ref={listRef}>
        {tab === 'chat'
          ? <ol className="cc-live-list">{snapshot.transcript.map((item, index) => <Item key={index} item={item}/>)}</ol>
          : <pre className="cc-live-json">{(snapshot.raw ?? []).join('\n') || tr('claude_code_live.wczytywanie')}</pre>}
      </div>
      {tab === 'json' && <small className="muted">{tr('claude_code_live.ostatnie_linie_stream_json_z')}</small>}
    </details>
  </div>;
}

export const ClaudeCodeLive = LocalAgentLive;
