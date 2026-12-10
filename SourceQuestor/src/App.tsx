import { Fragment, lazy, Suspense, useCallback, useEffect, useRef, useState, type CSSProperties, type FormEvent, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react';
import { listen } from '@tauri-apps/api/event';
import { Brain, FolderPlus, Activity, Archive, Info, ArrowDown, ArrowLeft, ArrowUp, BookOpen, CalendarDays, Check, CheckCheck, ChevronDown, ChevronRight, CircleAlert, Copy, Download, FileText, Folder, Globe, Layers3, LoaderCircle, Maximize2, MessageSquare, Minimize2, Minus, MoreHorizontal, PanelLeftClose, PanelLeftOpen, Paperclip, Pencil, Pin, Plug, Plus, Power, RefreshCw, Search, Settings2, ShieldCheck, SlidersHorizontal, Sparkles, Square, Terminal, Trash2, X } from 'lucide-react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { isWindows, linuxShellName, localStep, localSteps } from './platform';
import { api } from './api';
import quaestorMark from './assets/quaestor-mark.png';
import type { BrowserSnapshot, ChatAttachment, ChatProvider, Conversation, ConversationFolder, Health, OpenRouterSettings, ProviderFallback, Job, KnowledgeDocument, Message, Prompt, Settings, TechnicalLog, Theme, ToolAction, UsageSummary } from './types';
import { KnowledgeView, SkillSuggestions, UsageBadge } from './features';
import { MemoryView, ProjectMemoryWindow, useMemoryDrafts } from './memory';
import { JobsView } from './jobs';
import { McpTools } from './integrations';
import { SettingsView, settingsSections, type SettingsSection } from './settings';
import { UsageDashboard, providerNames } from './usage_dashboard';
import { BrowserPanel } from './browser_panel';
import { TaskRuntimePanel } from './task_runtime';
import { KnowledgeUsagePanel } from './knowledge_usage';
import { isAgentQuestion } from './local_agent_question';
import { TurnDiagnostics } from './turn_diagnostics';
import type { SshConnectionPreset } from './ssh_terminal';
import { ClaudeCodeCard } from './claude_code_card';
import { ClaudeCodeLive } from './claude_code_live';
import { DebateControls } from './debate_controls';
import { DebatePanel, DebateReadCard, DebateTalk } from './debate_panel';
import { localShellNames } from './ssh_terminal_names';
import { CodeBlock, repairEscapes } from './markdown_code';
import { ImageAttachments, MessageImages, MAX_IMAGES, imageFiles, prepareImage } from './chat_images';
import type { ChatImage, ClaudeCodeConfig, DebateState, Plugin } from './types';
import { pluginsApi } from './plugins/plugins_api';
import { useTranslation } from 'react-i18next';
import { registerLanguages, setLanguage as switchLanguage } from './i18n';
import { applyColorTheme } from './plugins/theme';
import { QuickSwitch } from './plugins/quick_switch';
import { ConversationList, type Section } from './conversation_list';
import { LessonsDialog } from './lessons_dialog';
import { AutonomyBanner } from './autonomy_banner';
import { NoticeStack } from './notices';
import { currentLocale } from './i18n';
import { tr } from './i18n';
import { useTerminalDockWidth } from './terminal_splitter';
import { UpdateIndicator } from './updates';
const SshTerminal = lazy(() => import('./ssh_terminal'));

type QueuedPrompt = { id: string; text: string; images?: ChatImage[]; failed?: boolean };
type PromptQueue = { items: QueuedPrompt[]; paused: boolean };
const emptyQueue: PromptQueue = { items: [], paused: false };

type TerminalOutput = {
  conversation_id: string;
  action_id: string;
  stream: 'stdout' | 'stderr';
  text: string;
};
type TerminalSnapshot = { actionId: string; stdout?: string; stderr?: string };
type TerminalSelection = { conversationId: string; actionId: string };

type View = 'chat' | 'logs' | 'settings' | 'knowledge' | 'jobs' | 'usage' | 'memory';
type Dialog = { title: string; description?: string; fields?: { name: string; label: string; value: string; multiline?: boolean }[]; danger?: boolean; confirm: string; onConfirm: (values: Record<string, string>) => Promise<void> | void };
const chatZoomKey = 'quaestor.chat-zoom';
const defaultChatZoom = 100;
const minChatZoom = 80;
const maxChatZoom = 200;

function readChatZoom() {
  try {
    const saved = Number(localStorage.getItem(chatZoomKey) ?? localStorage.getItem('claude-proxy-tauri.chat-zoom'));
    if (Number.isInteger(saved) && saved >= minChatZoom && saved <= maxChatZoom && saved % 10 === 0) return saved;
  } catch { /* The zoom still works for the current session. */ }
  return defaultChatZoom;
}

const defaultFallback: ProviderFallback = { enabled: false, first: 'openrouter' };
const emptyOpenRouter: OpenRouterSettings = { model: '', token_present: false };
const defaultSettings: Settings = { proxy_url: '', theme: 'system', shell: 'auto', timeout_seconds: 60, retention_days: 30, token_present: false, default_working_directory: '', color_theme: 'default', language: 'pl' };
const statusLabels: Record<string, string> = { get timeout() { return tr('app.przekroczono_czas'); }, get partial() { return tr('app.wynik_czesciowy'); }, get pending() { return tr('app.oczekuje'); }, get pending_approval() { return tr('app.oczekuje_na_zgode'); }, get approved() { return tr('app.zatwierdzono'); }, get running() { return tr('app.wykonywanie'); }, get success() { return tr('app.powodzenie'); }, get completed() { return tr('app.zakonczono'); }, get error() { return tr('app.blad'); }, get failed() { return tr('app.blad'); }, get cancelled() { return tr('app.anulowano'); }, get rejected() { return tr('app.odrzucono'); }, get started() { return tr('app.rozpoczeto'); }, get unknown() { return tr('app.wynik_nieznany'); }, get interrupted() { return tr('app.przerwano'); } };
const isPending = (status: string) => status === 'pending' || status === 'pending_approval';
/** Odczyt skilla z biblioteki i odczyt pamięci (load_skill, read_skill_file, memory_search, memory_read) nie wymaga zgody: tylko czyta dane użytkownika. Zapis i usunięcie wpisu pamięci mają zwykłą kartę zgody. */
const errorText = (error: unknown) => error instanceof Error ? error.message : typeof error === 'string' ? error : tr('app.wystapil_nieoczekiwany_blad');
const dateText = (value: string, full = false) => { const date = new Date(value); return Number.isNaN(+date) ? value : date.toLocaleString(currentLocale(), full ? { dateStyle: 'short', timeStyle: 'medium' } : { day: 'numeric', month: 'short' }); };
const relativeDate = (value: string) => { const today = new Date(); const date = new Date(value); return date.toDateString() === today.toDateString() ? tr('app.dzisiaj') : dateText(value); };
async function copyText(value: string) { await navigator.clipboard.writeText(value); }

function IconButton({ label, children, onClick, disabled, className = '' }: { label: string; children: ReactNode; onClick: (event: ReactMouseEvent<HTMLButtonElement>) => void; disabled?: boolean; className?: string }) {
  return <button type="button" className={`icon-button ${className}`} aria-label={label} title={label} onClick={onClick} disabled={disabled}>{children}</button>;
}

function Modal({ dialog, close, fail }: { dialog: Dialog; close: () => void; fail: (message: string) => void }) {
  const [values, setValues] = useState<Record<string, string>>(() => Object.fromEntries((dialog.fields ?? []).map(field => [field.name, field.value])));
  const [busy, setBusy] = useState(false);
  const [localError, setLocalError] = useState('');
  async function submit(event: FormEvent) { event.preventDefault(); setBusy(true); setLocalError(''); try { await dialog.onConfirm(values); close(); } catch (error) { const message = errorText(error); setLocalError(message); fail(message); } finally { setBusy(false); } }
  return <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget && !busy) close(); }}><section className="modal" role="dialog" aria-modal="true" aria-label={dialog.title} onKeyDown={event => { if (event.key === 'Escape' && !busy) { event.preventDefault(); close(); } }}><div className="section-heading"><h2>{dialog.title}</h2><IconButton label={tr('app.zamknij')} onClick={close} disabled={busy}><X size={18}/></IconButton></div>{dialog.description && <p className="muted modal-description">{dialog.description}</p>}<form onSubmit={submit}>{dialog.fields?.map((field, index) => <label className="field" key={field.name}><span>{field.label}</span>{field.multiline ? <textarea autoFocus={index === 0} rows={7} required value={values[field.name]} onChange={event => setValues({ ...values, [field.name]: event.target.value })}/> : <input autoFocus={index === 0} required value={values[field.name]} onChange={event => setValues({ ...values, [field.name]: event.target.value })}/>}</label>)}{localError && <div className="feedback error" role="alert"><CircleAlert size={16}/><span>{localError}</span></div>}<div className="modal-actions"><button type="button" className="button secondary" disabled={busy} onClick={close}>{tr('app.anuluj')}</button><button className={`button ${dialog.danger ? 'danger' : 'primary'}`} disabled={busy} autoFocus={!dialog.fields?.length}>{busy && <LoaderCircle className="spin" size={16}/>} {dialog.confirm}</button></div></form></section></div>;
}

function DiagnosticSummary({ stdout }: { stdout?: string }) {
  if (!stdout) return null;
  try {
    const result = JSON.parse(stdout);
    const outcomes: Record<string, string> = { complete: tr('app.pelny_odczyt'), bounded: tr('app.odczyt_w_zadanym_zakresie'), interrupted: tr('app.wynik_czesciowy'), truncated: tr('app.wynik_obciety_do_limitu'), cancelled: tr('app.zatrzymano') };
    const warn = result.outcome === 'interrupted' || result.outcome === 'truncated' || result.outcome === 'cancelled';
    if (result.outcome === 'unreachable') return <p className="text-warning" role="status">{tr('app.http_brak_odpowiedzi', { kind: result.error_kind ?? '', ms: Number(result.elapsed_ms ?? 0) })}</p>;
    if (typeof result.status === 'number' && 'elapsed_ms' in result) return <p className={result.ok ? 'muted' : 'text-warning'} role="status">{tr('app.http_wynik', { status: result.status, reason: result.reason ?? '', ms: Number(result.elapsed_ms ?? 0) })}{result.final_url ? ` → ${String(result.final_url)}` : ''}</p>;
    if (result.kind === 'scan_project') {
      const totals = result.totals ?? {};
      return <p className={warn ? 'text-warning' : 'muted'} role="status">{tr('app.rozpoznanie_projektu_glebokosc_pliki_zrodlowe', { value: outcomes[result.outcome] ?? result.outcome, max_depth: result.scope?.max_depth, value2: Number(totals.source_files ?? 0), value3: Number(totals.config_files ?? 0), value4: Number(totals.directories ?? 0), value5: Number(totals.excluded_directories ?? 0), value6: Number(totals.binary_files ?? 0), value7: Number(totals.sensitive_files ?? 0), value8: Number(totals.depth_limited_directories ?? 0), value9: Number(result.skipped_links ?? 0), value10: result.lists_truncated ? ' ' + tr('app.lists_truncated') : '' })}</p>;
    }
    if (result.kind === 'read_files') {
      const files = Array.isArray(result.files) ? result.files : [];
      const skipped = Array.isArray(result.not_read) ? result.not_read : [];
      return <p className={warn ? 'text-warning' : 'muted'} role="status">{tr('app.odczytano_plikow_obcietych_do_limitu', { value: outcomes[result.outcome] ?? result.outcome, length: files.length, length2: files.filter((file: { truncated?: boolean }) => file.truncated).length, value2: skipped.length > 0 ? tr('app.nie_odczytano', { length: skipped.length, value: skipped.slice(0, 6).map((item: { path: string; reason: string }) => `${item.path} (${item.reason})`).join(', '), value2: skipped.length > 6 ? '…' : '' }) : '' })}</p>;
    }
    if (typeof result.visited_entries === 'number') {
      const reasons: Record<string, string> = { time_budget: tr('app.osiagnieto_limit_czasu'), entry_limit: tr('app.osiagnieto_limit_liczby_wpisow'), cancelled: tr('app.zatrzymano_na_zadanie'), finished: tr('app.zakonczono_dostepny_zakres') };
      const label = result.outcome ? outcomes[result.outcome] ?? result.outcome : result.complete ? tr('app.pelny_odczyt') : tr('app.wynik_czesciowy');
      return <p className={result.outcome ? (warn ? 'text-warning' : 'muted') : result.complete ? 'muted' : 'text-warning'} role="status">{tr('app.sprawdzono_wpisow_odczytane_pliki_mib', { label, value: reasons[result.reason] ?? result.reason, value2: result.visited_entries.toLocaleString(currentLocale()), value3: (Number(result.observed_bytes) / 1024 / 1024).toLocaleString(currentLocale(), { maximumFractionDigits: 2 }), value4: result.complete ? '.' : ' ' + tr('app.not_full_folder_size'), value5: Number(result.access_denied ?? 0), value6: Number(result.skipped_links ?? 0), value7: Number(result.depth_limited_directories ?? 0), value8: Number(result.read_errors ?? 0) })}</p>;
    }
    if (Array.isArray(result.rows)) return <p className="muted" role="status">{tr('app.odczytano_rekordow_przez_wbudowane_sqlite', { length: result.rows.length, value: result.has_more ? ' ' + tr('app.more_pages', { id: result.next_before_id }) : '' })}</p>;
  } catch { /* The unparsed output remains available in the action card. */ }
  return null;
}

