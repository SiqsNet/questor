// Panel debaty nad czatem i karta odczytu zleconego przez uczestnika (backend: src-tauri/src/debate.rs, debate_state, karty debate_read).
import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, CheckCheck, LoaderCircle, MessagesSquare, Scale, Square, X } from 'lucide-react';
import type { DebateState, DebateTurn, ToolAction } from './types';
import { CommandBlock } from './markdown_code';
import { tr } from './i18n';
// Pole JSON wyniku debaty (kontrakt z backendem, nie tłumaczyć).
const NOTES_FIELD = 'uwagi_dla_uczestników'; // i18n-ignore

const decisions: Record<string, string> = { get propose() { return tr('debate_panel.proponuje'); }, get accept() { return tr('debate_panel.akceptuje'); }, get need_read() { return tr('debate_panel.prosi_o_odczyt_2'); }, get format_error() { return tr('debate_panel.blad_formatu'); }, get error() { return tr('debate_panel.blad'); }, get dalej() { return tr('debate_panel.dalej'); }, get koniec() { return tr('debate_panel.koniec'); }, get pozorna_zgoda() { return tr('debate_panel.pozorna_zgoda'); } };
const statuses: Record<string, string> = { get running() { return tr('debate_panel.trwa'); }, get finishing() { return tr('debate_panel.wynik_w_przygotowaniu'); }, get stopping() { return tr('debate_panel.zatrzymywanie'); }, get agreed() { return tr('debate_panel.zgoda'); }, get moderated() { return tr('debate_panel.decyzja_moderatora'); }, get no_agreement() { return tr('debate_panel.brak_zgody'); }, get stopped() { return tr('debate_panel.zatrzymana'); }, get error() { return tr('debate_panel.blad_2'); }, get interrupted() { return tr('debate_panel.przerwana'); } };
const speakers: Record<string, string> = { get A() { return tr('debate_panel.uczestnik_a'); }, get B() { return tr('debate_panel.uczestnik_b'); }, get moderator() { return tr('debate_panel.moderator'); }, get summary() { return tr('debate_panel.autor_wyniku'); }, get read() { return tr('debate_panel.oczekiwanie_na_odczyt'); }, get result() { return tr('debate_panel.wynik'); }, get note() { return tr('debate_panel.uwaga'); } };

const money = (value: number | null | undefined) => value == null ? '—' : value.toFixed(4) + ' USD';

function parse(payload: string): Record<string, unknown> | null {
  try { const value = JSON.parse(payload); return value && typeof value === 'object' ? value as Record<string, unknown> : null; } catch { return null; }
}


const readStatuses: Record<string, string> = { get pending_approval() { return tr('debate_panel.czeka_na_zgode'); }, get running() { return tr('debate_panel.wykonywanie'); }, get success() { return tr('debate_panel.wykonane'); }, get error() { return tr('debate_panel.blad_2'); }, get rejected() { return tr('debate_panel.odrzucone'); }, get cancelled() { return tr('debate_panel.anulowane'); }, get interrupted() { return tr('debate_panel.przerwane'); }, get timeout() { return tr('debate_panel.limit_czasu'); } };

export function DebateReadCard({ action, disabled, approve, approveAlways, reject }: { action: ToolAction; disabled: boolean; approve: () => void; approveAlways: () => void; reject: () => void }) {
  const [open, setOpen] = useState(false);
  const pending = action.status === 'pending_approval';
  return <section className={`action-card debate-read-card ${pending ? 'awaiting' : ''}`}>
    <header><Scale size={15}/><strong>{tr('debate_panel.odczyt_stanu_dla_debaty')}</strong><span className={`status-badge ${action.status}`}>{readStatuses[action.status] ?? action.status}</span></header>
    <p className="action-explanation">{action.explanation}</p>
    <CommandBlock value={action.script ?? ''} language="shell"/>
    {!pending && (action.stdout || action.stderr) && <details className="claude-code-output" open={open} onToggle={event => setOpen((event.target as HTMLDetailsElement).open)}><summary>{tr('debate_panel.wynik_2', { value: action.exit_code != null ? tr('debate_panel.kod', { exit_code: action.exit_code }) : '' })}</summary><pre>{action.stdout}</pre>{action.stderr && <p className="text-error">{action.stderr}</p>}</details>}
    {pending && <div className="claude-code-actions">
      <button type="button" className="button primary small" disabled={disabled} onClick={approve}><Check size={14}/>{tr('debate_panel.wykonaj')}</button>
      <button type="button" className="button secondary small" disabled={disabled} onClick={approveAlways}><CheckCheck size={14}/>{tr('debate_panel.wykonaj_zawsze')}</button>
      <button type="button" className="button secondary small danger" disabled={disabled} onClick={reject}><X size={14}/>{tr('debate_panel.odrzuc')}</button>
    </div>}
  </section>;
}

