// Debata w pasku kompozytora: jeden element w linii (przełącznik + skrót + ⚙). Konfiguracja w oknie modalnym
// otwieranym prawym przyciskiem myszy na przełączniku albo przyciskiem ⚙.
// Backend: src-tauri/src/debate.rs (komendy debate_settings/save_debate_settings).
import { useEffect, useState } from 'react';
import { Scale, Settings2, X } from 'lucide-react';
import { api } from './api';
import type { DebateSettings } from './types';
import { tr } from './i18n';

const participants: Record<string, string> = { openai: 'OpenAI', openrouter: 'OpenRouter', claude_code: 'Claude Code' };
const moderators: Record<string, string> = { get none() { return tr('debate_controls.bez_moderatora'); }, claude_code: 'Claude Code', openai: 'OpenAI', openrouter: 'OpenRouter' };

export function DebateControls({ conversationId, claudeCodeEnabled, disabled, fail, running = false }: { conversationId: string; claudeCodeEnabled: boolean; disabled: boolean; fail: (message: string) => void; running?: boolean }) {
  const [settings, setSettings] = useState<DebateSettings | null>(null);
  const [warning, setWarning] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    let current = true;
    setSettings(null); setWarning(null); setOpen(false);
    api.debateSettings(conversationId).then(value => { if (current) setSettings(value); }).catch(error => fail(String(error)));
    return () => { current = false; };
  }, [conversationId]);
  useEffect(() => {
    if (!open) return;
    const close = (event: KeyboardEvent) => { if (event.key === 'Escape') setOpen(false); };
    window.addEventListener('keydown', close);
    return () => window.removeEventListener('keydown', close);
  }, [open]);
  if (!settings) return null;
  async function save(change: Partial<DebateSettings>) {
    const next = { ...settings!, ...change };
    setSettings(next); setSaving(true);
    try { const saved = await api.saveDebateSettings(conversationId, next); setSettings(saved.settings); setWarning(saved.warning); }
    catch (error) { fail(String(error)); setSettings(await api.debateSettings(conversationId).catch(() => settings)); }
    finally { setSaving(false); }
  }
  const off = disabled || saving;
  const options = Object.entries(participants).filter(([key]) => key !== 'claude_code' || claudeCodeEnabled);
  const summary = `${participants[settings.a_provider] ?? settings.a_provider} vs ${participants[settings.b_provider] ?? settings.b_provider} · ${settings.max_rounds} r.${settings.moderator !== 'none' ? ' · mod. ' + (moderators[settings.moderator] ?? settings.moderator) : ''}`;
  const participant = (label: string, provider: string, model: string, set: (provider: string, model: string) => void) => <div className="debate-modal-row">
    <label>{tr('debate_controls.uczestnik')} {label}<select aria-label={tr('debate_controls.uczestnik_debaty', { label })} disabled={off} value={provider} onChange={event => set(event.target.value, '')}>
      {options.map(([key, name]) => <option key={key} value={key}>{name}</option>)}
      {!options.some(([key]) => key === provider) && <option value={provider}>{participants[provider] ?? provider}</option>}
    </select></label>
    {provider !== 'claude_code' && <label>{tr('debate_controls.model_opcjonalnie')}<input aria-label={tr('debate_controls.model_uczestnika', { label })} placeholder={tr('debate_controls.jak_w_ustawieniach_dostawcy')} disabled={off} defaultValue={model} key={provider + model} onBlur={event => { if (event.target.value.trim() !== model) set(provider, event.target.value.trim()); }}/></label>}
  </div>;
  return <>
    <span className={`debate-inline ${settings.enabled ? 'enabled' : ''}`} onContextMenu={event => { event.preventDefault(); setOpen(true); }} title={tr('debate_controls.prawy_przycisk_myszy_albo_ustawienia')}>
      <label className="option-toggle"><input type="checkbox" aria-label={tr('debate_controls.debata_po_zakonczeniu_pracy')} checked={settings.enabled} disabled={off} onChange={event => void save({ enabled: event.target.checked })}/><Scale size={14}/><span>{tr('debate_controls.debata')}</span></label>
      {settings.enabled && <span className="debate-summary">{summary}</span>}
      <button type="button" className="icon-button debate-gear" aria-label={tr('debate_controls.ustawienia_debaty')} onClick={() => setOpen(true)}><Settings2 size={13}/></button>
    </span>
    {open && <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) setOpen(false); }}>
      <section className="modal debate-modal" role="dialog" aria-modal="true" aria-label={tr('debate_controls.ustawienia_debaty')}>
        <header className="debate-modal-head"><Scale size={16}/><h2>{tr('debate_controls.debata_dostawcow_ai')}</h2><button type="button" className="icon-button" aria-label={tr('debate_controls.zamknij')} onClick={() => setOpen(false)}><X size={15}/></button></header>
        <label className="option-toggle"><input type="checkbox" checked={settings.enabled} disabled={off} onChange={event => void save({ enabled: event.target.checked })}/><span>{tr('debate_controls.debata_po_zakonczeniu_pracy_automatycznie')}</span></label>
        {participant('A', settings.a_provider, settings.a_model, (provider, model) => void save({ a_provider: provider, a_model: model }))}
        {participant('B', settings.b_provider, settings.b_model, (provider, model) => void save({ b_provider: provider, b_model: model }))}
        <div className="debate-modal-row">
          <label>{tr('debate_controls.moderator')}<select aria-label={tr('debate_controls.moderator_debaty')} disabled={off} value={settings.moderator} onChange={event => void save({ moderator: event.target.value, moderator_model: '' })}>
            <option value="none">{tr('debate_controls.wylaczony')}</option>{claudeCodeEnabled && <option value="claude_code">Claude Code</option>}<option value="openai">OpenAI</option><option value="openrouter">OpenRouter</option>
            {settings.moderator === 'claude_code' && !claudeCodeEnabled && <option value="claude_code">{tr('debate_controls.claude_code_wylaczony')}</option>}
          </select></label>
          {(settings.moderator === 'openai' || settings.moderator === 'openrouter') && <label>{tr('debate_controls.model_opcjonalnie')}<input aria-label={tr('debate_controls.model_moderatora')} placeholder={tr('debate_controls.jak_w_ustawieniach_dostawcy')} disabled={off} defaultValue={settings.moderator_model} key={settings.moderator + settings.moderator_model} onBlur={event => { if (event.target.value.trim() !== settings.moderator_model) void save({ moderator_model: event.target.value.trim() }); }}/></label>}
        </div>
        <div className="debate-modal-row"><label>{tr('debate_controls.rundy_wymiany')}<select aria-label={tr('debate_controls.rundy_debaty')} disabled={off} value={settings.max_rounds} onChange={event => void save({ max_rounds: Number(event.target.value) })}>{[1, 2, 3, 4].map(n => <option key={n} value={n}>{n}</option>)}</select></label></div>
        {warning && <p className="debate-warning">{warning}</p>}
        {running && <p className="muted debate-note">{tr('debate_controls.trwa_debata_zmiany_obowiazuja_od')}</p>}
        <p className="muted debate-note">{tr('debate_controls.zmiany_zapisuja_sie_od_razu')}</p>
        <div className="modal-actions"><button type="button" className="button primary small" onClick={() => setOpen(false)}>{tr('debate_controls.gotowe')}</button></div>
      </section>
    </div>}
  </>;
}