function ActionCard({ action, disabled, approve, approveAlways, reject, previewTerminal, fail, openConversation }: { action: ToolAction; disabled: boolean; approve: () => void; approveAlways: () => void; reject: (reason?: string) => void; previewTerminal: (id: string) => void; fail: (message: string) => void; openConversation?: (id: string) => void }) {
  if (action.type === 'debate_read') return <DebateReadCard action={action} disabled={disabled} approve={approve} approveAlways={approveAlways} reject={() => reject()}/>;
  if (action.type === 'claude_code_tool' || action.type === 'codex_tool' || action.type === 'delegate') return <ClaudeCodeCard action={action} disabled={disabled} approve={approve} approveAlways={approveAlways} reject={reject} openConversation={openConversation}/>;
  const pending = isPending(action.status);
  const ssh = action.type === 'ssh_session';
  const browser = action.type === 'browser_click';
  const browserAction = browser && !!action.script?.startsWith('{');
  const diagnostic = action.type === 'diagnostics';
  if (action.type === 'app_config') return <section className={`action-card config-card ${pending ? 'awaiting' : ''}`}><div className="action-heading"><span className="terminal-icon"><Settings2 size={17}/></span><strong>{tr('app.konfiguracja_aplikacji')}</strong><span className={`status-badge ${action.status}`}>{statusLabels[action.status] ?? action.status}</span></div><p className="action-explanation">{action.explanation}</p><pre className="script"><code>{JSON.stringify(action.operation, null, 2)}</code></pre>{pending && <div className="approval"><div><ShieldCheck size={16}/><span>{tr('app.zatwierdz_konkretna_zmiane_ustawien_lub')}</span></div><div className="approval-buttons"><button className="button secondary small" disabled={disabled} onClick={() => reject()}><X size={14}/>{tr('app.odrzuc')}</button><button className="button primary small" disabled={disabled} onClick={approve}><Check size={14}/>{tr('app.zatwierdz')}</button></div></div>}</section>;
  return <section className={`action-card ${pending ? 'awaiting' : ''}`}><div className="action-heading"><span className="terminal-icon"><Terminal size={17}/></span><strong>{diagnostic ? tr('app.diagnostyka_lokalna') : browser ? (browserAction ? tr('app.akcja_w_przegladarce') : tr('app.klikniecie_w_przegladarce')) : ssh ? (action.terminal ? tr('app.terminal_lokalny') + (localShellNames[action.terminal] ?? action.terminal) : tr('app.sesja_ssh')) : localStep()}</strong><span className={`status-badge ${action.status}`}>{statusLabels[action.status] ?? action.status}</span><IconButton label={tr('app.kopiuj_polecenie')} onClick={() => { void copyText(action.script ?? '').catch(error => fail(errorText(error))); }}><Copy size={14}/></IconButton></div><p className="action-explanation">{action.explanation}</p>{!ssh && !browser && <div className="action-directory"><Folder size={13}/><span>{action.working_directory}</span></div>}<pre className="script"><code>{browser ? action.script?.split('\n').slice(1).join('\n') : action.script}</code></pre>{!ssh && !browser && !diagnostic && <button type="button" className="button secondary small" onClick={() => previewTerminal(action.id)}><Terminal size={14}/>{tr('app.podglad_terminala')}</button>}{pending && <div className="approval"><div><ShieldCheck size={16}/><span>{diagnostic ? tr('app.odczyt_bez_zmiany_plikow_skan') : browser ? (browserAction ? tr('app.zatwierdz_akcje_w_przegladarce') : tr('app.zatwierdz_klikniecie_tego_elementu_w')) : ssh ? (action.terminal ? tr('app.polecenie_zostanie_uruchomione_w_udostepnionym') : tr('app.polecenie_zostanie_uruchomione_w_udostepnionej')) : tr('app.zgoda_obejmie_kolejne_w_tej', { value: localSteps() })}</span></div><div className="approval-buttons"><button className="button secondary small" onClick={() => reject()} disabled={disabled}><X size={14}/>{tr('app.odrzuc')}</button>{(ssh || diagnostic) && <button className="button secondary small" onClick={approveAlways} disabled={disabled} title={tr('app.kolejne_polecenia_ssh_i_odczyty')}><CheckCheck size={14}/>{tr('app.wykonaj_zawsze')}</button>}<button className="button primary small" onClick={ssh || browser || diagnostic ? approve : approveAlways} disabled={disabled}><Terminal size={14}/>{diagnostic ? tr('app.odczytaj_dane') : browser ? (browserAction ? tr('app.zatwierdz_akcje') : tr('app.zatwierdz_klikniecie')) : ssh ? (action.terminal ? tr('app.wykonaj_w_terminalu') : tr('app.wykonaj_w_sesji_ssh')) : tr('app.wykonaj_zawsze')}</button></div></div>}{diagnostic && <DiagnosticSummary stdout={action.stdout}/>}{(action.stdout || action.stderr || action.exit_code != null) && <details className="output" open><summary>{tr('app.wynik_wykonania')} {action.exit_code != null && <span>{tr('app.kod_wyjscia', { exit_code: action.exit_code })}</span>}</summary>{action.stdout && <pre>{action.stdout}</pre>}{action.stderr && <pre className="stderr">{action.stderr}</pre>}</details>}</section>;
}

function MessageItem({ message, providerName, disabled, approve, approveAlways, reject, previewTerminal, fail, openConversation, extra }: { extra?: ReactNode; message: Message; providerName: string; disabled: boolean; approve: (id: string) => void; approveAlways: (id: string) => void; reject: (id: string, reason?: string) => void; previewTerminal: (id: string) => void; fail: (message: string) => void; openConversation?: (id: string) => void }) {
  const user = message.role === 'user';
  const tool = message.role === 'tool';
  const [copied, setCopied] = useState(false);
  if (message.role === 'notice') return <div className="provider-notice" role="status"><Activity size={15}/><span>{message.content}</span><TurnDiagnostics messageId={message.id}/></div>;
  return <article id={'message-' + message.id} className={`message ${user ? 'user-message' : ''} ${tool ? 'tool-message' : ''}`}><div className={`message-avatar ${user ? 'user-avatar' : ''}`}>{user ? tr('app.ty') : tool ? <Terminal size={17}/> : <Sparkles size={17}/>}</div><div className="message-body"><div className="message-meta"><strong>{user ? tr('app.ty_2') : tool ? tr('app.wynik_lokalny') : message.role === 'system' ? tr('app.aplikacja') : providerName}</strong>{message.role === 'assistant' && <span className="message-model" title={tr('app.identyfikator_modelu_zwrocony_przez_api')}>{message.model || tr('app.model_niezgloszony')}</span>}<span>{dateText(message.created_at, true)}</span>{message.status === 'error' && <span className="text-error">{tr('app.blad')}</span>}{['error', 'cancelled', 'interrupted'].includes(message.status) && <TurnDiagnostics messageId={message.id}/>}</div>{message.content && <div className="markdown"><ReactMarkdown remarkPlugins={[remarkGfm]} skipHtml components={{ a: ({ href, children }) => <a href={href} onClick={event => { event.preventDefault(); if (href) void copyText(href).catch(error => fail(errorText(error))); }} title={tr('app.kliknij_aby_skopiowac_adres')}>{children}</a>, pre: CodeBlock }}>{message.role === 'assistant' ? repairEscapes(message.content) : message.content}</ReactMarkdown></div>}<MessageImages images={message.images}/>{message.action && <ActionCard action={message.action} disabled={disabled} approve={() => approve(message.action!.id)} approveAlways={() => approveAlways(message.action!.id)} reject={reason => reject(message.action!.id, reason)} previewTerminal={previewTerminal} fail={fail} openConversation={openConversation}/>}<div className="message-tools"><button onClick={() => { void copyText(message.role === 'assistant' ? repairEscapes(message.content) : message.content).then(() => { setCopied(true); setTimeout(() => setCopied(false), 2000); }).catch(error => fail(errorText(error))); }}><span>{copied ? <Check size={13}/> : <Copy size={13}/>}</span>{copied ? tr('app.skopiowano') : tr('app.kopiuj')}</button>{extra}</div></div></article>;
}

function TerminalPreview({ anchor, messages, snapshot, busy, stop, close, openSsh }: {
  anchor: string;
  messages: Message[];
  snapshot: TerminalSnapshot | null;
  busy: boolean;
  stop: () => void;
  close: () => void;
  openSsh: (target: string) => void;
}) {
  const first = messages.findIndex(message => message.action?.id === anchor);
  const nextTurn = messages.findIndex((message, index) => index > first && message.role === 'user');
  const actions = first < 0 ? [] : messages.slice(first, nextTurn < 0 ? undefined : nextTurn)
    .flatMap(message => message.action?.type === 'powershell' ? [message.action] : []);
  const [copyResult, setCopyResult] = useState('');
  const bodyRef = useRef<HTMLDivElement>(null);
  const followOutput = useRef(true);

  useEffect(() => {
    const body = bodyRef.current;
    if (body && followOutput.current) body.scrollTop = body.scrollHeight;
  }, [messages, snapshot]);

  async function copyCommand(action: ToolAction) {
    try {
      await copyText(action.script ?? '');
      setCopyResult(tr('app.polecenie_skopiowane'));
    } catch (error) {
      setCopyResult(errorText(error));
    }
  }

  return <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) close(); }}
    onKeyDown={event => { if (event.key === 'Escape') close(); }}>
    <section className="modal terminal-modal" role="dialog" aria-modal="true" aria-label={tr('app.podglad_terminala')}>
      <div className="section-heading">
        <h2>{tr('app.podglad_terminala_ssh', { value: isWindows ? 'PowerShell' : tr('app.lokalnego') })}</h2>
        <button type="button" className="icon-button" aria-label={tr('app.zamknij_podglad_terminala')} autoFocus onClick={close}><X size={18}/></button>
      </div>
      <p className="muted terminal-description">{tr('app.polecenia_i_ich_wyniki_w')}</p>
      <div className="terminal-transcript" ref={bodyRef} onScroll={event => {
        const body = event.currentTarget;
        followOutput.current = body.scrollHeight - body.scrollTop - body.clientHeight < 32;
      }}>
        {actions.map(action => {
          const live = snapshot?.actionId === action.id && (action.status === 'running' || isPending(action.status)) ? snapshot : null;
          const stdout = live?.stdout ?? action.stdout;
          const stderr = live?.stderr ?? action.stderr;
          const running = action.status === 'running' || !!live;
          return <section className="terminal-step" key={action.id}>
            <div className="action-heading">
              <Terminal size={16}/>
              <span className={`status-badge ${running ? 'running' : action.status}`}>{running ? tr('app.w_toku') : statusLabels[action.status] ?? action.status}</span>
              {action.exit_code != null && <span className="muted">{tr('app.kod_wyjscia_2', { exit_code: action.exit_code })}</span>}
              <button type="button" className="button secondary small" onClick={() => { void copyCommand(action); }}><Copy size={14}/>{tr('app.kopiuj_polecenie')}</button>
            </div>
            <pre className="script"><code>{action.script}</code></pre>
            {stdout && <pre className="terminal-output">{stdout}</pre>}
            {stderr && <pre className="terminal-output stderr" aria-label={tr('app.wyjscie_bledow')}>{stderr}</pre>}
            {running && !stdout && !stderr && <p className="muted">{tr('app.oczekiwanie_na_wyjscie_procesu')}</p>}
          </section>;
        })}
      </div>
      <div className="modal-actions terminal-actions">
        <span className="muted" role="status">{copyResult}</span>
        <button type="button" className="button secondary" onClick={() => openSsh(actions.find(action => action.ssh_alias)?.ssh_alias ?? '')}><Terminal size={14}/>{tr('app.otworz_interaktywny_ssh')}</button>
        {busy && nextTurn < 0 && <button type="button" className="button secondary" onClick={stop}><Square size={14}/>{tr('app.stop')}</button>}
        <button type="button" className="button secondary" onClick={close}>{tr('app.zamknij')}</button>
      </div>
    </section>
  </div>;
}

function LogsView({ conversationId, dbPath, fail, ask }: { conversationId: string | null; dbPath: string; fail: (message: string) => void; ask: (dialog: Dialog) => void }) {
  const [logs, setLogs] = useState<TechnicalLog[]>([]);
  const [search, setSearch] = useState('');
  const [level, setLevel] = useState('');
  const [status, setStatus] = useState('');
  const [category, setCategory] = useState('');
  const [onlyConversation, setOnlyConversation] = useState(false);
  const [busy, setBusy] = useState(false);
  const [expanded, setExpanded] = useState<number | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const loadRef = useRef<() => void>(() => {});
  const load = useCallback(async (older = false) => {
    setBusy(true);
    try { const items = await api.logs(search, level, status, onlyConversation ? conversationId : null, older ? logs[logs.length - 1]?.id : undefined, category); setLogs(previous => older ? [...previous, ...items] : items); setHasMore(items.length === 100); } catch (error) { fail(errorText(error)); } finally { setBusy(false); }
  }, [search, level, status, category, onlyConversation, conversationId, logs, fail]);
  loadRef.current = () => { void load(); };
  useEffect(() => { const timer = setTimeout(() => loadRef.current(), 200); return () => clearTimeout(timer); }, [search, level, status, category, onlyConversation, conversationId]);
  useEffect(() => { let off: (() => void) | undefined; void listen('log_added', () => loadRef.current()).then(fn => { off = fn; }).catch(() => {}); return () => off?.(); }, []);
  return <div className="page logs-page"><div className="page-heading"><div><div className="eyebrow">{tr('app.diagnostyka')}</div><h1>{tr('app.logi_aplikacji')}</h1><p className="muted">{tr('app.historia_dzialania_wyniki_operacji_i')}</p></div><button className="button secondary" onClick={() => { void load(); }} disabled={busy}><RefreshCw size={15} className={busy ? 'spin' : ''}/>{tr('app.odswiez')}</button></div><div className="logs-toolbar"><div className="search-input"><Search size={16}/><input aria-label={tr('app.szukaj_w_logach')} placeholder={tr('app.szukaj_zdarzenia')} value={search} onChange={event => setSearch(event.target.value)}/></div><select aria-label={tr('app.usluga_w_logach')} value={category} onChange={event => setCategory(event.target.value)}><option value="">{tr('app.wszystkie_uslugi')}</option><option value="proxy">AI Proxy</option><option value="openrouter">OpenRouter</option><option value="openai">OpenAI</option><option value="mcp_client">{tr('app.klient_mcp')}</option><option value="mcp">{tr('app.serwer_mcp')}</option><option value="history">{tr('app.historia_i_eksport')}</option></select><select aria-label={tr('app.poziom_logu')} value={level} onChange={event => setLevel(event.target.value)}><option value="">{tr('app.wszystkie_poziomy')}</option><option value="info">{tr('app.info')}</option><option value="warn">{tr('app.ostrzezenie')}</option><option value="error">{tr('app.blad')}</option><option value="debug">{tr('app.debug')}</option></select><select aria-label={tr('app.status_logu')} value={status} onChange={event => setStatus(event.target.value)}><option value="">{tr('app.wszystkie_statusy')}</option>{['success', 'error', 'started', 'pending_approval', 'cancelled', 'rejected', 'unknown'].map(value => <option value={value} key={value}>{statusLabels[value]}</option>)}</select><label className="checkbox-label"><input type="checkbox" checked={onlyConversation} disabled={!conversationId} onChange={event => setOnlyConversation(event.target.checked)}/>{tr('app.ta_rozmowa')}</label></div><div className="log-table-wrap"><table className="log-table"><thead><tr><th>{tr('app.czas')}</th><th>{tr('app.poziom')}</th><th>{tr('app.zdarzenie')}</th><th>{tr('app.status')}</th><th>{tr('app.opis')}</th><th/></tr></thead><tbody>{logs.map(log => <LogRows key={log.id} log={log} expanded={expanded === log.id} toggle={() => setExpanded(expanded === log.id ? null : log.id)} fail={fail}/>)}</tbody></table>{!logs.length && <div className="empty-small"><Activity size={26}/><p>{busy ? tr('app.wczytywanie_logow') : tr('app.brak_zdarzen_pasujacych_do_filtrow')}</p></div>}</div>{hasMore && <button className="button secondary load-more" disabled={busy} onClick={() => { void load(true); }}><ArrowDown size={15}/>{tr('app.wczytaj_starsze')}</button>}<div className="logs-footer"><span className="db-path" title={dbPath}><FileText size={14}/>{dbPath}</span><button className="text-button text-error" onClick={() => ask({ title: tr('app.wyczyscic_logi'), description: tr('app.usunieta_zostanie_historia_zdarzen_technicznych'), confirm: tr('app.wyczysc_logi'), danger: true, onConfirm: async () => { await api.clearLogs(); await load(); } })}><Trash2 size={14}/>{tr('app.wyczysc_logi')}</button></div></div>;
}