const names: Record<string, string> = { openai: 'OpenAI', openrouter: 'OpenRouter', claude_code: 'Claude Code', none: 'brak' };

function elapsed(since: string | undefined, now: number) {
  const start = since ? Date.parse(since) : NaN;
  if (Number.isNaN(start)) return '';
  const seconds = Math.max(0, Math.round((now - start) / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}

/** Kto teraz pracuje — nazwy dostawców zamiast liter uczestników. */
function speakingNames(state: DebateState) {
  const who = (s: string) => s === 'A' ? names[state.settings.a_provider] ?? state.settings.a_provider : s === 'B' ? names[state.settings.b_provider] ?? state.settings.b_provider
    : s === 'moderator' ? 'moderatora (' + (names[state.settings.moderator] ?? state.settings.moderator) + ')' : s === 'summary' ? 'autora wyniku' : s === 'read' ? tr('debate_panel.twoja_zgode_na_odczyt') : s;
  return state.speaking.map(who).join(' i ');
}


function useNow(active: boolean) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!active) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [active]);
  return now;
}

/** Krótki opis bieżącego etapu: „czekam na: OpenRouter (0:27)”. */
function stage(state: DebateState, now: number) {
  const time = elapsed(state.speaking_since ?? state.updated_at, now);
  const waiting = speakingNames(state);
  const text = state.status === 'finishing' ? tr('debate_panel.pisze_wynik') : state.status === 'stopping' ? tr('debate_panel.zatrzymywanie_pisze_wynik_czesciowy') : waiting ? 'czekam na: ' + waiting : 'trwa';
  return time ? `${text} (${time})` : text;
}

/** Jeden zwarty blok debaty w rozmowie: stan, koszt, „Rozmowa modeli”, Zatrzymaj albo „Pokaż wynik”. */
export function DebatePanel({ state, stop, openTalk, showResult }: { state: DebateState | null; stop: () => void; openTalk: () => void; showResult: (messageId: string) => void }) {
  const now = useNow(!!state?.running);
  if (!state) return null;
  return <div className={`debate-panel ${state.running ? 'running' : 'finished'}`} role="status" aria-label={tr('debate_panel.stan_debaty')}>
    {state.running ? <LoaderCircle size={14} className="spin"/> : <Scale size={14}/>}
    <strong>{state.running ? tr('debate_panel.debata_runda', { round: state.round, max_rounds: state.max_rounds }) : tr('debate_panel.debata_zakonczona', { value: statuses[state.status] ?? state.status })}</strong>
    <span>{state.running ? stage(state, now) : `rundy: ${state.round}/${state.max_rounds}`}</span>
    <span className="muted">koszt {(state.turns.some(turn => turn.provider === 'openai' && turn.cost_usd != null) ? '≈ ' : '') + money(state.cost_usd)}</span>
    <span className="debate-panel-actions">
      <button type="button" className="button secondary small" onClick={openTalk}><MessagesSquare size={13}/>{tr('debate_panel.rozmowa_modeli')}</button>
      {state.running && state.status === 'running' && <button type="button" className="button secondary small" onClick={stop}><Square size={12}/>{tr('debate_panel.zatrzymaj')}</button>}
      {!state.running && state.result_message_id && <button type="button" className="button secondary small" onClick={() => showResult(state.result_message_id!)}>{tr('debate_panel.pokaz_wynik')}</button>}
    </span>
  </div>;
}

function Bubble({ turn, state }: { turn: DebateTurn; state: DebateState }) {
  const data = parse(turn.payload);
  const list = (key: string) => Array.isArray(data?.[key]) ? (data![key] as unknown[]).map(String) : [];
  const text = typeof data?.['ocena'] === 'string' ? data['ocena'] as string : typeof data?.['uzasadnienie'] === 'string' ? data['uzasadnienie'] as string : '';
  const confidence = typeof data?.['pewność'] === 'number' ? data['pewność'] as number : null; // i18n-ignore: pole JSON wyniku debaty
  const reads = Array.isArray(data?.['odczyt']) ? data!['odczyt'] as { polecenie?: string; cel?: string }[] : [];
  const side = turn.speaker === 'A' ? 'left' : turn.speaker === 'B' ? 'right' : 'center';
  const who = turn.speaker === 'A' ? 'A · ' + (names[state.settings.a_provider] ?? turn.provider) : turn.speaker === 'B' ? 'B · ' + (names[state.settings.b_provider] ?? turn.provider) : speakers[turn.speaker] ?? turn.speaker;
  return <div className={`debate-bubble ${side} ${turn.speaker}`}>
    <header><strong>{who}</strong>{turn.model && <span className="muted">{turn.model}</span>}
      {turn.decision && <span className={`status-badge ${turn.decision}`}>{decisions[turn.decision] ?? turn.decision}{turn.accepted_version ? ' ' + turn.accepted_version : ''}</span>}
      {turn.version && <span className="debate-version">{turn.version}</span>}
      {confidence != null && <span className="muted">{tr('debate_panel.pewnosc', { value: Math.round(confidence * 100) })}</span>}</header>
    {text && <p>{text}</p>}
    {list('poprawki').length > 0 && <><small className="muted">{tr('debate_panel.poprawki')}</small><ol>{list('poprawki').map((fix, i) => <li key={i}>{fix}</li>)}</ol></>}
    {list(tr('debate_panel.zastrzezenia')).length > 0 && <><small className="muted">{tr('debate_panel.zastrzezenia_2')}</small><ul>{list(tr('debate_panel.zastrzezenia')).map((o, i) => <li key={i}>{o}</li>)}</ul></>}
    {reads.length > 0 && <p className="muted">{tr('debate_panel.prosi_o_odczyt')} {reads.map((r, i) => <code key={i}>{r.polecenie}</code>)}</p>}
    {typeof data?.[NOTES_FIELD] === 'string' && data[NOTES_FIELD] && <p className="muted">{tr('debate_panel.uwagi', { value: String(data[NOTES_FIELD]) })}</p>}
    {turn.error && <p className="text-error">{turn.error}</p>}
    <details className="debate-raw"><summary>JSON</summary><pre>{data ? JSON.stringify(data, null, 2) : turn.payload}</pre></details>
  </div>;
}

