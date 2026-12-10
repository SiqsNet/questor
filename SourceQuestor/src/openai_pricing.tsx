import { useEffect, useState } from 'react';
import { api } from './api';
import { currentLocale, tr } from './i18n';
export type OpenAiPricingConfig = { json: string; revision: string; default_json: string };
export type OpenAiPricingPreview = { revision: string; request_ids: string[]; eligible: number; unpriced: number; estimated_usd: number; with_assumptions: number; limit: number };
export type OpenAiPricingResult = { updated: number; estimated_usd: number };
type Rate = { model: string; service_tiers: string[]; input_usd_per_million: number; cached_input_usd_per_million: number; cache_write_usd_per_million: number; output_usd_per_million: number };
const usd = (n: number) => new Intl.NumberFormat(currentLocale(), { style: 'currency', currency: 'USD', maximumFractionDigits: 6 }).format(n);
export function OpenAiPricing() {
  const [config, setConfig] = useState<OpenAiPricingConfig | null>(null);
  const [text, setText] = useState(''); const [busy, setBusy] = useState(false);
  const [error, setError] = useState(''); const [message, setMessage] = useState('');
  const [preview, setPreview] = useState<OpenAiPricingPreview | null>(null);
  useEffect(() => { let gone = false; void api.openaiPricing().then(value => { if (!gone && value) { setConfig(value); setText(value.json); } }).catch(reason => { if (!gone) setError(String(reason)); }); return () => { gone = true; }; }, []);
  const act = async (operation: () => Promise<void>) => { setBusy(true); setError(''); setMessage(''); try { await operation(); } catch (reason) { setError(String(reason)); } finally { setBusy(false); } };
  const dirty = !!config && text !== config.json;
  let rates: Rate[] = [];
  try { const parsed = JSON.parse(config?.json ?? '{}') as { rates?: Rate[] }; rates = Array.isArray(parsed.rates) ? parsed.rates.filter(rate => rate && typeof rate.model === 'string' && Array.isArray(rate.service_tiers)) : []; } catch { /* Invalid stored JSON can be repaired in the editor. */ }
  const rateNumber = (n: number) => typeof n === 'number' && Number.isFinite(n) ? n.toLocaleString(currentLocale(), { maximumFractionDigits: 6 }) : '—';
  return <section className="settings-section" aria-label={tr('pricing.title')}>
    <h2>{tr('pricing.title')}</h2><p className="muted">{tr('pricing.description')}</p>
    {!!rates.length && <div className="log-table-wrap"><table className="log-table usage-breakdown"><thead><tr><th>{tr('pricing.model_tier')}</th><th>{tr('pricing.input')}</th><th>{tr('pricing.cache_read')}</th><th>{tr('pricing.cache_write')}</th><th>{tr('pricing.output')}</th></tr></thead><tbody>{rates.map((rate, index) => <tr key={index}><td>{rate.model}<small>{rate.service_tiers.join(', ')}</small></td><td>{rateNumber(rate.input_usd_per_million)}</td><td>{rateNumber(rate.cached_input_usd_per_million)}</td><td>{rateNumber(rate.cache_write_usd_per_million)}</td><td>{rateNumber(rate.output_usd_per_million)}</td></tr>)}</tbody></table></div>}
    <details style={{ marginTop: 28, marginBottom: 28 }}><summary>{tr('pricing.edit_json')}</summary><p className="muted" style={{ marginTop: 16 }}>{tr('pricing.json_help')}</p>
      <label className="field"><span>{tr('pricing.json_label')}</span><textarea aria-label={tr('pricing.json_label')} value={text} rows={18} spellCheck={false} style={{ fontFamily: 'monospace', resize: 'vertical' }} disabled={busy || !config} onChange={event => { setText(event.target.value); setPreview(null); }}/></label>
      <div className="test-buttons"><button type="button" className="button primary small" disabled={busy || !dirty} onClick={() => { void act(async () => { const saved = await api.saveOpenaiPricing(text, config!.revision); setConfig(saved); setText(saved.json); setPreview(null); setMessage(tr('pricing.saved')); }); }}>{tr('pricing.save')}</button>
        <button type="button" className="button secondary small" disabled={busy || !config} onClick={() => { setText(config!.default_json); setPreview(null); }}>{tr('pricing.defaults')}</button>
        <button type="button" className="button secondary small" disabled={busy} onClick={() => { void act(async () => { const value = await api.openaiPricing(); setConfig(value); setText(value.json); setPreview(null); }); }}>{tr('pricing.reload')}</button></div>
    </details>
    <p className="muted" style={{ marginBottom: 28 }}>{tr('pricing.history_help')}</p>
    <button type="button" className="button secondary small" disabled={busy || dirty || !config} onClick={() => { void act(async () => { setPreview(await api.previewOpenaiCosts()); }); }}>{tr('pricing.preview')}</button>
    {preview && <div><p>{tr('pricing.preview_result', { count: preview.eligible, cost: usd(preview.estimated_usd), unknown: preview.unpriced, assumptions: preview.with_assumptions })}</p>
      <button type="button" className="button primary small" disabled={busy || !preview.eligible || dirty} onClick={() => { void act(async () => { const result = await api.backfillOpenaiCosts(preview.request_ids, preview.revision); setPreview(null); setMessage(tr('pricing.completed', { count: result.updated, cost: usd(result.estimated_usd) })); }); }}>{tr('pricing.apply')}</button></div>}
    {error && <p className="feedback error" role="alert">{error}</p>}{message && <p className="feedback success" role="status">{message}</p>}
  </section>;
}