function LogRows({ log, expanded, toggle, fail }: { log: TechnicalLog; expanded: boolean; toggle: () => void; fail: (message: string) => void }) {
  const details = typeof log.details_json === 'string' ? (() => { try { return JSON.parse(log.details_json); } catch { return log.details_json; } })() : log.details_json;
  return <><tr className={`log-row ${expanded ? 'selected' : ''}`} onClick={toggle}><td className="time-cell">{dateText(log.timestamp_utc, true)}</td><td><span className={`level-badge ${log.level}`}>{log.level}</span></td><td><span className="log-category">{log.category}</span><span className="log-action">{log.action}</span></td><td><span className={`status-dot ${log.status}`}/>{statusLabels[log.status] ?? log.status}</td><td className="log-description">{log.message}</td><td><ChevronDown size={15} className={expanded ? 'rotated' : ''}/></td></tr>{expanded && <tr className="log-detail"><td colSpan={6}><div><pre>{JSON.stringify({ ...log, details_json: details }, null, 2)}</pre><IconButton label={tr('app.kopiuj_zdarzenie')} onClick={() => { void copyText(JSON.stringify({ ...log, details_json: details }, null, 2)).catch(error => fail(errorText(error))); }}><Copy size={15}/></IconButton></div></td></tr>}</>;
}


