import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Activity, Coins, Layers3, RefreshCw } from 'lucide-react';
import type { ChatProvider } from './types';

export const providerNames: Record<ChatProvider, string> = { claude: 'AI Proxy', openrouter: 'OpenRouter', openai: 'OpenAI', claude_code: 'Claude Code', codex: 'Codex' };
const providers = Object.keys(providerNames) as ChatProvider[];
const number = { format: (n: number) => new Intl.NumberFormat(currentLocale()).format(n) };
const dollars = { format: (n: number) => new Intl.NumberFormat(currentLocale(), { style: 'currency', currency: 'USD', maximumFractionDigits: 6 }).format(n) };
const metrics = {
  requests: 0, success: 0, errors: 0, input: 0, output: 0, tokens: 0, cacheRead: 0, cacheWrite: 0,
  cost: 0, costReported: 0, costEstimated: 0, estimatedCost: 0, tokenReported: 0, inputReported: 0, outputReported: 0, cacheReadReported: 0, cacheWriteReported: 0,
};
type Metrics = typeof metrics;
type UsageRow = Metrics & { day: string; provider: ChatProvider; model: string };
type UsageData = { first: string; days: number; rows: UsageRow[] };

function summarize(rows: UsageRow[]): Metrics {
  const result = { ...metrics };
  for (const row of rows) for (const key of Object.keys(result) as (keyof Metrics)[]) result[key] += row[key] ?? 0;
  return result;
}

function report(count: number, coverage: number, requests: number) {
  return coverage || !requests ? number.format(count) : '—';
}

