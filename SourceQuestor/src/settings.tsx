import { useEffect, useRef, useState, type FormEvent } from 'react';
import { useTranslation } from 'react-i18next';
import { Activity, ArrowLeftRight, Bot, Gauge, Check, CheckCircle2, CircleAlert, Copy, FileText, LoaderCircle, Monitor, Languages, Moon, Plug, Puzzle, ShieldCheck, Sparkles, Sun, Terminal, Unplug, KeyRound } from 'lucide-react';
import { isWindows } from './platform';
import { api } from './api';
import { FallbackSection, McpSettings, ProviderSection } from './integrations';
import { SshProfilesSettings } from './ssh_profiles';
import { VaultSettings } from './vault';
import { BackupSettings, SshFilesSettings } from './backup';
import { ConfigTransferSettings } from './config_transfer';
import { LocalAgentSettings } from './local_agent_settings';
import { AutonomySettingsForm } from './autonomy_settings';
import { ClaudeCodeSettings } from './claude_code_settings';
import type { OpenRouterSettings, Plugin, ProviderFallback, Settings, Theme } from './types';
import { PrivacySettings } from './privacy';
import { PluginsSettings } from './plugins/plugins_settings';
import { themeSwatches } from './plugins/theme';
import { tr } from './i18n';
import { TitlebarSetting } from './titlebar';
import { InterfaceScaleSetting } from './interface_scale';
import { OpenAiPricing } from './openai_pricing';

export type SettingsSection = 'ai' | 'claude_code' | 'codex' | 'ssh' | 'vault' | 'local' | 'autonomy' | 'mcp' | 'api' | 'logs' | 'plugins' | 'appearance';
export const settingsSections = [
  { id: 'ai', titleKey: 'settings.section.ai.title' as const, descriptionKey: 'settings.section.ai.description' as const, icon: Sparkles },
  { id: 'claude_code', titleKey: 'settings.section.claude_code.title' as const, descriptionKey: 'settings.section.claude_code.description' as const, icon: Bot },
  { id: 'codex', titleKey: 'settings.section.codex.title' as const, descriptionKey: 'settings.section.codex.description' as const, icon: Bot },
  { id: 'ssh', titleKey: 'settings.section.ssh.title' as const, descriptionKey: 'settings.section.ssh.description' as const, icon: Terminal },
  { id: 'vault', titleKey: 'settings.section.vault.title' as const, descriptionKey: 'settings.section.vault.description' as const, icon: KeyRound },
  { id: 'local', titleKey: 'settings.section.local.title' as const, descriptionKey: isWindows ? 'settings.section.local.description.windows' as const : 'settings.section.local.description.unix' as const, icon: Monitor },
  { id: 'autonomy', titleKey: 'settings.section.autonomy.title' as const, descriptionKey: 'settings.section.autonomy.description' as const, icon: Gauge },
  { id: 'mcp', titleKey: 'settings.section.mcp.title' as const, descriptionKey: 'settings.section.mcp.description' as const, icon: Plug },
  { id: 'api', titleKey: 'settings.section.api.title' as const, descriptionKey: 'settings.section.api.description' as const, icon: ArrowLeftRight },
  { id: 'logs', titleKey: 'settings.section.logs.title' as const, descriptionKey: 'settings.section.logs.description' as const, icon: FileText },
  { id: 'plugins', titleKey: 'settings.section.plugins.title' as const, descriptionKey: 'settings.section.plugins.description' as const, icon: Puzzle },
  { id: 'appearance', titleKey: 'settings.section.appearance.title' as const, descriptionKey: 'settings.section.appearance.description' as const, icon: Sun },
] as const;
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
async function copyText(value: string) { await navigator.clipboard.writeText(value); }
type Props = { settings: Settings; proxyEnabled: boolean; autoApprove: boolean; setAutoApprove: (enabled: boolean) => Promise<void>; openrouter: OpenRouterSettings; setOpenRouter: (config: OpenRouterSettings) => void; openai: OpenRouterSettings; setOpenAI: (config: OpenRouterSettings) => void; fallback: ProviderFallback; setFallback: (config: ProviderFallback) => void; dbPath: string; save: (settings: Settings, token: string) => Promise<void>; theme: Theme; setTheme: (theme: Theme) => Promise<void>; checkHealth: () => Promise<void>; fail: (message: string) => void; section: SettingsSection; selectSection: (section: SettingsSection) => void; openLogs: () => void; plugins: Plugin[]; pluginsChanged: (plugins: Plugin[], resetNotice: boolean) => void; colorTheme: string; setColorTheme: (id: string) => Promise<void>; language: string; setLanguage: (id: string) => Promise<void>; mode: 'light' | 'dark' };