/** Okno „Rozmowa modeli”: przebieg debaty jak czat, na żywo, z automatycznym przewijaniem w dół. */
export function DebateTalk({ state, close, stop }: { state: DebateState | null; close: () => void; stop: () => void }) {
  const now = useNow(!!state?.running);
  const listRef = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const count = state?.turns.length ?? 0;
  useEffect(() => { const list = listRef.current; if (list && follow.current) list.scrollTop = list.scrollHeight; }, [count, state?.reads.length, state?.status]);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') close(); };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [close]);
  if (!state) return null;
  const rounds = [...new Set(state.turns.filter(t => !['result', 'summary', 'note'].includes(t.speaker)).map(t => t.round))].sort((a, b) => a - b);
  // Portal: obszar rozmowy ma `container: size`, który ograniczałby `position: fixed` do siebie.
  return createPortal(<div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) close(); }}>
    <section className="modal debate-talk" role="dialog" aria-modal="true" aria-label={tr('debate_panel.rozmowa_modeli')}>
      <header className="debate-modal-head"><Scale size={16}/><h2>{tr('debate_panel.rozmowa_modeli_runda', { round: state.round, max_rounds: state.max_rounds })}</h2>
        <span className="muted">{(names[state.settings.a_provider] ?? state.settings.a_provider) + ' vs ' + (names[state.settings.b_provider] ?? state.settings.b_provider)}{state.settings.moderator !== 'none' ? tr('debate_panel.moderator_2') + (names[state.settings.moderator] ?? state.settings.moderator) : ''}</span>
        <button type="button" className="icon-button" aria-label={tr('debate_panel.zamknij')} onClick={close}><X size={15}/></button></header>
      <div className="debate-talk-list" ref={listRef} onScroll={event => { const el = event.currentTarget; follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40; }}>
        {state.turns.filter(t => t.speaker === 'note').map(t => <p key={t.id} className="debate-talk-note">{t.payload}</p>)}
        {rounds.map(round => <section key={round} className="debate-talk-round">
          <div className="debate-talk-divider"><span>{tr('debate_panel.runda', { round })}</span></div>
          {state.turns.filter(t => t.round === round && !['result', 'summary', 'note'].includes(t.speaker)).map(turn => <Bubble key={turn.id} turn={turn} state={state}/>)}
          {state.reads.filter(read => state.turns.some(t => t.round === round && t.read_tool_run_id === read.id)).map(read => <p key={read.id} className="debate-talk-note">{tr('debate_panel.odczyt')} <code>{read.command}</code> · {readStatuses[read.status] ?? read.status}</p>)}
        </section>)}
        {state.running && <p className="debate-talk-waiting"><LoaderCircle size={13} className="spin"/>{stage(state, now)}</p>}
        {!state.running && <p className="debate-talk-note">{tr('debate_panel.debata_zakonczona_wynik_jest_w', { value: statuses[state.status] ?? state.status })}</p>}
      </div>
      <footer className="debate-talk-foot"><span className="muted">koszt {(state.turns.some(turn => turn.provider === 'openai' && turn.cost_usd != null) ? '≈ ' : '') + money(state.cost_usd)}</span>
        {state.running && state.status === 'running' && <button type="button" className="button secondary small" onClick={stop}><Square size={12}/>{tr('debate_panel.zatrzymaj')}</button>}
        <button type="button" className="button primary small" onClick={close}>{tr('debate_panel.zamknij')}</button></footer>
    </section>
  </div>, document.body);
}