export function UsageDashboard() {
  const [data, setData] = useState<UsageData | null>(null);
  const [range, setRange] = useState(14);
  const [filter, setFilter] = useState<ChatProvider | 'all'>('all');
  const [metric, setMetric] = useState<'tokens' | 'requests'>('tokens');
  const [error, setError] = useState('');

  const load = useCallback(async () => {
    try { setData(await invoke<UsageData>('usage_dashboard', { days: range })); setError(''); }
    catch (err) { setError(String(err)); }
  }, [range]);

  useEffect(() => {
    let disposed = false;
    let off: (() => void) | undefined;
    void load();
    void listen('usage_changed', () => { if (!disposed) void load(); }).then(unsubscribe => {
      if (disposed) unsubscribe();
      else off = unsubscribe;
    }).catch(() => {});
    return () => { disposed = true; off?.(); };
  }, [load]);

  const rows = (data?.rows ?? []).filter(row => filter === 'all' || row.provider === filter);
  const totals = summarize(rows);
  const days = data ? Array.from({ length: data.days }, (_, i) => {
    const date = new Date(data.first + 'T00:00:00Z');
    date.setUTCDate(date.getUTCDate() + i);
    const key = date.toISOString().slice(0, 10);
    const values = providers.map(provider => summarize(rows.filter(row => row.day === key && row.provider === provider))[metric]);
    return { key, values, total: values.reduce((sum, value) => sum + value, 0) };
  }) : [];
  const maximum = Math.max(1, ...days.map(day => day.total));
  const models = new Map<string, UsageRow[]>();
  for (const row of rows) {
    const key = row.provider + '/' + row.model;
    const group = models.get(key);
    if (group) group.push(row);
    else models.set(key, [row]);
  }

  return <div className="page ai-usage-page">
    <div className="page-heading"><div><div className="eyebrow">{tr('usage_dashboard.zuzycie_api')}</div><h1>{tr('usage_dashboard.statystyki_ai')}</h1><p className="muted">{tr('usage_dashboard.wywolania_zarejestrowane_przez_te_aplikacje')}</p></div><button className="button secondary" onClick={() => { void load(); }}><RefreshCw size={14}/>{tr('usage_dashboard.odswiez')}</button></div>
    <div className="usage-filters">
      <label>{tr('usage_dashboard.okres')} <select value={range} onChange={event => setRange(Number(event.target.value))}><option value={7}>{tr('usage_dashboard.7_dni')}</option><option value={14}>{tr('usage_dashboard.14_dni')}</option><option value={30}>{tr('usage_dashboard.30_dni')}</option><option value={90}>{tr('usage_dashboard.90_dni')}</option></select></label>
      <label>{tr('usage_dashboard.dostawca')} <select value={filter} onChange={event => setFilter(event.target.value as typeof filter)}><option value="all">{tr('usage_dashboard.wszyscy')}</option>{providers.map(provider => <option key={provider} value={provider}>{providerNames[provider]}</option>)}</select></label>
    </div>
    {error && <p className="feedback error" role="alert">{error}</p>}
    <div className="usage-kpis">
      <section><Activity size={16}/><span>{tr('usage_dashboard.zadania')}</span><strong>{number.format(totals.requests)}</strong><small>{tr('usage_dashboard.udanych_bledow', { value: number.format(totals.success), value2: number.format(totals.errors) })}</small></section>
      <section><Layers3 size={16}/><span>{tr('usage_dashboard.tokeny_razem')}</span><strong>{report(totals.tokens, totals.tokenReported, totals.requests)}</strong><small>{tr('usage_dashboard.raport_z_z_zadan', { value: number.format(totals.tokenReported), value2: number.format(totals.requests) })}</small></section>
      <section><Coins size={16}/><span>{tr('pricing.cost_total')}</span><strong>{totals.costReported + totals.costEstimated ? `${totals.costEstimated ? '≈ ' : ''}${dollars.format(totals.cost)}` : '—'}</strong><small>{tr('pricing.cost_breakdown', { reported: dollars.format(totals.cost - totals.estimatedCost), estimated: dollars.format(totals.estimatedCost), count: totals.costReported + totals.costEstimated, total: totals.requests })}</small></section>
    </div>
    <section className="settings-section ai-usage-chart">
      <div className="section-heading"><h2>{tr('usage_dashboard.przebieg_dzienny')}</h2><select aria-label={tr('usage_dashboard.metryka_wykresu')} value={metric} onChange={event => setMetric(event.target.value as typeof metric)}><option value="tokens">{tr('usage_dashboard.tokeny_raportowane')}</option><option value="requests">{tr('usage_dashboard.zadania')}</option></select></div>
      <div className="usage-legend">{providers.filter(provider => filter === 'all' || provider === filter).map(provider => <span key={provider}><i className={'usage-color ' + provider}/>{providerNames[provider]}</span>)}</div>
      {data && <div className="usage-bars" role="group" aria-label={tr('usage_dashboard.dzienny_wykres_zuzycia')}>{days.map((day, index) => {
        const description = day.key + ' · ' + providers.map((provider, i) => providerNames[provider] + ' ' + number.format(day.values[i])).join(' · ');
        return <div key={day.key} className="usage-day" tabIndex={0} title={description} aria-label={description}>
          <div className="usage-bar" style={{ height: (day.total / maximum * 100) + '%' }}>{day.values.map((value, i) => value > 0 && <span key={providers[i]} className={'usage-color ' + providers[i]} style={{ flexGrow: value }}/>)}</div>
          {(index === 0 || index === days.length - 1 || (days.length <= 14 ? index % 2 === 0 : index % 7 === 0)) && <small>{day.key.slice(8) + '.' + day.key.slice(5, 7)}</small>}
        </div>;
      })}</div>}
    </section>
    <section className="settings-section"><div className="section-heading"><h2>{tr('usage_dashboard.zuzycie_wedlug_dostawcy_i_modelu')}</h2></div>
      {!models.size ? <p className="muted">{tr('usage_dashboard.brak_zarejestrowanych_wywolan_w_tym')}</p> : <div className="log-table-wrap"><table className="log-table usage-breakdown"><thead><tr><th>{tr('usage_dashboard.dostawca_model')}</th><th>{tr('usage_dashboard.zadania')}</th><th>{tr('usage_dashboard.tokeny')}</th><th>{tr('usage_dashboard.wejscie')}</th><th>{tr('usage_dashboard.wyjscie')}</th><th>{tr('usage_dashboard.cache_odczyt')}</th><th>{tr('usage_dashboard.cache_zapis')}</th><th>{tr('pricing.cost_total')}</th></tr></thead><tbody>{[...models].map(([key, group]) => {
        const row = group[0];
        const sum = summarize(group);
        return <tr key={key}><td><strong>{providerNames[row.provider]}</strong><small>{row.model || tr('usage_dashboard.model_niezgloszony')}</small></td><td>{number.format(sum.requests)}</td><td>{report(sum.tokens, sum.tokenReported, sum.requests)}</td><td>{report(sum.input, sum.inputReported, sum.requests)}</td><td>{report(sum.output, sum.outputReported, sum.requests)}</td><td>{report(sum.cacheRead, sum.cacheReadReported, sum.requests)}</td><td>{report(sum.cacheWrite, sum.cacheWriteReported, sum.requests)}</td><td>{sum.costReported + sum.costEstimated ? (sum.costEstimated ? '≈ ' : '') + dollars.format(sum.cost) : '—'}</td></tr>;
      })}</tbody></table></div>}
    </section>
  </div>;
}

import { currentLocale } from './i18n';
import { tr } from './i18n';