export function SettingsView({ settings, proxyEnabled, autoApprove, setAutoApprove, openrouter, setOpenRouter, openai, setOpenAI, fallback, setFallback, dbPath, save, theme, setTheme, checkHealth, fail, section, selectSection, openLogs, plugins, pluginsChanged, colorTheme, setColorTheme, language, setLanguage, mode }: Props) {
  const { t } = useTranslation();
  const [form, setForm] = useState(settings);
  // Zmiana ustawień z zewnątrz (np. zatwierdzona karta app_config) aktualizuje pola, których użytkownik nie edytował; szkice zostają.
  const lastSettings = useRef(settings);
  useEffect(() => {
    const previous = lastSettings.current;
    lastSettings.current = settings;
    if (previous === settings) return;
    setForm(current => {
      const next: Record<string, unknown> = { ...current };
      for (const key of Object.keys(settings) as (keyof Settings)[]) {
        if (current[key] === previous[key]) next[key] = settings[key];
      }
      return next as unknown as Settings;
    });
  }, [settings]);
  const [token, setToken] = useState('');
  const [sshVersion, setSshVersion] = useState(0);
  const [busy, setBusy] = useState(false);
  const [themeBusy, setThemeBusy] = useState(false);
  const [autoApproveBusy, setAutoApproveBusy] = useState(false);
  const [testing, setTesting] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<{ ok: boolean; message: string } | null>(null);
  const [saved, setSaved] = useState<SettingsSection | null>(null);
  const proxyDirty = token.length > 0 || form.proxy_url !== settings.proxy_url;
  const localDirty = form.shell !== settings.shell || form.timeout_seconds !== settings.timeout_seconds;
  const logsDirty = form.retention_days !== settings.retention_days;
  async function submit(event: FormEvent, kind: 'ai' | 'local' | 'logs') {
    event.preventDefault(); if (busy || themeBusy) return; setBusy(true); setSaved(null);
    const next = { ...settings, theme,
      ...(kind === 'ai' ? { proxy_url: form.proxy_url } : {}),
      ...(kind === 'local' ? { shell: form.shell, timeout_seconds: form.timeout_seconds } : {}),
      ...(kind === 'logs' ? { retention_days: form.retention_days } : {}) };
    try { await save(next, kind === 'ai' ? token : ''); if (kind === 'ai') { setToken(''); setFeedback(null); setForm(previous => ({ ...previous, proxy_url: next.proxy_url.trim() })); } setSaved(kind); }
    catch (error) { fail(errorText(error)); } finally { setBusy(false); }
  }
  async function applyAutoApprove(next: boolean) { setAutoApproveBusy(true); try { await setAutoApprove(next); } finally { setAutoApproveBusy(false); } }
  async function applyTheme(next: Theme) { setThemeBusy(true); try { await setTheme(next); } finally { setThemeBusy(false); } }
  async function applyLanguage(next: string) { setThemeBusy(true); try { await setLanguage(next); } finally { setThemeBusy(false); } }
  async function applyColorTheme(next: string) { setThemeBusy(true); try { await setColorTheme(next); } finally { setThemeBusy(false); } }
  async function test(which: string) { setTesting(which); setFeedback(null); try { if (which === 'health') { await checkHealth(); setFeedback({ ok: true, message: tr('settings.zakonczono_sprawdzenie_proxy_wynik_jest') }); } else setFeedback(await (which === 'token' ? api.testToken() : api.testModel())); } catch (error) { setFeedback({ ok: false, message: errorText(error) }); } finally { setTesting(null); } }
  function saveButton(kind: 'ai' | 'local' | 'logs', dirty: boolean, label: string) {
    return <div className="settings-save"><span className="muted" role="status">{dirty ? tr('settings.niezapisane_zmiany_w_tej_sekcji') : saved === kind ? tr('settings.zapisano_ustawienia_tej_sekcji') : tr('settings.zmiany_zapisujesz_osobno_w_kazdej')}</span><button type="submit" className="button primary" disabled={busy || themeBusy || !dirty}>{busy ? <LoaderCircle size={15} className="spin"/> : <CheckCircle2 size={15}/>} {label}</button></div>;
  }
  return <div className="page settings-page"><div className="page-heading"><div><div className="eyebrow">{tr('settings.twoje_srodowisko')}</div><h1>{tr('settings.ustawienia')}</h1><p className="muted">{tr('settings.wybierz_sekcje_ktora_chcesz_skonfigurowac')}</p></div></div>
    <div className="settings-layout"><nav className="settings-navigation" aria-label={tr('settings.sekcje_ustawien')}>{settingsSections.map(item => { const Icon = item.icon; const dirty = item.id === 'ai' ? proxyDirty : item.id === 'local' ? localDirty : item.id === 'logs' ? logsDirty : false; return <button type="button" key={item.id} aria-current={section === item.id ? 'page' : undefined} disabled={busy || themeBusy} onClick={() => selectSection(item.id)}><Icon size={17}/><span>{t(item.titleKey)}</span>{dirty && <span className="settings-dirty-dot" title={tr('settings.niezapisane_zmiany')} aria-label={tr('settings.niezapisane_zmiany')}/>}</button>; })}</nav>
    <div className="settings-content">
    {settingsSections.map(item => <section key={item.id} hidden={section !== item.id} className="settings-category" aria-label={t(item.titleKey)}>
      <div className="settings-category-heading"><h2>{t(item.titleKey)}</h2><p className="muted">{t(item.descriptionKey)}</p></div>
      {item.id === 'ai' && <><section className="settings-section"><div className="settings-section-title"><Sparkles size={18}/><div><h2>{tr('settings.dostawcy_ai')}</h2><p>{tr('settings.dostawce_mozesz_zmienic_miedzy_wiadomosciami')}</p></div></div><ul className="integration-list"><li><strong>AI Proxy</strong><span>{!proxyEnabled ? tr('settings.wylaczony') : settings.token_present ? tr('settings.token_zapisany') : tr('settings.brak_tokenu')}</span></li><li><strong>OpenRouter</strong><span>{openrouter.token_present && openrouter.model ? openrouter.model : tr('settings.do_skonfigurowania')}</span></li><li><strong>OpenAI</strong><span>{openai.token_present && openai.model ? openai.model : tr('settings.do_skonfigurowania')}</span></li></ul></section><form onSubmit={event => { void submit(event, 'ai'); }}><section className="settings-section"><div className="settings-section-title"><Unplug size={18}/><div><h2>{tr('settings.polaczenie_z_proxy')}</h2><p>{tr('settings.token_jest_chroniony_przez_windows')}</p></div></div><label className="field"><span>{tr('settings.adres_api_opcjonalnie')}</span><input type="url" value={form.proxy_url} onChange={event => setForm({ ...form, proxy_url: event.target.value })} placeholder="https://adres-twojego-ai-proxy.example"/><small className="muted">{tr('settings.zostaw_puste_jesli_nie_korzystasz')}</small></label><label className="field"><span>{tr('settings.token_projektu')} {settings.token_present && <span className="inline-success"><ShieldCheck size={12}/>{tr('settings.zapisany')}</span>}</span><input type="password" autoComplete="off" spellCheck={false} value={token} onChange={event => setToken(event.target.value)} placeholder={settings.token_present ? tr('settings.pozostaw_puste_aby_zachowac_token') : 'cp_…'}/><small>{tr('settings.token_jest_uzywany_wylacznie_przez')}</small></label><div className="test-buttons">{[{ key: 'health', title: tr('settings.sprawdz_proxy'), icon: <Activity size={14}/> }, { key: 'token', title: tr('settings.sprawdz_token'), icon: <ShieldCheck size={14}/> }, { key: 'model', title: tr('settings.test_odpowiedzi_ai_proxy'), icon: <Sparkles size={14}/> }].map(item => <button key={item.key} type="button" className="button secondary small" disabled={!proxyEnabled || !settings.proxy_url.trim() || !!testing || busy || proxyDirty} title={!proxyEnabled ? tr('settings.ai_proxy_jest_wylaczony') : !settings.proxy_url.trim() ? tr('settings.najpierw_podaj_i_zapisz_adres') : proxyDirty ? tr('settings.najpierw_zapisz_zmiany') : ''} onClick={() => { void test(item.key); }}>{testing === item.key ? <LoaderCircle size={14} className="spin"/> : item.icon}{item.title}</button>)}</div><small className="muted">{tr('settings.test_odpowiedzi_wysyla_jedno_krotkie')}</small>{feedback && <div className={`feedback ${feedback.ok ? 'success' : 'error'}`}>{feedback.ok ? <CheckCircle2 size={17}/> : <CircleAlert size={17}/>}<span>{feedback.message}</span></div>}</section>{saveButton('ai', proxyDirty, tr('settings.zapisz_ai_proxy'))}</form><ProviderSection provider="openrouter" config={openrouter} changed={setOpenRouter}/><ProviderSection provider="openai" config={openai} changed={setOpenAI}/><OpenAiPricing/><FallbackSection config={fallback} changed={setFallback}/></>}
      {item.id === 'ssh' && <><PrivacySettings/><SshProfilesSettings key={sshVersion}/><SshFilesSettings changed={() => setSshVersion(version => version + 1)}/></>}
      {item.id === 'vault' && <VaultSettings/>}
      {item.id === 'autonomy' && <AutonomySettingsForm/>}
      {item.id === 'mcp' && <McpSettings/>}
      {item.id === 'api' && <ConfigTransferSettings/>}
      {item.id === 'codex' && <LocalAgentSettings agent="codex"/>}
      {item.id === 'claude_code' && <ClaudeCodeSettings/>}
      {item.id === 'local' && <form onSubmit={event => { void submit(event, 'local'); }}><section className="settings-section"><div className="settings-section-title"><Terminal size={18}/><div><h2>{tr('settings.section.local.title')}</h2><p>{tr('settings.polecenia_sa_uruchamiane_na_prawach')}</p></div></div><div className="form-row"><label className="field"><span>{isWindows ? tr('settings.interpreter_powershell') : tr('settings.interpreter_polecen')}</span>{isWindows
          ? <select value={form.shell} onChange={event => setForm({ ...form, shell: event.target.value })}><option value="auto">{tr('settings.automatycznie_preferuj_powershell_7')}</option><option value="pwsh">PowerShell 7</option><option value="powershell">{tr('settings.windows_powershell_5_1')}</option></select>
          : <select value={form.shell === 'powershell' ? 'pwsh' : form.shell} onChange={event => setForm({ ...form, shell: event.target.value })}><option value="auto">{tr('settings.automatycznie_bash')}</option><option value="bash">bash</option><option value="pwsh">{tr('settings.powershell_7_pwsh')}</option></select>}</label><label className="field narrow"><span>{tr('settings.limit_wykonania_sekundy')}</span><input type="number" min={5} max={300} required value={form.timeout_seconds} onChange={event => setForm({ ...form, timeout_seconds: Number(event.target.value) })}/></label></div><label className="field"><span>{isWindows ? tr('settings.zatwierdzanie_polecen_powershell') : tr('settings.zatwierdzanie_polecen_lokalnych')}</span><select value={autoApprove ? 'always' : 'ask'} disabled={autoApproveBusy} onChange={event => { void applyAutoApprove(event.target.value === 'always'); }}><option value="ask">{tr('settings.pytaj_przed_kazdym_poleceniem_zalecane')}</option><option value="always">{tr('settings.wykonuj_zawsze_bez_zatwierdzania_wszystkie')}</option></select><small className="muted">{tr('settings.zapisuje_sie_od_razu_dotyczy', { value: isWindows ? 'PowerShell' : tr('settings.local_commands_shells') })}</small></label></section>{saveButton('local', localDirty, tr('settings.zapisz_prace_lokalna'))}</form>}
      {item.id === 'logs' && <form onSubmit={event => { void submit(event, 'logs'); }}><section className="settings-section"><div className="settings-section-title"><FileText size={18}/><div><h2>{tr('settings.historia_i_logi_techniczne')}</h2><p>{tr('settings.rozmowy_prompty_i_logi_sa')}</p></div></div><label className="field narrow"><span>{tr('settings.retencja_logow_dni')}</span><input type="number" min={1} max={365} required value={form.retention_days} onChange={event => setForm({ ...form, retention_days: Number(event.target.value) })}/></label><div className="database-location"><FileText size={16}/><div><span>{tr('settings.lokalizacja_bazy')}</span><code>{dbPath}</code></div><button type="button" className="icon-button" aria-label={tr('settings.kopiuj_sciezke_bazy')} onClick={() => { void copyText(dbPath).catch(error => fail(errorText(error))); }}><Copy size={14}/></button></div><button type="button" className="button secondary small" onClick={openLogs}><Activity size={14}/>{tr('settings.otworz_logi_aplikacji')}</button></section>{saveButton('logs', logsDirty, tr('settings.zapisz_ustawienia_logow'))}</form>}
      {item.id === 'logs' && <BackupSettings/>}
      {item.id === 'plugins' && <PluginsSettings plugins={plugins} changed={pluginsChanged} fail={fail}/>}
      {item.id === 'appearance' && <><section className="settings-section"><div className="settings-section-title"><Sun size={18}/><div><h2>{tr('settings.section.appearance.title')}</h2><p>{tr('settings.dopasuj_aplikacje_do_swojego_sposobu')}</p></div></div><div className="theme-options">{([{ id: 'light', label: tr('settings.jasny'), icon: <Sun size={20}/> }, { id: 'dark', label: tr('settings.ciemny'), icon: <Moon size={20}/> }, { id: 'system', label: tr('settings.systemowy'), icon: <Monitor size={20}/> }] as const).map(item => <button type="button" key={item.id} className={`theme-option ${theme === item.id ? 'active' : ''}`} aria-pressed={theme === item.id} disabled={busy || themeBusy} onClick={() => { void applyTheme(item.id); }}>{item.icon}<span>{item.label}</span>{theme === item.id && <Check size={14}/>}</button>)}</div><TitlebarSetting/></section><InterfaceScaleSetting/><section className="settings-section"><div className="settings-section-title"><Puzzle size={18}/><div><h2>{tr('settings.motyw_kolorow')}</h2><p>{tr('settings.motywy_dodasz_w_sekcji_wtyczki')}</p></div></div><div className="color-theme-options">{[null, ...plugins.filter(p => p.enabled && p.type === 'theme')].map(plugin => { const id = plugin?.id ?? 'default'; const name = plugin?.name ?? tr('settings.domyslny'); return <button type="button" key={id} className={`color-theme-option ${colorTheme === id ? 'active' : ''}`} aria-pressed={colorTheme === id} disabled={busy || themeBusy} onClick={() => { void applyColorTheme(id); }}><span className="color-swatches" aria-hidden="true">{themeSwatches(plugin, mode).map((color, index) => <i key={index} style={{ background: color }}/>)}</span><span>{name}</span>{colorTheme === id && <Check size={14}/>}</button>; })}</div></section><section className="settings-section"><div className="settings-section-title"><Languages size={18}/><div><h2>{t('settings.appearance.language.title')}</h2><p>{t('settings.appearance.language.hint')}</p></div></div><label className="field narrow"><span>{t('settings.appearance.language.label')}</span><select aria-label={t('settings.appearance.language.label')} value={language} disabled={busy || themeBusy} onChange={event => { void applyLanguage(event.target.value); }}><option value="pl">{t('settings.appearance.language.polish')}</option>{plugins.filter(p => p.enabled && p.type === 'language').map(p => <option key={p.id} value={p.id}>{p.name}</option>)}</select></label></section><p className="muted settings-theme-note" role="status">{themeBusy ? tr('settings.zapisywanie_motywu') : tr('settings.zmiana_motywu_zapisuje_sie_od')}</p></>}
    </section>)}
    </div></div>
  </div>;
}
