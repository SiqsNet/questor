import { tr, currentLocale } from './i18n';
export function ContextBreakdown({ data }: { data: Record<string, unknown> }) {
  const n = (key: string) => Number(data[key] ?? 0).toLocaleString(currentLocale());
  return <div style={{ marginBlock: 12 }} aria-label={tr('context.budget_title')}>
    <strong>{tr('context.budget_title')}</strong>
    <dl style={{ display: 'grid', gridTemplateColumns: 'minmax(0, 1fr) auto', gap: '8px 16px', marginBlock: 12 }}>
      <dt>{tr('context.budget_window')}</dt><dd>{n('window')}</dd>
      <dt>{tr('context.budget_fixed')}</dt><dd>{n('fixed_tokens')}</dd>
      <dt>{tr('context.budget_live')}</dt><dd>{n('mandatory_tokens')}</dd>
      <dt>{tr('context.budget_library')}</dt><dd>{n('library_tokens')} / {n('library_limit')}</dd>
      <dt>{tr('context.budget_history')}</dt><dd>{n('history_budget')}</dd>
      <dt>{tr('context.budget_output')}</dt><dd>{n('output_reserve')} + {n('system_reserve')}</dd>
    </dl>
    {data.extended === true && <p className="muted">{tr('context.budget_extended')}</p>}
  </div>;
}
