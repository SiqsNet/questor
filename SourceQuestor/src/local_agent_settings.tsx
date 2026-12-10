import { useEffect, useState, type FormEvent } from 'react';
import { Bot, CheckCircle2, CircleAlert, LoaderCircle, Stethoscope } from 'lucide-react';
import { api } from './api';
import type { ClaudeCodeCheck, ClaudeCodeConfig, CodexConfig } from './types';
import { tr } from './i18n';

type LocalAgent = 'claude_code' | 'codex';
type Form = CodexConfig & Partial<Pick<ClaudeCodeConfig, 'platform' | 'allowed_tools' | 'max_budget_usd'>>;
const localAgentNames = { claude_code: 'Claude Code', codex: 'Codex' };
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);

/** Jeden formularz i cykl zapisz/sprawdź dla obu agentów. Różnice protokołów są jawne. */
export function LocalAgentSettings({ agent, changed }: { agent: LocalAgent; changed?: (config: Form) => void }) {
  const name = localAgentNames[agent];
  const [form, setForm] = useState<Form | null>(null);
  const [saved, setSaved] = useState<Form | null>(null);
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [check, setCheck] = useState<ClaudeCodeCheck | null>(null);
  const [feedback, setFeedback] = useState<{ ok: boolean; message: string } | null>(null);
  useEffect(() => {
    let active = true;
    (agent === 'codex' ? api.codexConfig() : api.claudeCodeConfig()).then(c => { if (active) { setForm(c); setSaved(c); } }).catch(e => { if (active) setFeedback({ ok: false, message: errorText(e) }); });
    return () => { active = false; };
  }, [agent]);
  if (!form || !saved) return <p className="muted">{feedback?.message ?? tr('local_agent_settings.wczytywanie_ustawien', { name })}</p>;
  const dirty = JSON.stringify(form) !== JSON.stringify(saved);
  const set = <K extends keyof Form>(key: K, value: Form[K]) => setForm({ ...form, [key]: value });
  async function submit(event: FormEvent) {
    event.preventDefault(); if (!form || busy) return; setBusy(true); setFeedback(null);
    try { const next = agent === 'codex' ? await api.saveCodexConfig(form) : await api.saveClaudeCodeConfig(form as ClaudeCodeConfig); setForm(next); setSaved(next); changed?.(next); setFeedback({ ok: true, message: tr('local_agent_settings.zapisano_ustawienia', { name }) }); }
    catch (e) { setFeedback({ ok: false, message: errorText(e) }); } finally { setBusy(false); }
  }
  async function runCheck() {
    setChecking(true); setCheck(null);
    try { setCheck(await (agent === 'codex' ? api.checkCodex() : api.checkClaudeCode())); }
    catch (e) { setCheck({ binary: null, version: null, login_ok: false, model: null, error: errorText(e) }); } finally { setChecking(false); }
  }
  return <form onSubmit={e => { void submit(e); }}>
    <section className="settings-section">
      <div className="settings-section-title"><Bot size={18}/><div><h2>{name}</h2><p>{tr('local_agent_settings.lokalny_agent_jako_dostawca_rozmowy')}</p></div></div>
      <label className="integration-check"><input type="checkbox" checked={form.enabled} onChange={e => set('enabled', e.target.checked)}/>{tr('local_agent_settings.wlacz_integracje_z')} {name}</label>
      <div className="form-row">
        {agent === 'claude_code' && <label className="field"><span>{tr('local_agent_settings.platforma')}</span><select value={form.platform} onChange={e => set('platform', e.target.value as ClaudeCodeConfig['platform'])}><option value="auto">{tr('local_agent_settings.automatycznie_system_aplikacji')}</option><option value="windows">{tr('local_agent_settings.windows')}</option><option value="linux">{tr('local_agent_settings.linux')}</option></select></label>}
        <label className="field"><span>{tr('local_agent_settings.sciezka_do_programu', { value: agent === 'codex' ? 'codex' : 'claude' })}</span><input maxLength={1024} value={form.binary} placeholder={tr('local_agent_settings.puste_wyszukaj_w_path')} onChange={e => set('binary', e.target.value)}/></label>
      </div>
      <div className="form-row">
        <label className="field"><span>{tr('local_agent_settings.model')}</span><input maxLength={100} value={form.model} placeholder={agent === 'codex' ? tr('local_agent_settings.puste_domyslny_model_codexa') : tr('local_agent_settings.opus_sonnet_haiku_albo_pelna')} onChange={e => set('model', e.target.value)}/></label>
        <label className="field narrow"><span>{tr('local_agent_settings.effort')}</span><select value={form.effort} onChange={e => set('effort', e.target.value)}>{(agent === 'codex' ? ['low', 'medium', 'high', 'xhigh'] : ['low', 'medium', 'high', 'xhigh', 'max']).map(v => <option key={v} value={v}>{v}</option>)}</select></label>
      </div>
      <label className="field"><span>{tr('local_agent_settings.zgody')}</span><select value={form.permission_mode} onChange={e => set('permission_mode', e.target.value)}>
        <option value="manual">{tr('local_agent_settings.potwierdzanie_dzialan_w_aplikacji_zalecane')}</option><option value="acceptEdits">{tr('local_agent_settings.edycje_w_folderze_bez_pytania')}</option><option value="plan">{tr('local_agent_settings.tylko_plan_bez_zmian_w')}</option>
      </select><small className="muted">{tr('local_agent_settings.wykonuj_zawsze_korzysta_ze_wspolnej', { value: agent === 'codex' ? tr('local_agent_settings.codex_sandbox_note') : tr('local_agent_settings.claude_reads_note') })}</small></label>
      {agent === 'claude_code' && <label className="field"><span>{tr('local_agent_settings.dozwolone_narzedzia_opcjonalnie')}</span><input value={(form.allowed_tools ?? []).join(' ')} placeholder={tr('local_agent_settings.np_read_edit_write_bash')} onChange={e => set('allowed_tools', e.target.value.split(/\s+/).filter(Boolean))}/></label>}
      <label className="field"><span>{tr('local_agent_settings.dodatkowe_foldery_pelne_sciezki_po')}</span><textarea rows={2} value={form.add_dirs.join('\n')} onChange={e => set('add_dirs', e.target.value.split(/\r?\n/).filter(Boolean))}/></label>
      <div className="form-row">
        {agent === 'claude_code' && <label className="field narrow"><span>{tr('local_agent_settings.limit_kosztu_na_wiadomosc_usd')}</span><input type="number" min={0.01} max={1000} step={0.01} value={form.max_budget_usd} onChange={e => set('max_budget_usd', Number(e.target.value))}/></label>}
        <label className="field narrow"><span>{tr('local_agent_settings.limit_czasu_minuty')}</span><input type="number" min={1} max={240} value={form.timeout_minutes} onChange={e => set('timeout_minutes', Number(e.target.value))}/></label>
      </div>
      <label className="field"><span>{tr('local_agent_settings.dopisek_do_promptu_systemowego_opcjonalnie')}</span><textarea rows={2} maxLength={20000} value={form.system_append} onChange={e => set('system_append', e.target.value)}/></label>
      <small className="muted">{tr('local_agent_settings.quaestor_nie_kopiuje_poswiadczen_agenta', { value: agent === 'codex' ? tr('local_agent_settings.codex_login_note') : tr('local_agent_settings.claude_login_note') })}</small>
    </section>
    <div className="settings-actions"><button type="button" className="button secondary" disabled={checking || dirty} onClick={() => { void runCheck(); }}>{checking ? <LoaderCircle size={15} className="spin"/> : <Stethoscope size={15}/>} {tr('local_agent_settings.sprawdz')}</button><button type="submit" className="button primary" disabled={busy || !dirty}>{busy ? <LoaderCircle size={15} className="spin"/> : <CheckCircle2 size={15}/>} {tr('local_agent_settings.zapisz')} {name}</button></div>
    {check && <p className={check.login_ok ? 'inline-success' : 'text-error'} role="status">{check.login_ok ? <CheckCircle2 size={14}/> : <CircleAlert size={14}/>} {check.login_ok ? tr('local_agent_settings.dziala', { name, value: check.version ?? '', value2: check.model ? tr('local_agent_settings.model_2') + check.model : '' }) : check.error ?? tr('local_agent_settings.nie_dziala', { name })}{check.binary && <small className="muted"> {tr('local_agent_settings.program', { binary: check.binary })}</small>}</p>}
    {feedback && <p className={feedback.ok ? 'inline-success' : 'text-error'} role="status">{feedback.message}</p>}
  </form>;
}
