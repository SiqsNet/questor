import { useState } from 'react';
import { api } from './api';
import type { ToolAction } from './types';
import { tr } from './i18n';

export function isAgentQuestion(action?: ToolAction | null) {
  try { return JSON.parse(action?.script ?? '{}').request_kind === 'question'; } catch { return false; }
}
type Question = { id: string; question: string; isSecret?: boolean; options?: { label: string; description?: string }[] };
export function LocalAgentQuestion({ actionId, questions, reject, disabled }: { actionId: string; questions: Question[]; reject: (reason?: string) => void; disabled: boolean }) {
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  return <form className="claude-code-actions" onSubmit={event => {
    event.preventDefault(); setBusy(true); setError('');
    void api.answerAgentQuestion(actionId, answers).catch(e => setError(String(e))).finally(() => setBusy(false));
  }}>
    {questions.map(q => <label className="field" key={q.id}><span>{q.question}</span>
      {!!q.options?.length && <select aria-label={q.question} value={q.options.some(o => o.label === answers[q.id]) ? answers[q.id] : ''} onChange={e => setAnswers(a => ({ ...a, [q.id]: e.target.value }))}><option value="">{tr('local_agent_question.wybierz_odpowiedz_lub_wpisz_wlasna')}</option>{q.options.map(o => <option key={o.label} value={o.label}>{o.label}{o.description ? ' — ' + o.description : ''}</option>)}</select>}
      <input aria-label={tr('local_agent_question.odpowiedz') + q.question} type={q.isSecret ? 'password' : 'text'} autoComplete="off" maxLength={5000} value={answers[q.id] ?? ''} onChange={e => setAnswers(a => ({ ...a, [q.id]: e.target.value }))}/>
    </label>)}
    <button type="submit" className="button primary small" disabled={disabled || busy || !questions.length || questions.some(q => !answers[q.id]?.trim())}>{tr('local_agent_question.wyslij_odpowiedzi')}</button>
    <button type="button" className="button secondary small" disabled={disabled || busy} onClick={() => reject(tr('local_agent_question.pytanie_anulowane_przez_uzytkownika'))}>{tr('local_agent_question.anuluj_pytanie')}</button>
    {error && <p className="text-error" role="alert">{error}</p>}
  </form>;
}
