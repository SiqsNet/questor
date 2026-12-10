import { useEffect, useState, type FormEvent } from 'react';
import { CheckCircle2, CircleAlert, Gauge, LoaderCircle } from 'lucide-react';
import { api } from './api';
import type { AutonomySettings, LearningMode } from './types';
import { tr } from './i18n';

const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);

/** Ustawienia trybu autonomicznego: budżet zadania, limity błędów i czasu, zgody, kompresja kontekstu, autonauka, wznawianie. */
export function AutonomySettingsForm() {
  const [form, setForm] = useState<AutonomySettings | null>(null);
  const [saved, setSaved] = useState<AutonomySettings | null>(null);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{ ok: boolean; message: string } | null>(null);
  useEffect(() => {
    let active = true;
    api.autonomySettings().then(value => { if (active) { setForm(value); setSaved(value); } }).catch(error => { if (active) setFeedback({ ok: false, message: errorText(error) }); });
    return () => { active = false; };
  }, []);
  const corrupt = !!feedback && !form && feedback.message.startsWith('Uszkodzone ustawienia trybu autonomicznego');
  async function reset() {
    setBusy(true);
    try { const next = await api.resetAutonomySettings(); setForm(next); setSaved(next); setFeedback({ ok: true, message: tr('autonomy.reset_done') }); }
    catch (error) { setFeedback({ ok: false, message: errorText(error) }); } finally { setBusy(false); }
  }
  if (!form || !saved) return <div><p className={corrupt ? 'text-error' : 'muted'} role={corrupt ? 'alert' : undefined}>{feedback?.message ?? tr('autonomy.loading')}</p>
    {corrupt && <button type="button" className="button secondary small" disabled={busy} onClick={() => void reset()}>{tr('autonomy.reset')}</button>}</div>;
  const dirty = JSON.stringify(form) !== JSON.stringify(saved);
  const set = <K extends keyof AutonomySettings>(key: K, value: AutonomySettings[K]) => { setForm({ ...form, [key]: value }); setFeedback(null); };
  const number = (key: keyof AutonomySettings, label: string, min: number, max: number, step = 1) => <label className="field narrow"><span>{label}</span>
    <input type="number" min={min} max={max} step={step} value={form[key] as number} onChange={event => set(key, Number(event.target.value) as never)}/></label>;
  const check = (key: keyof AutonomySettings, label: string) => <label className="integration-check"><input type="checkbox" checked={form[key] as boolean} onChange={event => set(key, event.target.checked as never)}/>{label}</label>;
  async function submit(event: FormEvent) {
    event.preventDefault(); if (busy || !form) return; setBusy(true); setFeedback(null);
    try { const next = await api.saveAutonomySettings(form); setForm(next); setSaved(next); setFeedback({ ok: true, message: tr('autonomy.saved') }); }
    catch (error) { setFeedback({ ok: false, message: errorText(error) }); } finally { setBusy(false); }
  }
  return <form onSubmit={event => { void submit(event); }}>
    <section className="settings-section">
      <div className="settings-section-title"><Gauge size={18}/><div><h2>{tr('settings.section.autonomy.title')}</h2><p>{tr('autonomy.intro')}</p></div></div>
      {check('default_enabled', tr('autonomy.default_enabled'))}
    </section>
    <section className="settings-section">
      <div className="settings-section-title"><div><h2>{tr('autonomy.budget.title')}</h2><p>{tr('autonomy.budget.description')}</p></div></div>
      <div className="form-row">{number('max_steps', tr('autonomy.max_steps'), 1, 500)}{number('max_minutes', tr('autonomy.max_minutes'), 1, 720)}{number('max_cost_usd', tr('autonomy.max_cost'), 0, 1000, 0.1)}</div>
    </section>
    <section className="settings-section">
      <div className="settings-section-title"><div><h2>{tr('autonomy.failures.title')}</h2><p>{tr('autonomy.failures.description')}</p></div></div>
      <div className="form-row">{number('max_consecutive_failures', tr('autonomy.max_failures'), 1, 20)}{number('duplicate_hints', tr('autonomy.duplicate_hints'), 0, 5)}{number('model_call_timeout_seconds', tr('autonomy.model_timeout'), 30, 900)}{number('contract_retries', tr('autonomy.contract_retries'), 0, 5)}</div>
      <div className="form-row" style={{ marginTop: 18 }}>{number('response_tokens', tr('autonomy.response_tokens'), 256, 32768)}{number('no_progress_limit', tr('autonomy.no_progress_limit'), 0, 20)}{number('output_retry_tokens', tr('autonomy.output_retry_tokens'), 0, 32768)}</div>
      <label className="field" style={{ marginTop: 18 }}><span>{tr('autonomy.agent_reasoning')}</span><select value={form.agent_reasoning_effort ?? 'low'} onChange={event => setForm({ ...form, agent_reasoning_effort: event.target.value })}><option value="low">{tr('autonomy.reasoning_low')}</option><option value="medium">{tr('autonomy.reasoning_medium')}</option><option value="high">{tr('autonomy.reasoning_high')}</option><option value="model_default">{tr('autonomy.reasoning_default')}</option></select></label>
    </section>
    <section className="settings-section">
      <div className="settings-section-title"><div><h2>{tr('autonomy.approvals.title')}</h2><p>{tr('autonomy.approvals.description')}</p></div></div>
      {check('auto_diagnostics', tr('autonomy.auto_diagnostics'))}{check('auto_shell', tr('autonomy.auto_shell'))}{check('auto_ssh', tr('autonomy.auto_ssh'))}{check('auto_browser', tr('autonomy.auto_browser'))}
      {check('confirm_destructive', tr('autonomy.confirm_destructive'))}
    </section>
    <section className="settings-section">
      <div className="settings-section-title"><div><h2>{tr('autonomy.compress.title')}</h2><p>{tr('autonomy.compress.description')}</p></div></div>
      {check('compress_enabled', tr('autonomy.compress_enabled'))}
      <p className="muted">{tr('context.library_help')}</p>
      <div className="form-row">{number('library_tokens', tr('context.library_tokens'), 0, 16384, 256)}{number('library_percent', tr('context.library_percent'), 0, 50)}{number('loaded_context_tokens', tr('context.loaded_tokens'), 0, 65536, 1024)}</div>
      <div className="form-row">{number('working_tokens', tr('autonomy.working_tokens'), 16384, 65536, 1024)}{number('compress_at_percent', tr('autonomy.compress_at'), 30, 95)}{number('compress_keep_steps', tr('autonomy.compress_keep'), 1, 20)}
        <label className="field"><span>{tr('autonomy.compress_model')}</span><input maxLength={100} value={form.compress_model} onChange={event => set('compress_model', event.target.value)}/></label></div>
    </section>
    <section className="settings-section">
      <div className="settings-section-title"><div><h2>{tr('autonomy.learning.title')}</h2><p>{tr('autonomy.learning.description')}</p></div></div>
      <div className="form-row">
        <label className="field"><span>{tr('autonomy.learning_mode')}</span><select value={form.learning_mode} onChange={event => set('learning_mode', event.target.value as LearningMode)}>
          <option value="off">{tr('autonomy.learning_off')}</option><option value="suggest">{tr('autonomy.learning_suggest')}</option><option value="auto">{tr('autonomy.learning_auto')}</option></select></label>
        {number('learning_min_steps', tr('autonomy.learning_min_steps'), 1, 50)}{number('learning_max_lessons', tr('autonomy.learning_max'), 1, 10)}
      </div>
    </section>
    <section className="settings-section">
      <div className="settings-section-title"><div><h2>{tr('autonomy.history.title')}</h2><p>{tr('autonomy.history.description')}</p></div></div>
      {check('native_history', tr('autonomy.native_history'))}
    </section>
    <section className="settings-section">
      <div className="settings-section-title"><div><h2>{tr('autonomy.resume.title')}</h2><p>{tr('autonomy.resume.description')}</p></div></div>
      {check('auto_resume', tr('autonomy.auto_resume'))}
      <div className="form-row">{number('auto_resume_max_age_minutes', tr('autonomy.auto_resume_age'), 1, 1440)}</div>
    </section>
    <div className="settings-actions"><span className="muted" role="status">{dirty ? tr('autonomy.unsaved') : ''}</span>
      <button type="submit" className="button primary" disabled={busy || !dirty}>{busy ? <LoaderCircle size={15} className="spin"/> : null} {tr('autonomy.save')}</button></div>
    {feedback && <p className={feedback.ok ? 'inline-success' : 'text-error'} role="status">{feedback.ok ? <CheckCircle2 size={14}/> : <CircleAlert size={14}/>} {feedback.message}</p>}
  </form>;
}