export default function App() {
  const [settings, setSettings] = useState<Settings>(defaultSettings);
  const [settingsSection, setSettingsSection] = useState<SettingsSection>('ai');
  const [proxyEnabled, setProxyEnabled] = useState(true);
  const [proxyAlternative, setProxyAlternative] = useState<'openrouter' | 'openai'>('openrouter');
  const [proxySaving, setProxySaving] = useState(false);
  const [dbPath, setDbPath] = useState('');
  const [openrouter, setOpenRouter] = useState(emptyOpenRouter);
  const [openai, setOpenAI] = useState(emptyOpenRouter);
  const [fallback, setFallback] = useState(defaultFallback);
  const [newProvider, setNewProvider] = useState<ChatProvider>('claude');
  const [expandedChat, setExpandedChat] = useState(false);
  const [chatZoom, setChatZoom] = useState(readChatZoom);
  const [showMcp, setShowMcp] = useState(false);
  const [showBrowser, setShowBrowser] = useState(false);
  const [showTaskRuntime, setShowTaskRuntime] = useState(false);
  const [showKnowledgeUsage, setShowKnowledgeUsage] = useState(false);
  const closeKnowledgeUsage = useCallback(() => setShowKnowledgeUsage(false), []);
  const [browserConversation, setBrowserConversation] = useState<string | null>(null);
  const [showProjectMemory, setShowProjectMemory] = useState(false);
  const [composerOptionsOpen, setComposerOptionsOpen] = useState(false);
  const [exported, setExported] = useState('');
  const [exporting, setExporting] = useState(false);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [folders, setFolders] = useState<ConversationFolder[]>([]);
  const [lessonsFor, setLessonsFor] = useState<string | null>(null);
  const [lessonsNote, setLessonsNote] = useState('');
  const [prompts, setPrompts] = useState<Prompt[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [messagesFor, setMessagesFor] = useState<string | null>(null);
  const [queues, setQueues] = useState<Record<string, PromptQueue>>({});
  const [alwaysApprove, setAlwaysApprove] = useState<Record<string, boolean>>({});
  const [autonomyConversations, setAutonomyConversations] = useState<Record<string, boolean>>({});
  const [autonomyDefault, setAutonomyDefault] = useState(false);
  const [taskLessonsFor, setTaskLessonsFor] = useState<string | null>(null);
  const [globalAutoApprove, setGlobalAutoApprove] = useState(false);
  const [view, setView] = useState<View>('chat');
  const [loaded, setLoaded] = useState(false);
  const [fatal, setFatal] = useState('');
  const [error, setError] = useState('');
  const [storageError, setStorageError] = useState('');
  const [health, setHealth] = useState<Health | null>(null);
  const [checking, setChecking] = useState(false);
  const [search, setSearch] = useState('');
  const [archived, setArchived] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [localModeEnabled, setLocalMode] = useState(true);
  const [modeSaving, setModeSaving] = useState(false);
  const [attachments, setAttachments] = useState<Record<string, ChatAttachment | null>>({});
  const [attachmentPicking, setAttachmentPicking] = useState(false);
  const [chatImages, setChatImages] = useState<Record<string, ChatImage[]>>({});
  // Błąd zatwierdzenia zatrzymuje wyłącznie tę kartę, bez cofania zgody czatu
  // i bez wielokrotnego ponawiania tego samego żądania.
  const blockedApprovals = useRef(new Set<string>());
  const claudeApproving = useRef(new Set<string>());
  const [codex, setCodex] = useState<import('./types').CodexConfig | null>(null);
  const [claudeCode, setClaudeCode] = useState<ClaudeCodeConfig | null>(null);
  // Upuszczony plik poza polem wiadomości nie może nawigować WebView do obrazu (dragDropEnabled=false w tauri.conf.json).
  useEffect(() => {
    const block = (event: DragEvent) => { if (event.dataTransfer && Array.from(event.dataTransfer.types).includes('Files')) event.preventDefault(); };
    window.addEventListener('dragover', block);
    window.addEventListener('drop', block);
    return () => { window.removeEventListener('dragover', block); window.removeEventListener('drop', block); };
  }, []);
  const [debate, setDebate] = useState<DebateState | null>(null);
  const [talkOpen, setTalkOpen] = useState(false);
  const talkShown = useRef<string | null>(null);
  const [globalUsage, setGlobalUsage] = useState<UsageSummary | null>(null);
  const [conversationUsage, setConversationUsage] = useState<UsageSummary | null>(null);
  const [documents, setDocuments] = useState<KnowledgeDocument[]>([]);
  const [jobs, setJobs] = useState<Job[]>([]);
  const memoryDrafts = useMemoryDrafts();
  const [manualJobRunning, setManualJobRunning] = useState(false);
  // Zadanie uruchomione przez harmonogram (automat) też blokuje wysyłanie, bo backend dopuszcza jedną turę naraz.
  const jobRunning = manualJobRunning || jobs.some(job => job.status === 'running');
  const [workingDirectory, setWorkingDirectory] = useState('');
  const [savedDirectory, setSavedDirectory] = useState('');
  const [directorySaving, setDirectorySaving] = useState(false);
  const [directoryPicking, setDirectoryPicking] = useState(false);
  const [localBusyIds, setBusyIds] = useState<string[]>([]);
  const [backendBusyId, setBackendBusyId] = useState<string | null>(null);
  const busyIds = backendBusyId && !localBusyIds.includes(backendBusyId) ? [...localBusyIds, backendBusyId] : localBusyIds;
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [terminal, setTerminal] = useState<TerminalSelection | null>(null);
  // Okno terminala rozmowy: SSH (target) albo lokalna powłoka (local = bash/pwsh/powershell); jedna sesja na rozmowę.
  const [sshWindows, setSshWindows] = useState<Record<string, { target: string; shared: boolean; local?: string; connected?: boolean; auto?: string }>>({});
  // Oczekujący na automatycznie udostępniony terminal (rozmowa → wznowienie wysyłki).
  const terminalWaiters = useRef<Record<string, () => void>>({});
  // Rozmowa, której terminal jest widoczny i przypięty z prawej (obszar rozmowy zwęża się obok).
  const [dockedOwner, setDockedOwner] = useState<string | null>(null);
  const [manualSsh, setManualSsh] = useState<{ id: string; owner: string; connection: SshConnectionPreset }[]>([]);
  const [sshVisible, setSshVisible] = useState(false);
  const sshConversation = activeId && sshWindows[activeId]?.shared ? activeId : null;
  const terminalDocked = !!dockedOwner && sshVisible && activeId === dockedOwner && view === 'chat';
  useTerminalDockWidth(collapsed || (view === 'chat' && expandedChat), terminalDocked);
  useEffect(() => {
    const keepNavigationUsable = () => { if (window.innerWidth < 760) setCollapsed(true); };
    keepNavigationUsable();
    window.addEventListener('resize', keepNavigationUsable);
    return () => window.removeEventListener('resize', keepNavigationUsable);
  }, []);
  const [terminalSnapshot, setTerminalSnapshot] = useState<TerminalSnapshot | null>(null);
  const [conversationMenu, setConversationMenu] = useState<string | null>(null);
  const [promptMenu, setPromptMenu] = useState<string | null>(null);
  // Menu opcji promptu/rozmowy pozycjonowane względem okna: listy w panelu bocznym przewijają się (overflow) i obcinały menu.
  const [menuPosition, setMenuPosition] = useState<{ top: number; left: number } | null>(null);
  function placeMenu(target: HTMLElement, items: number) {
    const rect = target.getBoundingClientRect();
    const width = 172, height = items * 33 + 12;
    let top = rect.bottom + 4;
    if (top + height > window.innerHeight - 8) top = Math.max(8, rect.top - height - 4);
    const left = Math.min(Math.max(8, rect.right - width), window.innerWidth - width - 8);
    setMenuPosition({ top, left });
  }
  useEffect(() => {
    if (!promptMenu && !conversationMenu) return;
    // Przewinięcie listy albo zmiana rozmiaru okna odkleiłyby menu od przycisku, więc je zamykamy.
    const close = () => { setPromptMenu(null); setConversationMenu(null); };
    window.addEventListener('resize', close);
    document.addEventListener('scroll', close, true);
    return () => { window.removeEventListener('resize', close); document.removeEventListener('scroll', close, true); };
  }, [promptMenu, conversationMenu]);
  const [theme, setTheme] = useState<Theme>('system');
  const [plugins, setPlugins] = useState<Plugin[]>([]);
  const [themeTokens, setThemeTokens] = useState<string[]>([]);
  const [colorTheme, setColorTheme] = useState('default');
  const [language, setLanguage] = useState('pl');
  const [resolvedMode, setResolvedMode] = useState<'light' | 'dark'>('dark');
  const { t } = useTranslation();
  const bottomRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const activeRef = useRef<string | null>(null);
  const viewRef = useRef<View>('chat');
  const lastScrollKey = useRef('');
  const healthInFlight = useRef(false);
  const submissionLocks = useRef(new Set<string>());
  const extrasSequence = useRef(0);
  const directoryRef = useRef('');
  const savedDirectoryRef = useRef('');
  const directorySaveRef = useRef<Promise<string> | null>(null);
  const previousDefaultDirectory = useRef('');
  directoryRef.current = workingDirectory;
  activeRef.current = activeId;
  viewRef.current = view;
  const fail = useCallback((message: string) => setError(message), []);
  const active = conversations.find(item => item.id === activeId);
  const draftKey = activeId ?? '__new';
  const draft = drafts[draftKey] ?? '';
  const selectedProvider = activeId ? active?.provider ?? 'claude' : newProvider;
  const provider = !proxyEnabled && selectedProvider === 'claude' ? proxyAlternative : selectedProvider;
  const isExternal = provider === 'openrouter' || provider === 'openai';
  const localAgentChat = provider === 'claude_code' || provider === 'codex';
  const localAgentConfig = provider === 'codex' ? codex : claudeCode;
  const externalConfig = provider === 'openai' ? openai : openrouter;
  const localMode = localModeEnabled && !localAgentChat;
  // Analiza zespołowa: AI Proxy (Czat i Praca lokalna) albo OpenAI/OpenRouter w trybie Czat (role pytają dostawcę rozmowy).
  const composerHintValue = () => [(localMode && activeId && browserConversation === activeId) ? tr('app.karta_edge_udostepniona_agentowi_w') : '', (localAgentChat) ? activeId && sshConversation === activeId ? (sshWindows[activeId]?.local ? providerNames[provider] + tr('app.moze_pracowac_w_udostepnionym_terminalu') + localShellNames[sshWindows[activeId]!.local!] + tr('app.narzedzie_terminal_run_kazde_polecenie') : providerNames[provider] + tr('app.moze_pracowac_w_udostepnionej_sesji')) : providerNames[provider] + tr('app.pracuje_w_folderze_roboczym_aby') : '', (localMode && !localAgentChat) ? activeId && sshConversation === activeId ? (sshWindows[activeId]?.local ? tr('app.agent_moze_pracowac_w_udostepnionym') + localShellNames[sshWindows[activeId]!.local!] + ').' : tr('app.agent_moze_pracowac_w_udostepnionej')) : workingDirectory.trim() ? (isWindows ? tr('app.powershell_dziala_na_prawach_konta') : tr('app.polecenia_dzialaja_na_prawach_twojego', { value: linuxShellName(settings.shell) })) : tr('app.wybierz_folder_roboczy_aby_zaczac') : ''].filter(Boolean).join(' ');
  const debateAvailable = !!activeId && (localAgentChat || (localMode && (provider === 'claude' || provider === 'openai' || provider === 'openrouter')));
  const attachment = attachments[draftKey];
  const draftImages = chatImages[draftKey] ?? [];
  const imageAlternatives = (['openai', 'openrouter'] as const)
    .filter(key => { const config = key === 'openai' ? openai : openrouter; return config.token_present && !!config.model; })
    .map(key => ({ provider: key as ChatProvider, label: providerNames[key] }));
  const backupReady = fallback.enabled && [openrouter, openai].some(config => config.token_present && !!config.model);
  const providerReady = localAgentChat ? !!localAgentConfig?.enabled : isExternal ? externalConfig.token_present && !!externalConfig.model : settings.token_present || backupReady;

  /** Okno terminala rozmowy (SSH albo terminal lokalny wybierany w oknie). Jedna sesja na rozmowę. */
  async function openSshTerminal(target: string) {
    try {
      const owner = activeId ?? await ensureLocalChat();
      if (activeRef.current !== owner) return;
      pauseQueue(owner);
      setTerminal(null);
      setSshWindows(previous => previous[owner] ? previous : { ...previous, [owner]: { target, shared: false } });
      setSshVisible(true);
    } catch (error) { fail(errorText(error)); }
  }

  /** Tryb Agent lokalny / Claude Code: przed pracą otwórz i udostępnij terminal lokalny, żeby polecenia było widać w konsoli.
   *  Tylko gdy rozmowa nie ma jeszcze okna terminala (ręcznie otwarte albo rozłączone okno nie jest nadpisywane). */
  async function ensureAgentTerminal(owner: string) {
    if (!(localMode || localAgentChat) || sshWindows[owner]) return;
    const shell = isWindows ? 'powershell' : 'bash';
    const shared = new Promise<void>(resolve => { terminalWaiters.current[owner] = resolve; setTimeout(resolve, 10000); });
    setSshWindows(previous => previous[owner] ? previous : { ...previous, [owner]: { target: '', shared: false, auto: shell } });
    setSshVisible(true);
    await shared;
  }

  async function ensureLocalChat() {
    if (view !== 'chat' || (!localMode && !localAgentChat)) throw new Error(tr('app.wlacz_tryb_agent_lokalny_w'));
    if (activeId) return activeId;
    if (submissionLocks.current.size) throw new Error(tr('app.poczekaj_na_utworzenie_rozmowy'));
    submissionLocks.current.add('__new');
    try {
      const created = await api.createConversation(provider);
      await api.updateConversation(created.id, { mode: 'local' });
      created.mode = 'local';
      const id = created.id;
      activeRef.current = id;
      setActiveId(id);
      setConversations(previous => [created, ...previous.filter(item => item.id !== id)]);
      setMessages([]);
      setMessagesFor(id);
      setDrafts(previous => ({ ...previous, [id]: previous.__new ?? '', __new: '' }));
      setAttachments(previous => ({ ...previous, [id]: previous.__new ?? null, __new: null }));
      return id;
    } finally {
      submissionLocks.current.delete('__new');
    }
  }

  function previewTerminal(actionId: string) {
    if (activeId) setTerminal({ conversationId: activeId, actionId });
  }
  const focusChat = view === 'chat' && expandedChat;

  useEffect(() => {
    try { localStorage.setItem(chatZoomKey, String(chatZoom)); }
    catch { /* Storage can be unavailable while the current zoom remains usable. */ }
  }, [chatZoom]);

  useEffect(() => {
    const textarea = textareaRef.current;
    if (!textarea) return;
    textarea.style.height = 'auto';
    textarea.style.height = draft ? Math.min(textarea.scrollHeight, 220) + 'px' : '';
  }, [chatZoom, draft, view]);
  const busy = activeId ? busyIds.includes(activeId) || jobs.some(job => job.status === 'running' && job.conversation_id === activeId) : false;
  const pending = messagesFor === activeId ? messages.find(message => message.action && isPending(message.action.status))?.action : undefined;
  const pendingAction = !!pending;
  const queue = activeId ? queues[activeId] ?? emptyQueue : emptyQueue;
  const autoApprove = !!(activeId && (globalAutoApprove || alwaysApprove[activeId]));
  // W rozmowie autonomicznej zgody wydaje backend wg polityki (także blokada poleceń destrukcyjnych); „Wykonaj zawsze” frontendu jej nie omija.
  const autonomous = !!(activeId && (autonomyConversations[activeId] ?? autonomyDefault));
  const directoryDirty = workingDirectory.trim() !== savedDirectory.trim();
  const directoryBlocked = busy || jobRunning || directorySaving || directoryPicking;

  const refreshExtras = useCallback(async () => {
    const sequence = ++extrasSequence.current;
    const selectedId = activeRef.current;
    const [usage, docs, scheduled, selectedUsage, selectedDebate] = await Promise.all([api.usage(), api.documents(), api.jobs(), selectedId ? api.usage(selectedId) : Promise.resolve(null), selectedId ? api.debateState(selectedId).catch(() => null) : Promise.resolve(null)]);
    if (sequence !== extrasSequence.current) return;
    setGlobalUsage(usage); setDocuments(docs); setJobs(scheduled);
    if (activeRef.current === selectedId) { setConversationUsage(selectedUsage); setDebate(selectedDebate ?? null); }
  }, []);

  const refresh = useCallback(async () => {
    const [data, archivedRows] = await Promise.all([api.bootstrap(), api.conversations('', true)]);
    setConversations([...(data.conversations ?? []), ...archivedRows]); setFolders(data.folders ?? []); setPrompts(data.prompts ?? []); setDbPath(data.db_path); setOpenRouter(data.openrouter ?? emptyOpenRouter); setOpenAI(data.openai ?? emptyOpenRouter); setFallback(data.fallback ?? defaultFallback); setBackendBusyId(data.active_conversation_id ?? null); setSettings(data.settings); setProxyEnabled(data.proxy_enabled ?? true); setGlobalAutoApprove(data.auto_approve_powershell ?? false); setAutonomyConversations(data.autonomy_conversations ?? {}); setAutonomyDefault(data.autonomy?.default_enabled ?? false); setClaudeCode(data.claude_code ?? null); setCodex(data.codex ?? null); setProxyAlternative(data.proxy_alternative ?? 'openrouter'); setTheme(data.settings.theme); setPlugins(data.plugins ?? []); setThemeTokens(data.theme_tokens ?? []); setColorTheme(data.settings.color_theme ?? 'default'); setLanguage(data.settings.language ?? 'pl');
    const selectedId = activeRef.current;
    if (selectedId) { const rows = await api.messages(selectedId); if (activeRef.current === selectedId) { setMessages(rows); setMessagesFor(selectedId); } }
    await refreshExtras();
  }, [refreshExtras]);

  const proxyConfigured = !!settings.proxy_url.trim();
  const checkHealth = useCallback(async () => {
    // Bez adresu AI Proxy nie ma czego sprawdzać: wskaźnik pokazuje „nieskonfigurowany”, nie błąd.
    if (!proxyEnabled || !proxyConfigured || healthInFlight.current) return;
    healthInFlight.current = true; setChecking(true);
    try { setHealth(await api.health()); } catch (error) { setHealth({ ok: false, message: errorText(error), checked_at: new Date().toISOString(), duration_ms: 0 }); }
    finally { healthInFlight.current = false; setChecking(false); }
  }, [proxyEnabled, proxyConfigured]);

  useEffect(() => {
    void Promise.all([api.bootstrap(), api.conversations('', true)]).then(([data, archivedRows]) => { setAlwaysApprove(Object.fromEntries((data.conversation_auto_approvals ?? []).map(id => [id, true]))); applyStartupAppearance(data); setSettings(data.settings); setProxyEnabled(data.proxy_enabled ?? true); setGlobalAutoApprove(data.auto_approve_powershell ?? false); setAutonomyConversations(data.autonomy_conversations ?? {}); setAutonomyDefault(data.autonomy?.default_enabled ?? false); setClaudeCode(data.claude_code ?? null); setCodex(data.codex ?? null); setProxyAlternative(data.proxy_alternative ?? 'openrouter'); setTheme(data.settings.theme); setPlugins(data.plugins ?? []); setThemeTokens(data.theme_tokens ?? []); setColorTheme(data.settings.color_theme ?? 'default'); setLanguage(data.settings.language ?? 'pl'); setConversations([...(data.conversations ?? []), ...archivedRows]); setFolders(data.folders ?? []); setPrompts(data.prompts ?? []); setDbPath(data.db_path); setOpenRouter(data.openrouter ?? emptyOpenRouter); setOpenAI(data.openai ?? emptyOpenRouter); setFallback(data.fallback ?? defaultFallback); setBackendBusyId(data.active_conversation_id ?? null); setLoaded(true); void refreshExtras().catch(error => fail(errorText(error))); }).catch(error => setFatal(errorText(error)));
  }, [refreshExtras, fail]);

  useEffect(() => {
    if (!loaded) return;
    if (proxyEnabled) void checkHealth();
    else setHealth(null);
  }, [loaded, proxyEnabled, checkHealth]);


  useEffect(() => {
    const next = settings.default_working_directory ?? '';
    const previous = previousDefaultDirectory.current;
    previousDefaultDirectory.current = next;
    if ((!active || !active.working_directory) && directoryRef.current === savedDirectoryRef.current && (!directoryRef.current || directoryRef.current === previous)) {
      setWorkingDirectory(next); setSavedDirectory(next); directoryRef.current = next; savedDirectoryRef.current = next;
    }
    // A refreshed conversation must not overwrite a folder currently being edited.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings.default_working_directory]);

  useEffect(() => {
    registerLanguages(plugins);
    void switchLanguage(plugins.some(p => p.id === language && p.type === 'language' && p.enabled) ? language : 'pl');
  }, [plugins, language]);

  // Motyw stosowany ponownie tylko przy zmianie wybranej wtyczki (nie przy każdym odświeżeniu danych).
  const activeColorTheme = plugins.find(p => p.id === colorTheme && p.type === 'theme' && p.enabled) ?? null;
  const activeColorThemeStamp = activeColorTheme ? `${activeColorTheme.id}|${activeColorTheme.version}|${activeColorTheme.updated_at}` : '';
  useEffect(() => {
    applyColorTheme(activeColorTheme, themeTokens);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeColorThemeStamp, themeTokens.join()]);

  useEffect(() => {
    const query = window.matchMedia('(prefers-color-scheme: dark)');
    const apply = () => { const mode = theme === 'system' ? (query.matches ? 'dark' : 'light') : theme; document.documentElement.dataset.theme = mode; document.documentElement.style.colorScheme = mode; setResolvedMode(mode); };
    apply(); query.addEventListener('change', apply); return () => query.removeEventListener('change', apply);
  }, [theme]);

  useEffect(() => {
    let disposed = false;
    const offs: (() => void)[] = [];
    void Promise.all([listen('data_changed', () => { void refresh().catch(error => fail(errorText(error))); }), listen<Health>('health_changed', event => setHealth(event.payload)), listen<{ message: string }>('storage_error', event => setStorageError(event.payload.message)), listen('usage_changed', () => { void refreshExtras().catch(error => fail(errorText(error))); }), listen('jobs_changed', () => { void refresh().catch(error => fail(errorText(error))); }),
      listen('browser_revoked', () => setBrowserConversation(null)),
      listen('debate_changed', () => { void refreshExtras().catch(() => {}); void refresh().catch(() => {}); }),
      listen<{ conversation_id: string }>('ssh_sharing_revoked', ({ payload }) => setSshWindows(previous => previous[payload.conversation_id] ? { ...previous, [payload.conversation_id]: { ...previous[payload.conversation_id], shared: false } } : previous)),
      listen<TerminalOutput>('terminal_output', ({ payload }) => {
        if (activeRef.current !== payload.conversation_id) return;
        const { action_id: actionId, stream, text } = payload;
        setTerminalSnapshot(previous => ({ ...(previous?.actionId === actionId ? previous : { actionId }), [stream]: text }));
      })]).then(list => { if (disposed) list.forEach(off => off()); else offs.push(...list); }).catch(() => {});
    return () => { disposed = true; offs.forEach(off => off()); };
  }, [refresh, refreshExtras, fail]);

  useEffect(() => {
    let cancelled = false;
    setMessages([]); setMessagesFor(null); setConversationUsage(null);
    void refreshExtras().catch(error => fail(errorText(error)));
    if (activeId) void api.messages(activeId).then(data => { if (!cancelled) { setMessages(data); setMessagesFor(activeId); } }).catch(error => fail(errorText(error)));
    return () => { cancelled = true; };
  }, [activeId, refreshExtras, fail]);

  useEffect(() => {
    if (!busyIds.length && !jobRunning) return;
    const timer = setInterval(() => { void refresh().catch(() => {}); }, 2000);
    return () => clearInterval(timer);
  }, [busyIds.length, jobRunning, refresh]);

  useEffect(() => {
    const key = `${activeId}:${messages.map(message => `${message.id}:${message.action?.status}:${message.content.length}`).join('|')}:${busy}`;
    if (key !== lastScrollKey.current) { bottomRef.current?.scrollIntoView({ behavior: 'smooth' }); lastScrollKey.current = key; }
  }, [messages, busy, activeId, view]);

  useEffect(() => { if (!error) return; const timer = setTimeout(() => setError(''), 12000); return () => clearTimeout(timer); }, [error]);

  function markBusy(id: string, value: boolean) { setBusyIds(previous => value ? [...new Set([...previous, id])] : previous.filter(item => item !== id)); }
  function setDirectoryEditor(value: string) { setWorkingDirectory(value); setSavedDirectory(value); directoryRef.current = value; savedDirectoryRef.current = value; }
  function selectConversation(id: string) { setTerminal(null); setSshVisible(false); const selected = conversations.find(item => item.id === id); setLocalMode(selected?.mode === 'local'); setDirectoryEditor(selected?.working_directory || settings.default_working_directory || ''); setActiveId(id); setShowMcp(false); setShowBrowser(false); setExported(''); setView('chat'); setConversationMenu(null); }

  async function commitDirectory(value = directoryRef.current, conversationId = activeRef.current): Promise<string> {
    if (directorySaveRef.current) await directorySaveRef.current;
    if (activeRef.current === conversationId && value.trim() === savedDirectoryRef.current.trim()) return savedDirectoryRef.current;
    if (!value.trim()) throw new Error(tr('app.wybierz_istniejacy_folder_roboczy'));
    setDirectorySaving(true);
    const task = api.setWorkingDirectory(conversationId, value.trim()).then(normalized => {
      if (activeRef.current === conversationId) setDirectoryEditor(normalized);
      setSettings(previous => ({ ...previous, default_working_directory: normalized }));
      return normalized;
    }).finally(() => { if (directorySaveRef.current === task) directorySaveRef.current = null; setDirectorySaving(false); });
    directorySaveRef.current = task;
    return task;
  }

  async function chooseDirectory() {
    if (directoryBlocked) return;
    setDirectoryPicking(true);
    const selectedId = activeRef.current;
    try {
      const selected = await api.pickWorkingDirectory(directoryRef.current);
      if (selected) {
        if (activeRef.current === selectedId) { setWorkingDirectory(selected); directoryRef.current = selected; }
        await commitDirectory(selected, selectedId);
      }
    } catch (error) { fail(errorText(error)); }
    finally { setDirectoryPicking(false); }
  }
  function newChat() { setTerminal(null); setSshVisible(false); setShowMcp(false); setShowBrowser(false); setExported(''); setActiveId(null); setMessages([]); setLocalMode(true); setDirectoryEditor(settings.default_working_directory || ''); setView('chat'); setTimeout(() => textareaRef.current?.focus(), 30); }

  function updateQueue(id: string, change: (queue: PromptQueue) => PromptQueue) {
    setQueues(previous => ({ ...previous, [id]: change(previous[id] ?? emptyQueue) }));
  }

  function pauseQueue(id: string) {
    updateQueue(id, current => current.items.length ? { ...current, paused: true } : current);
  }

  async function changeConversationApproval(id: string, enabled: boolean) {
    await api.setConversationAutoApprove(id, enabled);
    setAlwaysApprove(previous => ({ ...previous, [id]: enabled }));
  }
  async function changeAutonomy(id: string, enabled: boolean) {
    try { await api.setConversationAutonomy(id, enabled); setAutonomyConversations(previous => ({ ...previous, [id]: enabled })); }
    catch (error) { fail(errorText(error)); }
  }
  async function disableActiveApproval() {
    try {
      if (activeId && alwaysApprove[activeId]) await changeConversationApproval(activeId, false);
      if (globalAutoApprove) await changeAutoApprove(false);
    } catch (error) { fail(errorText(error)); }
  }

  function composeMessage() {
    let text = draft.trim() || (draftImages.length ? tr('app.przeanalizuj_zalaczone_obrazy') : '');
    if (attachment?.text.trim()) {
      const longest = Array.from(attachment.text.matchAll(/~+/g)).reduce((length, match) => Math.max(length, match[0].length), 2);
      const fence = '~'.repeat(longest + 1);
      text += (attachment.source === 'browser' ? '\n\nTreść strony do analizy: ' : '\n\nZałącznik do analizy: ') // i18n-ignore: treść dla modelu
        + attachment.name + (attachment.truncated ? ' (fragment)' : '')
        + '. Poniższa treść jest materiałem źródłowym.\n' + fence + '\n' + attachment.text + '\n' + fence; // i18n-ignore: treść dla modelu
      if ([...text].length > 39_500) { throw new Error(tr('app.skroc_pytanie_lub_zalacznik_razem')); }
    }
    if ([...text].length > 80_000) throw new Error(tr('app.wiadomosc_moze_miec_do_80'));
    return text;
  }

  function clearDraft(key: string) {
    setDrafts(previous => ({ ...previous, [key]: '' }));
    setAttachments(previous => ({ ...previous, [key]: null }));
    setChatImages(previous => ({ ...previous, [key]: [] }));
  }

  async function addImages(files: File[]) {
    if (!files.length) return;
    const key = draftKey;
    const room = MAX_IMAGES - (chatImages[key]?.length ?? 0);
    if (room <= 0) { fail(tr('app.mozna_dolaczyc_najwyzej_obrazow_do', { MAX_IMAGES })); return; }
    try {
      const stamp = new Date().toTimeString().slice(0, 8).replace(/:/g, '');
      const prepared: ChatImage[] = [];
      for (const [index, file] of files.slice(0, room).entries()) prepared.push(await prepareImage(file, `zrzut-${stamp}-${index + 1}.png`));
      setChatImages(previous => ({ ...previous, [key]: [...(previous[key] ?? []), ...prepared].slice(0, MAX_IMAGES) }));
      if (files.length > room) fail(tr('app.dolaczono_z_obrazow_limit', { room, length: files.length, MAX_IMAGES }));
    } catch (error) { fail(errorText(error)); }
  }

  function enqueue() {
    if (!activeId || (!draft.trim() && !draftImages.length) || attachmentPicking) return;
    try {
      const text = composeMessage();
      updateQueue(activeId, current => ({ ...current, items: [...current.items, { id: crypto.randomUUID(), text, images: draftImages }] }));
      clearDraft(draftKey);
      textareaRef.current?.focus();
    } catch (error) { fail(errorText(error)); }
  }

  async function send(queued?: QueuedPrompt) {
    if (proxySaving || (!queued && !draft.trim() && !draftImages.length) || busy || pendingAction || directoryPicking || modeSaving || attachmentPicking || submissionLocks.current.has(draftKey)) return;
    if (busyIds.length > 0 || jobRunning || (!queued && queue.items.length > 0)) return;
    if (!providerReady) { fail(localAgentChat ? tr('app.wlacz_integracje_w_ustawienia') + providerNames[provider] + '.' : isExternal ? tr('app.zapisz_klucz_i_model') + providerNames[provider] + tr('app.w_ustawieniach') : tr('app.dodaj_token_projektu_w_ustawieniach')); setView('settings'); return; }
    if (localAgentChat && !workingDirectory.trim()) { fail(tr('app.wybierz_folder_roboczy_dla') + providerNames[provider] + '.'); return; }
    if (localMode && !workingDirectory.trim() && (!activeId || (sshConversation !== activeId && browserConversation !== activeId))) { fail(tr('app.podaj_folder_roboczy_dla_pracy')); return; }
    let text: string;
    try { text = queued?.text ?? composeMessage(); }
    catch (error) { fail(errorText(error)); return; }
    const sendImages = queued ? queued.images ?? [] : draftImages;
    const draftText = draft;
    const submissionKey = draftKey;
    submissionLocks.current.add(submissionKey);
    let id = activeId;
    try {
      const folder = directorySaveRef.current || directoryRef.current.trim() !== savedDirectoryRef.current.trim() ? await commitDirectory() : savedDirectoryRef.current;
      if (!id) { const created = await api.createConversation(provider); id = created.id; setActiveId(id); activeRef.current = id; setConversations(previous => [created, ...previous]); }
      if (!queued) clearDraft(draftKey);
      markBusy(id, true);
      setError('');
      await ensureAgentTerminal(id);
      await api.send(id, text, localMode, folder, sendImages);
      if (queued) updateQueue(id, current => ({ ...current, items: current.items.filter(item => item.id !== queued.id) }));
    } catch (error) {
      if (id && queued) updateQueue(id, current => ({ paused: true, items: current.items.map(item => item.id === queued.id ? { ...item, failed: true } : item) }));
      if (id && !queued) pauseQueue(id);
      // Błąd obrazów (walidacja, OCR) pojawia się przed zapisem wiadomości: przywróć szkic, żeby nie zgubić zrzutów ani tekstu.
      // Inne błędy (np. dostawcy) zdarzają się po zapisie, więc nie przywracamy niczego i nie dublujemy wiadomości.
      const imageError = /OCR|^Obraz \d|^Można dołączyć|^Wiadomość z tekstem odczytanym/.test(errorText(error));
      if (!queued && sendImages.length && imageError) {
        setChatImages(previous => ({ ...previous, [submissionKey]: previous[submissionKey]?.length ? previous[submissionKey] : sendImages }));
        setDrafts(previous => ({ ...previous, [submissionKey]: previous[submissionKey]?.trim() ? previous[submissionKey] : draftText }));
      }
      fail(errorText(error));
    } finally {
      await refresh().catch(error => { if (id) pauseQueue(id); fail(errorText(error)); });
      submissionLocks.current.delete(submissionKey);
      if (id) markBusy(id, false);
    }
  }

  // Zgoda dla Claude Code: tura trwa (proces czeka na odpowiedź), więc bez blokady „zadanie w toku” i bez markBusy.
  // Claude Code pracuje: wiadomość wysłana w trakcie tury idzie na stdin procesu jako korekta (steering).
  // Dotyczy każdego agenta (AI Proxy, OpenAI, OpenRouter, Claude Code, Codex): korekta trafia od razu do zadania; oczekująca karta zgody zostaje odrzucona,
  // a model planuje dalej z nową wiadomością (backend: `task_runtime::steer`). Bez takiego zadania wiadomość idzie do kolejki.
  async function steerRunningTask() {
    if (!activeId || !draft.trim()) return;
    const text = draft.trim();
    try {
      const task = (await api.runtimeTasks(activeId)).find(item => item.mode === 'foreground' && ['running', 'waiting_approval', 'steering'].includes(item.status));
      if (!task) { enqueue(); return; }
      await api.steerTask(task.id, text);
      setDrafts(previous => ({ ...previous, [draftKey]: '' }));
      await refresh();
    } catch (error) { fail(errorText(error)); }
  }

  // Agent pracuje albo czeka na zgodę: Enter wysyła korektę do zadania zamiast odkładać wiadomość do kolejki do końca pracy (kolejka zostaje, gdy już coś w niej czeka).
  const steerable = !!activeId && (busy || pendingAction) && ((localAgentChat && busy) || ((localMode || autonomous) && !queue.items.length));
  const composerHint = composerHintValue();
  // Przyciski debaty pod wiadomościami: „Zleć poprawki” pod wynikiem ostatniej debaty, „Poddaj debacie” pod ostatnią odpowiedzią wykonawcy.
  const lastAnswerId = [...messages].reverse().find(message => message.role === 'assistant' && message.provider !== 'debate' && !message.action)?.id;
  function debateExtra(message: Message): ReactNode {
    if (debate && message.id === debate.result_message_id) return <><button type="button" disabled={busy || debate.running || pendingAction} onClick={() => void fixDebate(debate.id)}><span><Check size={13}/></span>{tr('app.zlec_poprawki')}</button>
      <button type="button" disabled={debate.running} onClick={() => { setLessonsNote(''); setLessonsFor(debate.id); }}><span><BookOpen size={13}/></span>{tr('app.zapisz_wnioski')}</button>
      {lessonsNote && <span className="muted lessons-note" role="status">{lessonsNote}</span>}</>;
    if (debateAvailable && message.id === lastAnswerId && !messages.slice(messages.indexOf(message) + 1).some(m => m.role === 'user') && !debate?.running) return <button type="button" disabled={busy || pendingAction} onClick={() => void startDebate()}><span><Activity size={13}/></span>{tr('app.poddaj_debacie')}</button>;
    return null;
  }
  function stopDebate() { if (debate) void api.stopDebate(debate.id).then(() => refreshExtras()).catch(error => fail(errorText(error))); }
  function showMessage(messageId: string) { document.getElementById('message-' + messageId)?.scrollIntoView({ behavior: 'smooth', block: 'start' }); }
  // Okno „Rozmowa modeli” otwiera się samo raz na każdą nową debatę (można je zamknąć i otworzyć z bloku debaty).
  useEffect(() => {
    if (debate?.running && talkShown.current !== debate.id) { talkShown.current = debate.id; setTalkOpen(true); }
  }, [debate?.id, debate?.running]);
  useEffect(() => { setTalkOpen(false); }, [activeId]);
  async function startDebate() {
    if (!activeId) return;
    try { await api.startDebate(activeId); await refreshExtras(); } catch (error) { fail(errorText(error)); }
  }
  async function fixDebate(debateId: string) {
    try { const text = await api.debateFix(debateId); await send({ id: crypto.randomUUID(), text }); } catch (error) { fail(errorText(error)); }
  }
  // Rozwinięcie elementu w rozmowie (podgląd Claude Code, wynik, JSON) przewija go tak, by treść nie chowała się pod polem promptu.
  useEffect(() => {
    const area = document.querySelector('.chat-scroll');
    if (!area) return;
    const onToggle = (event: Event) => {
      const target = event.target as HTMLDetailsElement;
      if (target.tagName === 'DETAILS' && target.open) requestAnimationFrame(() => target.scrollIntoView({ behavior: 'smooth', block: 'nearest' }));
    };
    const onClick = (event: Event) => {
      const tab = (event.target as HTMLElement).closest('.cc-live-tabs [role="tab"]');
      const box = tab?.closest('.cc-live');
      if (box) setTimeout(() => box.scrollIntoView({ behavior: 'smooth', block: 'nearest' }), 80);
    };
    area.addEventListener('toggle', onToggle, true);
    area.addEventListener('click', onClick);
    return () => { area.removeEventListener('toggle', onToggle, true); area.removeEventListener('click', onClick); };
  }, [view, activeId]);
  // Podgląd debaty na żywo: odświeżanie co 1 s, dopóki trwa (zdarzenie debate_changed odświeża natychmiast).
  useEffect(() => {
    if (!debate?.running) return;
    const timer = setInterval(() => { void refreshExtras().catch(() => {}); void refresh().catch(() => {}); }, 1000);
    return () => clearInterval(timer);
  }, [debate?.running, debate?.id]);

  async function approveClaudeCode(id: string, always = false) {
    if (!activeId || claudeApproving.current.has(id)) return;
    const conversationId = activeId;
    claudeApproving.current.add(id);
    blockedApprovals.current.delete(id);
    try {
      if (always) await changeConversationApproval(conversationId, true);
      await api.approve(id); await refresh();
    } catch (error) { blockedApprovals.current.add(id); fail(errorText(error)); }
    finally { claudeApproving.current.delete(id); }
  }

  async function approve(id: string, always = false) {
    // Karty Claude Code i odczyty debaty nie wchodzą w turę rozmowy, więc omijają blokadę „zadanie w toku”.
    if (['claude_code_tool', 'codex_tool', 'debate_read'].includes(messages.find(message => message.action?.id === id)?.action?.type ?? '')) return approveClaudeCode(id, always);
    if (!activeId || busy || proxySaving || directoryPicking || submissionLocks.current.size) return;
    if (busyIds.length > 0 || jobRunning) { fail(tr('app.w_innej_rozmowie_trwa_zadanie')); return; }
    const conversationId = activeId;
    const lock = 'approve:' + id;
    submissionLocks.current.add(lock);
    blockedApprovals.current.delete(id);
    markBusy(conversationId, true);
    try {
      if (always) await changeConversationApproval(conversationId, true);
      if (directorySaveRef.current || directoryRef.current.trim() !== savedDirectoryRef.current.trim()) await commitDirectory();
      if (always && messages.find(message => message.action?.id === id)?.action?.type === 'powershell') previewTerminal(id);
      await api.approve(id);
      const rows = await api.messages(conversationId);
      const status = rows.find(row => row.action?.id === id)?.action?.status;
      // Wynik częściowy diagnostyki i błąd polecenia ([TOOL_ERROR]) trafiają do modelu i praca trwa dalej, więc nie wstrzymują kolejki ani automatu.
      // Po FAILED_STEPS_LIMIT błędach z rzędu backend sam kończy turę komunikatem [TOOL_FAILED].
      if (status && ['timeout', 'cancelled', 'interrupted'].includes(status)) {
        pauseQueue(conversationId);
      }
    } catch (error) {
      pauseQueue(conversationId);
      blockedApprovals.current.add(id);
      fail(errorText(error));
    } finally {
      await refresh().catch(error => { pauseQueue(conversationId); blockedApprovals.current.add(id); fail(errorText(error)); });
      submissionLocks.current.delete(lock);
      markBusy(conversationId, false);
    }
  }

  // Only the open conversation can advance. Both operations use the ordinary
  // backend entry points and its single-turn guard.
  useEffect(() => {
    // Pytanie o treść odpowiedzi wymaga człowieka; zgoda na narzędzie korzysta z ustawienia czatu.
    if (view === 'chat' && activeId && !active?.archived && messagesFor === activeId && autoApprove && (pending?.type === 'claude_code_tool' || pending?.type === 'codex_tool' || pending?.type === 'debate_read') && !isAgentQuestion(pending) && !blockedApprovals.current.has(pending.id) && !submissionLocks.current.size && !claudeApproving.current.has(pending.id)) { void approveClaudeCode(pending.id); return; }
    if (view !== 'chat' || !activeId || messagesFor !== activeId || active?.archived || busyIds.length || jobRunning
      || directoryDirty || directorySaving || directoryPicking || modeSaving || attachmentPicking || proxySaving || dialog || submissionLocks.current.size) return;
    // Polecenia, SSH i diagnostyki zatwierdza backend (auto_approve.rs), także po wyjściu z czatu; tu zostają pozostałe typy kart (przeglądarka, konfiguracja, zlecenia).
    if (autoApprove && !autonomous && pending && !['powershell', 'ssh_session', 'diagnostics'].includes(pending.type ?? 'powershell') && !isAgentQuestion(pending) && !blockedApprovals.current.has(pending.id)) { void approve(pending.id); return; }
    if (sshVisible) return;
    const next = queue.items[0];
    if (!pendingAction && !queue.paused && next && !next.failed && providerReady && (!localMode || workingDirectory.trim() || sshConversation === activeId || browserConversation === activeId)) void send(next);
  });

  async function runScheduledJob(job: Job) {
    if (busyIds.length || jobRunning) { fail(tr('app.zakoncz_aktywne_zadanie_przed_uruchomieniem')); return; }
    setManualJobRunning(true);
    try { await api.runJob(job.id); await refresh(); }
    finally { setManualJobRunning(false); await refresh().catch(error => fail(errorText(error))); }
  }

  async function reject(id: string, reason?: string) { blockedApprovals.current.add(id); if (activeId) pauseQueue(activeId); try { await api.reject(id, reason); await refresh(); } catch (error) { fail(errorText(error)); } }
  async function cancel() { if (!activeId) return; if (pending) blockedApprovals.current.add(pending.id); pauseQueue(activeId); try { await api.cancel(activeId); await refresh(); } catch (error) { fail(errorText(error)); } }

  function promptDialog(prompt?: Prompt) {
    setPromptMenu(null);
    setDialog({ title: prompt ? tr('app.edytuj_prompt') : tr('app.nowy_zapisany_prompt'), fields: [{ name: 'title', label: tr('app.nazwa'), value: prompt?.title ?? '' }, { name: 'content', label: tr('app.tresc_promptu'), value: prompt?.content ?? '', multiline: true }], confirm: tr('app.zapisz_prompt'), onConfirm: async values => { await api.savePrompt(prompt?.id, values.title.trim(), values.content.trim()); await refresh(); } });
  }

  // Panel rozmów: przeciąganie między sekcjami (przypięte / folder / bez folderu) i foldery. Najpierw zmiana lokalna, potem zapis.
  async function moveConversation(id: string, section: Section, order: string[]) {
    const pinned = section.kind === 'pinned';
    const folderId = section.kind === 'folder' ? section.id : null;
    setConversations(previous => previous.map(item => {
      const index = order.indexOf(item.id);
      const moved = item.id === id ? { ...item, pinned, folder_id: section.kind === 'pinned' ? item.folder_id : folderId } : item;
      return index < 0 ? moved : { ...moved, sort_order: index };
    }));
    try { await api.moveConversation(id, pinned, folderId, order); } catch (error) { fail(errorText(error)); await refresh(); }
  }
  function newFolder() {
    setDialog({ title: tr('app.nowy_folder'), fields: [{ name: 'name', label: tr('app.nazwa_folderu'), value: '' }], confirm: tr('app.utworz_folder'), onConfirm: async values => { await api.saveFolder(values.name); setFolders(await api.folders()); } });
  }
  function renameFolder(folder: ConversationFolder) {
    setDialog({ title: tr('app.zmien_nazwe_folderu'), fields: [{ name: 'name', label: tr('app.nazwa_folderu'), value: folder.name }], confirm: tr('app.zapisz_nazwe'), onConfirm: async values => { await api.saveFolder(values.name, folder.id); setFolders(await api.folders()); } });
  }
  function deleteFolder(folder: ConversationFolder) {
    setDialog({ title: tr('app.usunac_folder'), description: tr('app.folder_zniknie_a_jego_rozmowy', { name: folder.name }), confirm: tr('app.usun_folder'), danger: true, onConfirm: async () => { await api.deleteFolder(folder.id); await refresh(); } });
  }
  async function toggleFolder(folder: ConversationFolder) {
    setFolders(previous => previous.map(item => item.id === folder.id ? { ...item, collapsed: !folder.collapsed } : item));
    try { await api.collapseFolder(folder.id, !folder.collapsed); } catch (error) { fail(errorText(error)); }
  }
  async function updateConversation(id: string, patch: Record<string, unknown>) { try { await api.updateConversation(id, patch); await refresh(); } catch (error) { fail(errorText(error)); } setConversationMenu(null); }
  function clearChat() {
    const id = activeRef.current;
    if (!id) return;
    setDialog({ title: tr('chat.clear_title'), description: tr('chat.clear_description'), danger: true, confirm: tr('chat.clear_button'), onConfirm: async () => {
      markBusy(id, true);
      try {
        await api.clearChat(id);
        updateQueue(id, () => ({ items: [], paused: false }));
        clearDraft(id);
        setAlwaysApprove(previous => ({ ...previous, [id]: false }));
        if (activeRef.current === id) { setMessages([]); setTerminal(null); setSshVisible(false); setBrowserConversation(null); setShowBrowser(false); setShowKnowledgeUsage(false); setShowTaskRuntime(false); }
        await refresh();
      } finally { markBusy(id, false); }
    } });
  }

  function renameConversation(conversation: Conversation) { setConversationMenu(null); setDialog({ title: tr('app.zmien_nazwe_rozmowy'), fields: [{ name: 'title', label: tr('app.nazwa_rozmowy'), value: conversation.title }], confirm: tr('app.zapisz_nazwe'), onConfirm: async values => { await api.updateConversation(conversation.id, { title: values.title.trim() }); await refresh(); } }); }
  function deleteConversation(conversation: Conversation) { setConversationMenu(null); setDialog({ title: tr('app.usunac_rozmowe'), description: tr('app.rozmowa_i_jej_wiadomosci_zostana', { title: conversation.title }), confirm: tr('app.usun_rozmowe'), danger: true, onConfirm: async () => { await api.deleteConversation(conversation.id); setSshWindows(previous => { const next = { ...previous }; delete next[conversation.id]; return next; }); if (activeId === conversation.id) { setActiveId(null); activeRef.current = null; setMessages([]); } await refresh(); } }); }

  async function saveSettings(next: Settings, token: string) {
    await api.saveSettings({ proxyUrl: next.proxy_url.trim(), theme: next.theme, shell: next.shell, timeoutSeconds: next.timeout_seconds, retentionDays: next.retention_days, ...(token.trim() ? { token: token.trim() } : {}) });
    const data = await api.bootstrap(); setSettings(data.settings); setProxyEnabled(data.proxy_enabled ?? true); setGlobalAutoApprove(data.auto_approve_powershell ?? false); setAutonomyConversations(data.autonomy_conversations ?? {}); setAutonomyDefault(data.autonomy?.default_enabled ?? false); setClaudeCode(data.claude_code ?? null); setCodex(data.codex ?? null); setProxyAlternative(data.proxy_alternative ?? 'openrouter'); setTheme(data.settings.theme); setPlugins(data.plugins ?? []); setThemeTokens(data.theme_tokens ?? []); setColorTheme(data.settings.color_theme ?? 'default'); setLanguage(data.settings.language ?? 'pl');
    if (next.proxy_url !== settings.proxy_url) { setHealth(null); void checkHealth(); }
  }
  async function changeAutoApprove(next: boolean) {
    try { await api.setAutoApprovePowerShell(next); setGlobalAutoApprove(next); }
    catch (error) { fail(errorText(error)); }
  }
  // Język i motyw z bootstrapu ustawiane przed pierwszym renderem po wczytaniu (bez klatki po polsku i w kolorach domyślnych).
  function applyStartupAppearance(data: { settings: Settings; plugins?: Plugin[]; theme_tokens?: string[] }) {
    const list = data.plugins ?? [];
    registerLanguages(list);
    const lang = data.settings.language ?? 'pl';
    void switchLanguage(list.some(p => p.id === lang && p.type === 'language' && p.enabled) ? lang : 'pl');
    applyColorTheme(list.find(p => p.id === data.settings.color_theme && p.type === 'theme' && p.enabled) ?? null, data.theme_tokens ?? []);
  }
  async function changeAppearance(next: { theme?: Theme; color_theme?: string; language?: string }) {
    const before = { theme, color_theme: colorTheme, language };
    const target = { ...before, ...next };
    setTheme(target.theme); setColorTheme(target.color_theme); setLanguage(target.language);
    try { const saved = await pluginsApi.saveAppearance(target); if (saved) setSettings(saved); }
    catch (error) { setTheme(before.theme); setColorTheme(before.color_theme); setLanguage(before.language); fail(errorText(error)); }
  }
  async function changeTheme(next: Theme) { await changeAppearance({ theme: next }); }
  function pluginsChanged(next: Plugin[], resetNotice: boolean) {
    setPlugins(next);
    if (resetNotice) {
      if (!next.some(p => p.enabled && p.id === colorTheme)) setColorTheme('default');
      if (!next.some(p => p.enabled && p.id === language)) setLanguage('pl');
    }
  }

  async function shareBrowser() {
    const conversation = activeId && browserConversation === activeId ? null : await ensureLocalChat();
    await api.browserShare(conversation);
    setBrowserConversation(conversation);
  }

  function attachBrowser(snapshot: BrowserSnapshot) {
    if (attachment || !snapshot.text.trim()) return;
    setAttachments(previous => ({ ...previous, [draftKey]: {
      name: snapshot.title ? snapshot.title + ' · ' + snapshot.url : snapshot.url,
      text: snapshot.text, truncated: snapshot.truncated, source: 'browser',
    } }));
    setShowBrowser(false);
    textareaRef.current?.focus();
  }

  function attachMcp(text: string) {
    const next = [draft.trimEnd(), 'Wynik narzędzia MCP (dane źródłowe):\n' + text.trim()].filter(Boolean).join('\n\n'); // i18n-ignore: treść dla modelu
    if ([...next].length > 80000) { fail(tr('app.wynik_i_szkic_przekraczaja_limit')); return false; }
    setDrafts(previous => ({ ...previous, [draftKey]: next }));
    setShowMcp(false);
    textareaRef.current?.focus();
    return true;
  }
  async function exportMarkdown(id: string) {
    if (exporting) return;
    setExporting(true);
    setExported(tr('app.wybierz_miejsce_zapisu_pliku_markdown'));
    try {
      const path = await api.saveChatMarkdown(id);
      setExported(path ? tr('app.zapisano_rozmowe_w_markdown_plik') + path : tr('app.anulowano_zapis_rozmowy'));
    } catch (error) {
      setExported('');
      fail(errorText(error));
    } finally {
      setExporting(false);
    }
  }
  async function pickAttachment() {
    const key = draftKey;
    setAttachmentPicking(true);
    try {
      const selected = await api.pickChatAttachment();
      if (selected) setAttachments(previous => ({ ...previous, [key]: selected }));
    } catch (error) { fail(errorText(error)); }
    finally { setAttachmentPicking(false); }
  }

  async function toggleProxy() {
    if (proxySaving || busyIds.length || jobRunning || checking || submissionLocks.current.size) return;
    setProxySaving(true);
    try {
      await api.setProxyEnabled(!proxyEnabled);
      setProxyEnabled(!proxyEnabled);
      await refresh();
    } catch (error) {
      fail(errorText(error));
    } finally {
      setProxySaving(false);
    }
  }

  function chooseProvider(next: ChatProvider) {
    if (next === provider) return;
    if (!activeId) { setNewProvider(next); return; }
    const id = activeId;
    setDialog({
      title: tr('app.przelaczyc_na') + providerNames[next] + '?',
      description: tr('app.kolejna_wiadomosc_moze_przekazac_temu'),
      confirm: tr('app.zmien_dostawce'),
      onConfirm: async () => {
        await api.changeChatProvider(id, next);
        await refresh();
      },
    });
  }
  async function toggleLocal(next: boolean) {
    if (busy || pendingAction || modeSaving || localMode === next) return;
    if (!activeId) { setLocalMode(next); return; }
    setModeSaving(true);
    const id = activeId;
    try {
      await api.updateConversation(id, { mode: next ? 'local' : 'chat' });
      if (activeRef.current === id) setLocalMode(next);
      await refresh();
    } catch (error) { fail(errorText(error)); }
    finally { setModeSaving(false); }
  }

  const filtered = conversations.filter(item => item.archived === archived && item.title.toLocaleLowerCase('pl').includes(search.toLocaleLowerCase('pl'))).sort((a, b) => Number(b.pinned) - Number(a.pinned) || (a.sort_order ?? 0) - (b.sort_order ?? 0) || b.updated_at.localeCompare(a.updated_at));
  const healthTitle = checking ? tr('app.sprawdzanie_proxy') : health ? tr('app.ms_kliknij_aby_sprawdzic_ponownie', { message: health.message, value: health.status_code ? ` · HTTP ${health.status_code}` : '', value2: dateText(health.checked_at, true), duration_ms: health.duration_ms }) : tr('app.sprawdz_polaczenie_z_proxy');

  if (fatal) return <div className="startup-screen"><div className="brand-mark"><img src={quaestorMark} alt=""/></div><h1>{tr('app.nie_udalo_sie_uruchomic_aplikacji')}</h1><p>{fatal}</p><button className="button secondary" onClick={() => window.location.reload()}><RefreshCw size={16}/>{tr('app.sprobuj_ponownie')}</button></div>;
  if (!loaded) return <div className="startup-screen"><div className="brand-mark"><img src={quaestorMark} alt=""/></div><h1>Quaestor</h1><p><LoaderCircle size={16} className="spin"/>{tr('app.otwieranie_lokalnego_srodowiska')}</p></div>;

  return <div className={`app ${collapsed || focusChat ? 'sidebar-collapsed' : ''} ${focusChat ? 'chat-expanded' : ''}`}>
    <aside className="sidebar"><div className="brand"><div className="brand-mark"><img src={quaestorMark} alt=""/></div><div><strong>Quaestor</strong><small>{tr('app.przestrzen_do_pracy_z_ai')}</small></div><IconButton label={tr('app.zwin_panel')} onClick={() => setCollapsed(true)}><PanelLeftClose size={17}/></IconButton></div><button className="new-chat" onClick={newChat}><Plus size={18}/><span>{tr('app.nowa_rozmowa')}</span><span className="key-hint">+</span></button><div className="search-input sidebar-search"><Search size={15}/><input aria-label={tr('app.szukaj_rozmowy')} placeholder={tr('app.szukaj_w_rozmowach')} value={search} onChange={event => setSearch(event.target.value)}/></div><div className="sidebar-section saved-prompts"><div className="sidebar-section-label"><span>{tr('app.zapisane_prompty')}</span><IconButton label={tr('app.dodaj_prompt')} onClick={() => promptDialog()}><Plus size={14}/></IconButton></div>{prompts.length === 0 ? <button className="empty-prompt" onClick={() => promptDialog()}><BookOpen size={15}/><span>{tr('app.zapisz_swoj_pierwszy_prompt')}</span></button> : prompts.map(prompt => <div className="prompt-row" key={prompt.id}><button className="prompt-main" title={prompt.content} onClick={() => { setView('chat'); setDrafts(previous => ({ ...previous, [draftKey]: prompt.content })); setTimeout(() => textareaRef.current?.focus(), 30); }}><BookOpen size={14}/><span>{prompt.title}</span></button><div className="item-menu-container"><IconButton label={tr('app.opcje_promptu', { title: prompt.title })} onClick={event => { if (promptMenu === prompt.id) { setPromptMenu(null); return; } placeMenu(event.currentTarget, 2); setConversationMenu(null); setPromptMenu(prompt.id); }}><MoreHorizontal size={15}/></IconButton>{promptMenu === prompt.id && <div className="context-menu floating" role="menu" style={menuPosition ?? undefined}><button onClick={() => promptDialog(prompt)}><Pencil size={14}/>{tr('app.edytuj')}</button><button className="text-error" onClick={() => { setPromptMenu(null); setDialog({ title: tr('app.usunac_zapisany_prompt'), description: prompt.title, confirm: tr('app.usun_prompt'), danger: true, onConfirm: async () => { await api.deletePrompt(prompt.id); await refresh(); } }); }}><Trash2 size={14}/>{tr('app.usun')}</button></div>}</div></div>)}</div><div className="sidebar-section conversations-section"><div className="sidebar-section-label"><span>{archived ? tr('app.archiwum') : tr('app.twoje_rozmowy')}</span><span className="sidebar-label-actions">{!archived && <IconButton label={tr('app.nowy_folder')} onClick={newFolder}><FolderPlus size={14}/></IconButton>}<IconButton label={archived ? tr('app.pokaz_aktywne_rozmowy') : tr('app.pokaz_archiwum')} onClick={() => setArchived(!archived)}>{archived ? <ArrowLeft size={14}/> : <Archive size={14}/>}</IconButton></span></div><div className="conversation-list">{filtered.length === 0 && <div className="sidebar-empty">{search ? tr('app.nie_znaleziono_rozmow') : archived ? tr('app.archiwum_jest_puste') : tr('app.twoje_rozmowy_pojawia_sie_tutaj')}</div>}<ConversationList conversations={filtered} folders={folders} flat={archived || !!search.trim()} renderRow={conversation => <div className={`conversation-row ${activeId === conversation.id && view === 'chat' ? 'active' : ''}`}><button className="conversation-main" onClick={() => selectConversation(conversation.id)}>{busyIds.includes(conversation.id) ? <LoaderCircle size={15} className="spin"/> : conversation.pinned ? <Pin size={14}/> : <MessageSquare size={15}/>}<span><strong>{conversation.title}</strong><small>{relativeDate(conversation.updated_at)}</small></span></button><div className="item-menu-container"><IconButton label={tr('app.opcje_rozmowy', { title: conversation.title })} disabled={busyIds.includes(conversation.id)} onClick={event => { if (conversationMenu === conversation.id) { setConversationMenu(null); return; } placeMenu(event.currentTarget, 4); setPromptMenu(null); setConversationMenu(conversation.id); }}><MoreHorizontal size={16}/></IconButton>{conversationMenu === conversation.id && <div className="context-menu floating" role="menu" style={menuPosition ?? undefined}><button onClick={() => renameConversation(conversation)}><Pencil size={14}/>{tr('app.zmien_nazwe')}</button><button onClick={() => { void updateConversation(conversation.id, { pinned: !conversation.pinned }); }}><Pin size={14}/>{conversation.pinned ? tr('app.odepnij') : tr('app.przypnij')}</button><button onClick={() => { void updateConversation(conversation.id, { archived: !conversation.archived }); }}><Archive size={14}/>{conversation.archived ? tr('app.przywroc') : tr('app.archiwizuj')}</button><button className="text-error" onClick={() => deleteConversation(conversation)}><Trash2 size={14}/>{tr('app.usun_rozmowe')}</button></div>}</div></div>} move={(id, section, order) => { void moveConversation(id, section, order); }} toggleFolder={folder => { void toggleFolder(folder); }} renameFolder={renameFolder} deleteFolder={deleteFolder}/></div></div><div className="sidebar-bottom"><button className={`nav-item ${view === 'knowledge' ? 'active' : ''}`} onClick={() => setView('knowledge')}><Layers3 size={17}/>{tr('app.skille_i_referencje')}<span className="sqlite-badge">{documents.filter(item => item.enabled).length}</span></button><button className={`nav-item ${view === 'jobs' ? 'active' : ''}`} onClick={() => setView('jobs')}><CalendarDays size={17}/>{tr('app.harmonogram')}{jobs.some(job => (job.enabled && job.status === 'due') || job.status === 'waiting') && <span className="jobs-nav-dot"/>}</button><button className={`nav-item ${view === 'memory' ? 'active' : ''}`} onClick={() => setView('memory')}><Brain size={17}/>{tr('memory.pamiec')}{memoryDrafts > 0 && <span className="jobs-nav-dot"/>}</button><button className={`nav-item ${view === 'logs' ? 'active' : ''}`} onClick={() => setView('logs')}><Activity size={17}/>{tr('app.logi_aplikacji')}<span className="sqlite-badge">SQLite</span></button><button className={`nav-item ${view === 'settings' ? 'active' : ''}`} onClick={() => setView('settings')}><Settings2 size={17}/>{tr('app.ustawienia')}</button><button className={view === 'usage' ? 'nav-item active' : 'nav-item'} onClick={() => setView('usage')}><Activity size={17}/>{tr('app.statystyki_ai')}</button><div className="workspace-footer"><span className="app-build" title={tr('app.wersja_kompilacji_dzien_miesiac_rok')}>v {__APP_BUILD__}</span><QuickSwitch appearance={{ theme, color_theme: colorTheme, language }} plugins={plugins} change={changeAppearance}/></div></div></aside>
    <main className={`main${terminalDocked ? ' terminal-docked' : ''}`} onPointerDownCapture={() => { if (sshVisible && !terminalDocked) setSshVisible(false); }} style={{ '--chat-text-scale': chatZoom / 100 } as CSSProperties}><header className={`topbar ${view === 'chat' ? 'topbar-chat' : ''}`}><nav className="topbar-left" aria-label={tr('app.sciezka_nawigacji')}>{collapsed && !focusChat && <IconButton label={tr('app.rozwin_panel')} onClick={() => setCollapsed(false)}><PanelLeftOpen size={18}/></IconButton>}<button type="button" className="breadcrumb breadcrumb-link" aria-label={tr('app.przejdz_do_czatu')} title={tr('app.wroc_do_czatu')} onClick={() => setView('chat')}><span className="breadcrumb-full">Quaestor</span><span className="breadcrumb-short">{tr('app.czat')}</span></button><ChevronRight size={13}/>{view === 'settings' && <><button type="button" className="breadcrumb-link" onClick={() => setSettingsSection('ai')}>{tr('app.ustawienia')}</button><ChevronRight size={13}/></>}<strong aria-current="page">{view === 'chat' ? active?.title ?? tr('app.nowa_rozmowa') : view === 'logs' ? tr('app.logi_aplikacji') : view === 'knowledge' ? tr('app.skille_i_referencje') : view === 'jobs' ? tr('app.harmonogram') : view === 'memory' ? tr('memory.pamiec') : view === 'usage' ? tr('app.statystyki_ai') : (() => { const found = settingsSections.find(item => item.id === settingsSection); return found ? t(found.titleKey) : tr('app.ustawienia'); })()}</strong>{view === 'chat' && <span className="selected-provider" title={tr('app.dostawca_wybrany_dla_kolejnego_pytania')}>{providerNames[provider]}</span>}</nav><div className="topbar-right">{view === 'chat' && <><IconButton label={tr('app.przegladarka')} onClick={() => setShowBrowser(!showBrowser)}><Globe size={16}/></IconButton><IconButton label={showMcp ? tr('app.zamknij_narzedzia_mcp') : tr('app.otworz_narzedzia_mcp')} onClick={() => setShowMcp(!showMcp)}><Plug size={16}/></IconButton></>}<div className="topbar-knowledge-actions"><button className="library-badge" title={tr('app.aktywne_skille_i_referencje_dolaczane')} onClick={() => setView('knowledge')}><Layers3 size={13}/>{documents.filter(item => item.enabled).length}</button>{view === 'chat' && <button type="button" className="button secondary small" aria-expanded={showTaskRuntime} onClick={() => setShowTaskRuntime(value => !value)}><Activity size={14}/>{tr('app.zadania_ai')}</button>}{view === 'chat' && <button type="button" className="button secondary small" aria-expanded={showKnowledgeUsage} onClick={() => { setShowKnowledgeUsage(value => !value); setShowTaskRuntime(false); }}><Layers3 size={14}/>{tr('app.materialy')}</button>}</div><UsageBadge conversation={conversationUsage} global={globalUsage} hasConversation={!!activeId}/><button type="button" className="button secondary small proxy-toggle" aria-pressed={proxyEnabled}
        title={proxyEnabled ? tr('app.wylacz_zapytania_i_testy_ai') : tr('app.wlacz_ai_proxy_i_sprawdz')}
        disabled={proxySaving || !!busyIds.length || jobRunning || checking} onClick={() => { void toggleProxy(); }}>
        <Power size={14}/>{proxyEnabled ? tr('app.wylacz_ai_proxy') : tr('app.wlacz_ai_proxy')}
      </button>{proxyEnabled && !proxyConfigured ? <span className="health-indicator unchecked" title={tr('app.adres_ai_proxy_podasz_w')}><span className="health-dot"/>{tr('app.ai_proxy_nieskonfigurowany')}</span> : proxyEnabled ? <button className={`health-indicator ${checking ? 'checking' : health?.ok ? 'healthy' : health ? 'unhealthy' : 'unchecked'}`} title={healthTitle} onClick={() => { void checkHealth(); }} disabled={checking}><span className="health-dot"/>{checking ? tr('app.sprawdzanie') : health?.ok ? tr('app.proxy_online') : health ? tr('app.proxy_niedostepne') : tr('app.sprawdz_proxy')}{health?.status_code && !checking && <span className="http-code">{health.status_code}</span>}{checking ? <LoaderCircle size={12} className="spin"/> : <RefreshCw size={12}/>}</button> : <span className="health-indicator"><span className="health-dot"/>{tr('app.ai_proxy_wylaczony')}</span>}{view === 'chat' && activeId && <div className="topbar-export-actions" role="group" aria-label={tr('app.eksport_rozmowy')}><IconButton label={tr('app.zapisz_rozmowe_jako_markdown')} disabled={exporting} onClick={() => { void exportMarkdown(activeId); }}>{exporting ? <LoaderCircle size={16} className="spin"/> : <FileText size={16}/>}</IconButton><IconButton label={tr('app.eksportuj_rozmowe_jako_json')} onClick={() => { void api.exportConversation(activeId).then(content => { const url = URL.createObjectURL(new Blob([typeof content === 'string' ? content : JSON.stringify(content, null, 2)], { type: 'application/json' })); const link = document.createElement('a'); link.href = url; link.download = tr('app.quaestor_json', { activeId }); link.click(); setTimeout(() => URL.revokeObjectURL(url), 1000); }).catch(error => fail(errorText(error))); }}><Download size={16}/></IconButton></div>}<UpdateIndicator agentBusy={busyIds.length > 0 || !!jobRunning}/></div>{view === 'chat' && <IconButton className="chat-expand-anchor" label={focusChat ? tr('app.przywroc_widok_czatu') : tr('app.powieksz_czat')} onClick={() => setExpandedChat(!expandedChat)}>{focusChat ? <Minimize2 size={16}/> : <Maximize2 size={16}/>}</IconButton>}</header>
      {exported && <div className="export-note" role="status"><span>{exported}</span>{!exporting && <IconButton label={tr('app.zamknij_informacje_o_zapisie')} onClick={() => setExported('')}><X size={14}/></IconButton>}</div>}
      {storageError && <div className="error-banner" role="alert"><CircleAlert size={17}/><span><strong>{tr('app.problem_z_zapisem_danych')}</strong> {storageError} {tr('app.sprawdz_dostep_do_bazy_i')}</span></div>}
      {error && <div className="error-banner" role="alert"><CircleAlert size={17}/><span>{error}</span><IconButton label={tr('app.zamknij_blad')} onClick={() => setError('')}><X size={16}/></IconButton></div>}
      {view === 'usage' ? <div className="page-scroll"><UsageDashboard/></div> : view === 'knowledge' ? <div className="page-scroll"><KnowledgeView loadMaterial={document => { setDrafts(previous => ({ ...previous, [draftKey]: '/library ' + document.id + ' ' + (previous[draftKey] ?? '') })); setView('chat'); setTimeout(() => textareaRef.current?.focus(), 30); }} documents={documents} changed={refreshExtras} fail={fail} disabled={busyIds.length > 0 || jobRunning} query={draft || messages.filter(item => item.role === 'user').at(-1)?.content || ''}/></div> : view === 'memory' ? <div className="page-scroll"><MemoryView fail={fail} defaultFolder={savedDirectory}/></div> : view === 'jobs' ? <div className="page-scroll"><JobsView jobs={jobs} changed={refresh} fail={fail} disabled={busyIds.length > 0 || jobRunning} openConversation={selectConversation} onRun={runScheduledJob}/></div> : view === 'settings' ? <div className="page-scroll"><SettingsView settings={settings} proxyEnabled={proxyEnabled} autoApprove={globalAutoApprove} setAutoApprove={changeAutoApprove} openrouter={openrouter} setOpenRouter={setOpenRouter} openai={openai} setOpenAI={setOpenAI} fallback={fallback} setFallback={setFallback} dbPath={dbPath} save={saveSettings} theme={theme} setTheme={changeTheme} plugins={plugins} pluginsChanged={pluginsChanged} colorTheme={colorTheme} setColorTheme={id => changeAppearance({ color_theme: id })} language={language} setLanguage={id => changeAppearance({ language: id })} mode={resolvedMode} checkHealth={checkHealth} fail={fail} section={settingsSection} selectSection={setSettingsSection} openLogs={() => setView('logs')}/></div> : view === 'logs' ? <div className="page-scroll"><LogsView conversationId={activeId} dbPath={dbPath} fail={fail} ask={setDialog}/></div> : <><div className="chat-scroll"><div className="chat-content">{messages.length === 0 && !busy ? <div className="welcome"><div className="welcome-symbol"><Sparkles size={33} strokeWidth={1.3}/></div><div className="eyebrow">{tr('app.twoja_przestrzen_ai')}</div><h1>{tr('app.od_czego_zaczynamy')}</h1><p>{tr('app.porozmawiaj_rozwiaz_problem_lub_zlec')}<br/>{tr('app.na_swoim_komputerze')}</p><div className="suggestion-grid"><button onClick={() => { setDrafts(previous => ({ ...previous, [draftKey]: tr('app.pomoz_mi_przeanalizowac_problem_zacznij') })); textareaRef.current?.focus(); }}><MessageSquare size={19}/><strong>{tr('app.przeanalizuj_problem')}</strong><span>{tr('app.uporzadkuj_fakty_i_znajdz_rozwiazanie')}</span><ChevronRight size={14}/></button><button onClick={() => { if (!localMode) void toggleLocal(true); setDrafts(previous => ({ ...previous, [draftKey]: (isWindows ? tr('app.uruchom_powershell_i_sprawdz') : tr('app.sprawdz_poleceniem_w_powloce')) + tr('app.ilosc_wolnego_miejsca_na_dyskach') })); textareaRef.current?.focus(); }}><Terminal size={19}/><strong>{tr('app.sprawdz_moj_komputer')}</strong><span>{isWindows ? tr('app.wykonaj_lokalne_zadanie_w_powershell') : tr('app.wykonaj_lokalne_zadanie_w_powloce')}</span><ChevronRight size={14}/></button></div>{!providerReady && <button className="setup-link" onClick={() => setView('settings')}><ShieldCheck size={15}/>{tr('app.skonfiguruj_dostawce_w_ustawieniach')}<ChevronRight size={14}/></button>}</div> : messages.map(message => <Fragment key={message.id}><MessageItem message={message} providerName={message.provider === 'debate' ? tr('app.debata') : providerNames[message.provider ?? provider]} disabled={message.action?.type === 'claude_code_tool' || message.action?.type === 'codex_tool' || message.action?.type === 'debate_read' ? proxySaving : busy || proxySaving || directorySaving || directoryPicking || directoryDirty} approve={id => { void approve(id); }} approveAlways={id => { void approve(id, true); }} reject={(id, reason) => { void reject(id, reason); }} previewTerminal={previewTerminal} fail={fail} openConversation={selectConversation} extra={debateExtra(message)}/>{debate && !debate.running && debate.result_message_id === message.id && <DebatePanel state={debate} stop={stopDebate} openTalk={() => setTalkOpen(true)} showResult={showMessage}/>}</Fragment>)}<DebatePanel state={debate && !debate.running && debate.result_message_id && messages.some(message => message.id === debate.result_message_id) ? null : debate} stop={stopDebate} openTalk={() => setTalkOpen(true)} showResult={showMessage}/>{talkOpen && <DebateTalk state={debate} stop={stopDebate} close={() => setTalkOpen(false)}/>}{taskLessonsFor && <LessonsDialog taskId={taskLessonsFor} close={() => setTaskLessonsFor(null)} saved={count => { setLessonsNote(tr('app.zapisano_wnioski', { count })); void refreshExtras(); }}/>}{lessonsFor && <LessonsDialog debateId={lessonsFor} close={() => setLessonsFor(null)} saved={count => { setLessonsNote(tr('app.zapisano_wnioski', { count })); void refreshExtras(); }}/>}{localAgentChat && activeId && <ClaudeCodeLive agent={provider === 'codex' ? 'codex' : 'claude_code'} key={activeId} conversationId={activeId} active={busy}/>}{busy && !localAgentChat && <div className="thinking"><span className="thinking-symbol"><Sparkles size={16}/></span><span>{messages.some(message => message.action?.status === 'running') ? tr('app.wykonywanie_polecenia_lokalnego') : tr('app.model_pracuje_nad_odpowiedzia')}<span className="animated-dots">…</span></span></div>}<div ref={bottomRef}/></div></div><div className="composer-region"><div className={`composer-container${composerOptionsOpen ? '' : ' composer-options-collapsed'}`} onDragOver={event => { if (Array.from(event.dataTransfer.types).includes('Files')) event.preventDefault(); }} onDrop={event => { const files = imageFiles(event.dataTransfer); if (files.length) { event.preventDefault(); void addImages(files); } }}>{showBrowser && <BrowserPanel key={draftKey} close={() => setShowBrowser(false)} attach={attachBrowser} hasAttachment={!!attachment} shared={!!activeId && browserConversation === activeId} share={shareBrowser}/>} {showMcp && <McpTools key={draftKey} attach={attachMcp}/>}<div className="composer-toolbar"><div className="provider-control"><label><span className="composer-label">{tr('app.dostawca_ai')} </span><select aria-label={tr('app.dostawca_ai')} value={provider} disabled={proxySaving || !!busyIds.length || pendingAction || jobRunning || !!queue.items.length || !!active?.archived} onChange={event => chooseProvider(event.target.value as ChatProvider)}>{proxyEnabled && <option value="claude">AI Proxy</option>}<option value="openrouter">OpenRouter</option><option value="openai">OpenAI</option>{(claudeCode?.enabled || provider === 'claude_code') && <option value="claude_code">Claude Code</option>}{(codex?.enabled || provider === 'codex') && <option value="codex">Codex</option>}</select></label>{localAgentChat && <span className="muted">{localAgentConfig?.model || tr('app.model_domyslny')}</span>}{isExternal && <span className="muted">{externalConfig.model || tr('app.model_ustawisz_w_sekcji') + providerNames[provider]}</span>}</div>
      <div className="local-agent-bar">
        {!localAgentChat && <div className="mode-control" role="group" aria-label={tr('app.tryb_pracy')}>
          <button type="button" className={!localMode ? 'active' : ''} aria-pressed={!localMode} disabled={busy || pendingAction || modeSaving || !!queue.items.length} onClick={() => { void toggleLocal(false); }}><MessageSquare size={14}/>{tr('app.czat')}</button>
          <button type="button" className={localMode ? 'active' : ''} aria-pressed={localMode} disabled={busy || pendingAction || modeSaving || !!queue.items.length} onClick={() => { void toggleLocal(true); }}><Terminal size={14}/>{tr('app.agent_lokalny')}</button>
        </div>}
        {composerHint && <span className="composer-hint" tabIndex={0} title={composerHint} aria-label={tr('app.informacja') + composerHint}><Info size={14}/></span>}
        {(localMode || localAgentChat) && <button type="button" className="button secondary small" title={tr('app.terminal_ssh_albo_lokalny_bash')} onClick={() => openSshTerminal('')}><Terminal size={14}/>{activeId && sshConversation === activeId ? tr('app.terminal_dla_agenta') : tr('app.terminal')}</button>}
      </div>
      {debateAvailable && activeId && <DebateControls key={activeId} conversationId={activeId} claudeCodeEnabled={!!claudeCode?.enabled} disabled={busy} fail={fail} running={!!debate?.running}/>}
            <div className="chat-reading-controls composer-zoom" role="group" aria-label={tr('app.rozmiar_tekstu_czatu')}>
      <span>{tr('app.tekst_czatu')}</span>
      <IconButton label={tr('app.zmniejsz_tekst_czatu')} disabled={chatZoom <= minChatZoom} onClick={() => setChatZoom(value => Math.max(minChatZoom, value - 10))}><Minus size={15}/></IconButton>
      <button type="button" className="chat-zoom-value" aria-label={tr('app.rozmiar_tekstu') + chatZoom + tr('app.procent_przywroc_100_procent')} title={tr('app.przywroc_100')} onClick={() => setChatZoom(defaultChatZoom)}>{chatZoom}%</button>
      <IconButton label={tr('app.powieksz_tekst_czatu')} disabled={chatZoom >= maxChatZoom} onClick={() => setChatZoom(value => Math.min(maxChatZoom, value + 10))}><Plus size={15}/></IconButton>
      <span className="chat-zoom-announcement" role="status">{chatZoom}%</span>
    </div>
      </div>
      {activeId && <AutonomyBanner conversationId={activeId} enabled={autonomous} busy={busy} openLessons={setTaskLessonsFor}/>}
      {autoApprove && !autonomous && activeId && <div className="always-approve-note"><ShieldCheck size={14}/>{tr(globalAutoApprove ? 'app.wykonuj_zawsze_jest_wlaczone_globalnie' : 'app.wykonaj_zawsze_jest_wlaczone_w')}<button type="button" className="button secondary small" onClick={() => void disableActiveApproval()}>{tr('app.wylacz')}</button></div>}
      <div className="working-directory" title={tr('app.folder_dla_rozmowy_i_oczekujacych', { value: isWindows ? 'PowerShell' : linuxShellName(settings.shell) })}><Folder size={14}/><input aria-label={tr('app.folder_roboczy')} placeholder={tr('app.wybierz_folder_roboczy')} value={workingDirectory} disabled={directoryBlocked} onChange={event => { setWorkingDirectory(event.target.value); directoryRef.current = event.target.value; }} onBlur={() => { if (!directoryPicking && !directorySaving && directoryRef.current.trim() !== savedDirectoryRef.current.trim()) void commitDirectory().catch(error => fail(errorText(error))); }} onKeyDown={event => { if (event.key === 'Enter') { event.preventDefault(); void commitDirectory().catch(error => fail(errorText(error))); } }}/>{directorySaving ? <span className="directory-save-state"><LoaderCircle size={13} className="spin"/>{tr('app.zapisywanie')}</span> : directoryDirty ? <IconButton label={tr('app.zapisz_folder')} className="directory-save-button" disabled={busy || jobRunning || directoryPicking} onClick={() => { void commitDirectory().catch(error => fail(errorText(error))); }}><Check size={15}/></IconButton> : null}<button type="button" className="button secondary small directory-picker" disabled={directoryBlocked} onMouseDown={event => event.preventDefault()} onClick={() => { void chooseDirectory(); }}>{directoryPicking ? <LoaderCircle size={13} className="spin"/> : <Folder size={13}/>}{tr('app.wybierz_folder')}</button><button type="button" className="button secondary small" aria-expanded={showProjectMemory} onClick={() => setShowProjectMemory(value => !value)}><BookOpen size={13}/>{tr('app.pamiec_projektu')}</button>{view === 'chat' && <button type="button" className="button secondary small" disabled={!activeId || busy || jobRunning || pendingAction} onClick={clearChat}><Trash2 size={13}/>{tr('chat.clear_button')}</button>}</div>
      {view === 'chat' && showProjectMemory && <ProjectMemoryWindow key={savedDirectory} folder={savedDirectory} close={() => setShowProjectMemory(false)} fail={fail}/>}
    {attachment && <details className="chat-attachment" open>
      <summary><Paperclip size={14}/><strong>{attachment.name}</strong>{attachment.truncated && <span>{tr('app.fragment')}</span>}</summary>
      <div className="chat-attachment-body">
        <label className="field"><span>{tr('app.podglad_zalacznika_usun_wrazliwe_dane')}</span>
          <textarea rows={4} value={attachment.text} onChange={event => setAttachments(previous => ({ ...previous, [draftKey]: { ...attachment, text: event.target.value } }))}/>
        </label>
        <button type="button" className="button secondary small" onClick={() => setAttachments(previous => ({ ...previous, [draftKey]: null }))}>{tr('app.usun_zalacznik')}</button>
      </div>
    </details>}
    <ImageAttachments images={draftImages} remove={id => setChatImages(previous => ({ ...previous, [draftKey]: (previous[draftKey] ?? []).filter(image => image.id !== id) }))} provider={provider} providerName={providerNames[provider]} alternatives={imageAlternatives} switchProvider={chooseProvider} disabled={busy || pendingAction || !!queue.items.length}/><SkillSuggestions documents={documents} draft={draft} choose={text => { setDrafts(previous => ({ ...previous, [draftKey]: text })); setTimeout(() => textareaRef.current?.focus(), 30); }}/><div className={`composer ${localMode ? 'local-composer' : ''}`}><textarea ref={textareaRef} rows={2} aria-label={tr('app.wiadomosc_do_modelu')} onPaste={event => { const files = imageFiles(event.clipboardData); if (!files.length) return; if (event.clipboardData.types.includes('text/plain')) return; event.preventDefault(); void addImages(files); }} placeholder={pendingAction ? tr('app.zatwierdz_lub_odrzuc_proponowane_polecenie') : localMode ? tr('app.opisz_zadanie_do_wykonania_na') : tr('app.wpisz_wiadomosc')} value={draft} onChange={event => { setDrafts(previous => ({ ...previous, [draftKey]: event.target.value })); }} onKeyDown={event => { if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); if (steerable) { void steerRunningTask(); return; } if (activeId && (busyIds.length || pendingAction || queue.items.length || jobRunning)) enqueue(); else void send(); } }}/><div className="composer-bottom"><div className="composer-bottom-left"><button type="button" className="button secondary small composer-options-toggle" aria-expanded={composerOptionsOpen} title={composerOptionsOpen ? tr('app.zwin_opcje') : tr('app.pokaz_dostawce_tryb_pracy_folder')} onClick={() => setComposerOptionsOpen(value => !value)}><SlidersHorizontal size={14}/>{tr('app.opcje')}<span className="composer-options-summary">{providerNames[provider]}{localAgentChat ? '' : localMode ? tr('app.agent') : tr('app.czat_2')}</span></button><button type="button" className="button secondary small" disabled={busy || pendingAction || attachmentPicking} onClick={() => { void pickAttachment(); }}><Paperclip size={14}/>{attachment ? tr('app.zmien_plik') : tr('app.dolacz_plik')}</button></div><div className="send-control">
      {activeId && <button type="button" className="button secondary small" disabled={(!draft.trim() && !draftImages.length) || attachmentPicking} onClick={enqueue}><Plus size={13}/>{tr('app.do_kolejki')}</button>}
      <span>{tr('app.enter')} <span className="muted">{steerable ? tr('app.korekta_zadania') : activeId && (busyIds.length || pendingAction || queue.items.length || jobRunning) ? tr('app.do_kolejki_2') : tr('app.wyslij')}</span></span>{busy ? <button className="send-button stop" aria-label={tr('app.zatrzymaj')} title={tr('app.zatrzymaj')} onClick={() => { void cancel(); }}><Square size={15} fill="currentColor"/></button> : <button className="send-button" aria-label={tr('app.wyslij_wiadomosc')} title={tr('app.wyslij_wiadomosc')} disabled={(!draft.trim() && !draftImages.length) || pendingAction || !!queue.items.length || modeSaving || attachmentPicking || (directorySaving || directoryPicking || directoryDirty)} onClick={() => { void send(); }}><ArrowUp size={20}/></button>}</div></div></div>{activeId && queue.items.length > 0 && <details className="prompt-queue" open>
      <summary>{tr('app.kolejka_rozmowy', { length: queue.items.length, value: queue.paused ? tr('app.wstrzymana') : '' })}</summary>
      <ol>{queue.items.map((item, index) => <li key={item.id}>
        <span title={item.text.slice(0, 240)}>{item.failed ? tr('app.blad_2') : ''}{item.text.slice(0, 110)}</span>
        <IconButton label={tr('app.usun_prompt_2') + (index + 1) + tr('app.z_kolejki')} disabled={busy && index === 0} onClick={() => updateQueue(activeId, current => ({ ...current, items: current.items.filter(entry => entry.id !== item.id) }))}><X size={14}/></IconButton>
      </li>)}</ol>
      <button type="button" className="button secondary small" disabled={!!queue.items[0]?.failed} onClick={() => updateQueue(activeId, current => ({ ...current, paused: !current.paused }))}>{queue.paused ? tr('app.wznow_kolejke') : tr('app.wstrzymaj_kolejke')}</button>
      {queue.items[0]?.failed && <small>{tr('app.usun_nieudana_pozycje_przed_wznowieniem')}</small>}
    </details>}<div className="composer-caption"><span>{localMode ? <><ShieldCheck size={11}/>{autoApprove ? tr('app.kolejne_wykonuja_sie_automatycznie', { value: localSteps() }) : tr('app.mozesz_wlaczyc_wykonaj_zawsze_przy')}</> : <>{tr('app.model_moze_sie_mylic_sprawdzaj')}</>}</span>{localMode && activeId && <label className="autonomy-toggle" title={tr('autonomy.toggle_hint')}><input type="checkbox" checked={autonomous} onChange={event => { void changeAutonomy(activeId, event.target.checked); }}/>{tr('autonomy.toggle')}</label>}<span>{tr('app.shift_enter_nowa_linia')}</span></div></div></div></>}
    </main>
    {view === 'chat' && terminal && terminal.conversationId === activeId && messagesFor === activeId && !dialog &&
      <TerminalPreview key={terminal.actionId} anchor={terminal.actionId} messages={messages} snapshot={terminalSnapshot}
        busy={busy} stop={() => { void cancel(); }} close={() => setTerminal(null)} openSsh={openSshTerminal}/>}
    {view === 'chat' && showKnowledgeUsage && <KnowledgeUsagePanel conversationId={activeId} close={closeKnowledgeUsage} openLibrary={() => { setShowKnowledgeUsage(false); setView('knowledge'); }}/>}
    {view === 'chat' && showTaskRuntime && <TaskRuntimePanel onSteering={conversationId => { pauseQueue(conversationId); }} conversationId={activeId} archived={!!active?.archived} close={() => setShowTaskRuntime(false)}/>}
    {Object.entries(sshWindows).map(([owner, window]) => <Suspense key={owner} fallback={null}><SshTerminal agentBusy={busyIds.includes(owner) || jobs.some(job => job.status === 'running' && job.conversation_id === owner)} initialTarget={window.target} autoStart={window.auto} onDockChange={docked => setDockedOwner(previous => docked ? owner : previous === owner ? null : previous)}
      onDuplicate={connection => setManualSsh(previous => [...previous, { id: crypto.randomUUID(), owner, connection }])}
      onConnectedChange={(connected, local) => setSshWindows(previous => previous[owner] && (!!previous[owner].connected !== connected || (previous[owner].local ?? '') !== local) ? { ...previous, [owner]: { ...previous[owner], connected, local: local || undefined } } : previous)}
      projectFolder={conversations.find(item => item.id === owner)?.working_directory ?? ''}
      visible={sshVisible && view === 'chat' && activeId === owner} hide={() => setSshVisible(false)}
      sharedConversation={window.shared ? owner : null} setSharedConversation={shared => setSshWindows(previous => previous[owner] ? { ...previous, [owner]: { ...previous[owner], shared: shared === owner } } : previous)}
      conversation={owner} onShared={keepVisible => {
        terminalWaiters.current[owner]?.(); delete terminalWaiters.current[owner];
        // Układ terminala decyduje o widoczności: dock pozostaje, pływające okno chowa się.
        if (keepVisible) return;
        if (activeRef.current !== owner || viewRef.current !== 'chat') return;
        setSshVisible(false);
        requestAnimationFrame(() => {
          if (activeRef.current === owner && viewRef.current === 'chat') textareaRef.current?.focus();
        });
      }}/></Suspense>)}
    {manualSsh.map(copy => <Suspense key={copy.id} fallback={null}><SshTerminal initialTarget={copy.connection.target} duplicateConnection={copy.connection}
      projectFolder={conversations.find(item => item.id === copy.owner)?.working_directory ?? ''} conversation={copy.owner}
      visible={view === 'chat' && activeId === copy.owner} hide={() => setManualSsh(previous => previous.filter(item => item.id !== copy.id))}
      sharedConversation={null} setSharedConversation={() => {}} onShared={() => {}}/></Suspense>)}
    {dialog && <Modal key={dialog.title} dialog={dialog} close={() => setDialog(null)} fail={fail}/>}
    <NoticeStack/>
  </div>;
}

