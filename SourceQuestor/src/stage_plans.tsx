import { useEffect, useState } from 'react';
import { api } from './api';
import { tr } from './i18n';
export type StagePlanView = { enabled: boolean; plans: { id: string; status: string; reason: string; current_stage: number; phase: string;
  draft: { explanation: string; target: string; working_directory: string; stages: { title: string; command: string; verify_command: string; timeout_seconds: number }[] };
  actions: { stage: number; phase: string; result_id: string; status: string; exit_code: number | null }[];
}[] };
const statusText = (status: string) => {
  switch (status) {
    case 'active': case 'running': return tr('stage_plan.running');
    case 'completed': case 'success': return tr('stage_plan.completed');
    case 'failed': case 'error': return tr('stage_plan.failed');
    case 'unknown': case 'timeout': case 'interrupted': case 'cancelled': return tr('stage_plan.unknown');
    case 'stopped': case 'rejected': return tr('stage_plan.stopped');
    default: return tr('stage_plan.waiting');
  }
};
export function StagePlans({ conversationId, archived }: { conversationId: string; archived: boolean }) {
  const [data, setData] = useState<StagePlanView | null>(null);
  const [error, setError] = useState(''); const [busy, setBusy] = useState(false);
  useEffect(() => {
    let stopped = false; let loading = false; setData(null); setError('');
    const refresh = async () => {
      if (loading) return; loading = true;
      try { const value = await api.stagePlans(conversationId); if (!stopped) { setData(value); setError(''); } }
      catch (reason) { if (!stopped) setError(String(reason)); }
      finally { loading = false; }
    };
    void refresh(); const timer = window.setInterval(() => { void refresh(); }, 2500);
    return () => { stopped = true; window.clearInterval(timer); };
  }, [conversationId]);
  const change = async (operation: () => Promise<void>) => {
    setBusy(true); setError('');
    try { await operation(); setData(await api.stagePlans(conversationId)); }
    catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  };
  return <details className="task-context-policy" open={!!data?.plans.some(plan => plan.status === 'active')}>
    <summary>{tr('stage_plan.title')}</summary><p className="muted">{tr('stage_plan.description')}</p>
    <label className="task-runtime-filter"><input type="checkbox" checked={data?.enabled ?? false} disabled={!data || busy || archived}
      onChange={event => { const enabled = event.target.checked; void change(() => api.setStagePlansEnabled(conversationId, enabled)); }}/>{tr('stage_plan.enable')}</label>
    {error && <p role="alert">{error}</p>}
    {data?.plans.map(plan => <article key={plan.id}>
      <strong>{plan.draft.explanation}</strong><p>{statusText(plan.status)} · {tr('stage_plan.stage')} {plan.current_stage + 1}/{plan.draft.stages.length} · {plan.phase === 'verify' ? tr('stage_plan.verify') : tr('stage_plan.execute')}</p>
      <p>{plan.draft.target === 'shared_terminal' ? tr('stage_plan.shared_terminal') : tr('stage_plan.local')} {plan.draft.working_directory}</p>
      {plan.reason && <p>{plan.reason}</p>}
      {plan.status === 'active' && <button type="button" className="button secondary small" disabled={busy || archived} onClick={() => { void change(() => api.stopStagePlan(conversationId)); }}>{tr('stage_plan.stop')}</button>}
      <ol>{plan.draft.stages.map((stage, index) => {
        const actions = plan.actions.filter(action => action.stage === index);
        const verified = actions.some(action => action.phase === 'verify' && action.status === 'success' && action.exit_code === 0);
        return <li key={index}><strong>{stage.title}</strong> · {verified ? tr('stage_plan.verified') : tr('stage_plan.not_verified')} · {tr('stage_plan.limit')} {stage.timeout_seconds} s
          <details className="command-block"><summary>{tr('stage_plan.commands')}</summary><p>{tr('stage_plan.execute')}</p><pre>{stage.command}</pre><p>{tr('stage_plan.verify')}</p><pre>{stage.verify_command}</pre></details>
          {actions.map(action => <p key={action.result_id}>{action.phase === 'verify' ? tr('stage_plan.verify') : tr('stage_plan.execute')}: {statusText(action.status)} · <code>{action.result_id}</code>{action.exit_code !== null && <> · {tr('stage_plan.exit_code')} {action.exit_code}</>}</p>)}
        </li>;
      })}</ol>
    </article>)}
  </details>;
}
