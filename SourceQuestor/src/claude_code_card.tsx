// Karty Claude Code w rozmowie: zgoda na działanie (`claude_code_tool`) i zlecenie zadania agentowi (`delegate`).
// Backend: src-tauri/src/claude_code.rs (permission_prompt, decide), core.rs (Proposal::Delegate).
import { useState } from 'react';
import { Bot, Check, CheckCheck, Send, X } from 'lucide-react';
import type { ToolAction } from './types';
import { ClaudeCodeLive } from './claude_code_live';
import { CommandBlock } from './markdown_code';
import { LocalAgentQuestion, isAgentQuestion } from './local_agent_question';
import { currentLocale } from './i18n';
import { tr } from './i18n';
// Nazwa narzędzia zmian plików w zdarzeniach backendu (nie tłumaczyć).
const FILE_CHANGES_TOOL = 'Zmiana plików'; // i18n-ignore

const labels: Record<string, string> = {
  get pending_approval() { return tr('claude_code_card.czeka_na_zgode'); }, get running() { return tr('claude_code_card.zatwierdzone'); }, get success() { return tr('claude_code_card.wykonane'); }, get error() { return tr('claude_code_card.blad'); },
  get rejected() { return tr('claude_code_card.odrzucone'); }, get interrupted() { return tr('claude_code_card.przerwane'); }, get cancelled() { return tr('claude_code_card.anulowane'); }, get timeout() { return tr('claude_code_card.limit_czasu'); },
};
const agents: Record<string, string> = { claude_code: 'Claude Code', codex: 'Codex', openai: 'OpenAI', openrouter: 'OpenRouter' };

function parse(script: string | undefined): Record<string, unknown> {
  try { const value = JSON.parse(script ?? '{}'); return value && typeof value === 'object' ? value as Record<string, unknown> : {}; }
  catch { return {}; }
}

/** Narzędzia aplikacji widziane przez Claude Code (adapter MCP zadania). */
const appTools: Record<string, string> = { get mcp__quaestor__ssh_run() { return tr('claude_code_card.ssh_udostepniona_sesja'); }, get mcp__quaestor__ssh_status() { return tr('claude_code_card.stan_sesji_ssh'); },
  get mcp__quaestor__terminal_run() { return tr('claude_code_card.terminal_udostepniona_sesja'); }, get mcp__quaestor__terminal_status() { return tr('claude_code_card.stan_sesji_terminala'); } };

function ToolBody({ tool, input }: { tool: string; input: Record<string, unknown> }) {
  const text = (key: string) => typeof input[key] === 'string' ? input[key] as string : '';
  if (tool === FILE_CHANGES_TOOL && Array.isArray(input.changes)) return <div className="claude-code-diff">{input.changes.map((change, index) => {
    const entry = change as { path?: string; diff?: string };
    return <div key={index}><code>{entry.path}</code><CommandBlock value={entry.diff ?? JSON.stringify(change, null, 2)} language="diff"/></div>;
  })}</div>;
  if ((tool === 'mcp__quaestor__ssh_run' || tool === 'mcp__quaestor__terminal_run') && text('command')) return <CommandBlock value={text('command')} language="shell"/>;
  if (['Bash', 'Polecenie'].includes(tool) && text('command')) return <CommandBlock value={text('command')} language="bash"/>;
  if (['Edit', 'Write', 'MultiEdit', 'NotebookEdit'].includes(tool) && text('file_path')) {
    return <div className="claude-code-file"><code>{text('file_path')}</code>
      {tool === 'Edit' && <div className="claude-code-diff"><pre className="removed">{text('old_string')}</pre><pre className="added">{text('new_string')}</pre></div>}
      {tool === 'Write' && <small className="muted">{tr('claude_code_card.znakow', { value: text('content').length.toLocaleString(currentLocale()) })}</small>}
    </div>;
  }
  return <CommandBlock value={JSON.stringify(input, null, 2)} language="json"/>;
}

function LocalAgentCard({ action, disabled, approve, approveAlways, reject, openConversation }: {
  action: ToolAction; disabled: boolean; approve: () => void; approveAlways: () => void; reject: (reason?: string) => void; openConversation?: (id: string) => void;
}) {
  const [reason, setReason] = useState('');
  const data = parse(action.script);
  const pending = action.status === 'pending' || action.status === 'pending_approval';
  const delegate = action.type === 'delegate';
  const agent = action.type === 'codex_tool' || data.agent === 'codex' ? 'codex' : 'claude_code';
  // Karty zapisane przed zmianą nazwy aplikacji mają stary prefiks serwera MCP.
  const tool = String(data.tool_name ?? tr('claude_code_card.narzedzie')).replace(/^mcp__claudeproxytauri__/, 'mcp__quaestor__');
  const input = (data.input && typeof data.input === 'object' ? data.input : {}) as Record<string, unknown>;
  return <section className={`action-card claude-code-card ${pending ? 'pending' : ''}`}>
    <header><Bot size={15}/><strong>{delegate ? tr('claude_code_card.zlecenie_dla') + (agents[String(data.agent)] ?? String(data.agent ?? '')) : (agents[agent] + ' · ') + (appTools[tool] ?? tool)}</strong>
      <span className={`status-badge ${action.status}`}>{delegate && action.status === 'running' ? tr('claude_code_card.w_toku') : labels[action.status] ?? action.status}</span></header>
    {delegate
      ? <><CommandBlock value={String(data.task ?? '')} language="markdown"/>{!!data.working_directory && <small className="muted">{tr('claude_code_card.folder', { value: String(data.working_directory) })}</small>}</>
      : <>{!isAgentQuestion(action) && <ToolBody tool={tool} input={input}/>} {action.working_directory && <small className="muted">{tr('claude_code_card.folder_2', { working_directory: action.working_directory })}</small>}</>}
    {delegate && !pending && ['claude_code', 'codex'].includes(String(data.agent)) && <ClaudeCodeLive agent={agent} toolRunId={action.id} active={action.status === 'running'} openConversation={openConversation}/>}
    {!pending && action.stdout && <details className="claude-code-output"><summary>{tr('claude_code_card.wynik')}</summary><pre>{action.stdout}</pre></details>}
    {!pending && action.stderr && <p className="text-error">{action.stderr}</p>}
    {pending && isAgentQuestion(action) && <LocalAgentQuestion actionId={action.id} questions={(input.questions ?? []) as Parameters<typeof LocalAgentQuestion>[0]['questions']} disabled={disabled} reject={reject}/>}
    {pending && !isAgentQuestion(action) && <div className="claude-code-actions">
      <button type="button" className="button primary small" disabled={disabled} onClick={approve}><Check size={14}/>{delegate ? tr('claude_code_card.zlec') : tr('claude_code_card.wykonaj')}</button>
      {!delegate && <button type="button" className="button secondary small" disabled={disabled} onClick={approveAlways}><CheckCheck size={14}/>{tr('claude_code_card.wykonaj_zawsze')}</button>}
      <input aria-label={tr('claude_code_card.powod_odrzucenia')} placeholder={tr('claude_code_card.powod_odrzucenia_opcjonalnie')} maxLength={2000} value={reason} onChange={event => setReason(event.target.value)}/>
      <button type="button" className="button secondary small danger" disabled={disabled} onClick={() => reject(reason.trim() || undefined)}>{delegate ? <X size={14}/> : <Send size={14}/>}{tr('claude_code_card.odrzuc')}</button>
    </div>}
  </section>;
}

export const ClaudeCodeCard = LocalAgentCard;
