import { useEffect, useState, type FormEvent } from 'react';
import { Bot, RefreshCw, Wrench } from 'lucide-react';
import { api } from './api';
import { McpSetup } from './mcp_setup';
import type { McpServer, McpTool, OpenRouterSettings, ProviderFallback } from './types';
import { tr } from './i18n';

const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);

export function ProviderSection({ provider, config, changed }: {
  provider: 'openai' | 'openrouter';
  config: OpenRouterSettings;
  changed: (config: OpenRouterSettings) => void;
}) {
  const name = provider === 'openai' ? 'OpenAI' : 'OpenRouter';
  const [model, setModel] = useState(config.model);
  const [token, setToken] = useState('');
  const [remove, setRemove] = useState(false);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{ ok: boolean; message: string } | null>(null);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      const next = await (provider === 'openai' ? api.saveOpenAI : api.saveOpenRouter)(model.trim(), token, remove);
      changed(next);
      setModel(next.model);
      setToken('');
      setRemove(false);
      setFeedback({ ok: true, message: tr('integrations.zapisano_ustawienia') + name + '.' });
    } catch (error) { setFeedback({ ok: false, message: errorText(error) }); }
    finally { setBusy(false); }
  }

  async function test() {
    setBusy(true);
    try { setFeedback(await (provider === 'openai' ? api.checkOpenAI() : api.checkOpenRouter())); }
    catch (error) { setFeedback({ ok: false, message: errorText(error) }); }
    finally { setBusy(false); }
  }

  return <section className="settings-section">
    <div className="settings-section-title"><Bot size={18}/><div><h2>{name}</h2><p>{tr('integrations.wybierz_dostawce_w_oknie_czatu')}</p></div></div>
    <form onSubmit={event => { void save(event); }}>
      <label className="field"><span>{tr('integrations.model', { name })}</span><input placeholder={provider === 'openai' ? tr('integrations.identyfikator_modelu_openai') : 'dostawca/model'} value={model} onChange={event => setModel(event.target.value)}/></label>
      <label className="field"><span>{tr('integrations.klucz_api')} {config.token_present && <span className="inline-success">{tr('integrations.zapisany')}</span>}</span><input type="password" autoComplete="off" spellCheck={false} disabled={remove} value={token} onChange={event => setToken(event.target.value)} placeholder={tr('integrations.wpisz_klucz_lub_pozostaw_puste')}/></label>
      {config.token_present && <label className="integration-check"><input type="checkbox" checked={remove} onChange={event => setRemove(event.target.checked)}/>{tr('integrations.usun_zapisany_klucz_przy_zapisie')}</label>}
      <div className="test-buttons">
        <button className="button primary small" disabled={busy}>{tr('integrations.zapisz', { name })}</button>
        <button className="button secondary small" type="button" disabled={busy || !config.token_present || !!token || remove} onClick={() => { void test(); }}>{tr('integrations.sprawdz_klucz')}</button>
      </div>
      {feedback && <div role="status" className={'feedback ' + (feedback.ok ? 'success' : 'error')}>{feedback.message}</div>}
    </form>
  </section>;
}

export function FallbackSection({ config, changed }: { config: ProviderFallback; changed: (config: ProviderFallback) => void }) {
  const [form, setForm] = useState(config);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState('');
  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      changed(await api.saveProviderFallback(form.enabled, form.first));
      setFeedback(tr('integrations.zapisano_kolejnosc_dostawcow'));
    } catch (error) { setFeedback(errorText(error)); }
    finally { setBusy(false); }
  }
  return <section className="settings-section">
    <div className="settings-section-title"><RefreshCw size={18}/><div><h2>{tr('integrations.dostawcy_zapasowi')}</h2><p>{tr('integrations.gdy_ai_proxy_jest_niedostepny')}</p></div></div>
    <form onSubmit={event => { void save(event); }}>
      <label className="integration-check"><input type="checkbox" checked={form.enabled} onChange={event => setForm({ ...form, enabled: event.target.checked })}/>{tr('integrations.wlacz_przejecie_analizy_po_bledzie')}</label>
      <label className="field"><span>{tr('integrations.kolejnosc_prob')}</span><select value={form.first} onChange={event => setForm({ ...form, first: event.target.value as ProviderFallback['first'] })}><option value="openrouter">{tr('integrations.openrouter_openai')}</option><option value="openai">{tr('integrations.openai_openrouter')}</option></select></label>
      <button className="button primary small" disabled={busy}>{tr('integrations.zapisz_kolejnosc')}</button>
      {feedback && <p role="status" className="feedback">{feedback}</p>}
    </form>
  </section>;
}

export function McpSettings() { return <McpSetup/>; }

export function McpTools({ attach }: { attach: (text: string) => boolean }) {
  const [servers, setServers] = useState<McpServer[]>([]);
  const [server, setServer] = useState('');
  const [tools, setTools] = useState<McpTool[]>([]);
  const [tool, setTool] = useState('');
  const [args, setArgs] = useState('{}');
  const [result, setResult] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const selected = tools.find(entry => entry.name === tool);

  useEffect(() => {
    void api.mcpServers().then(rows => { setServers(rows); setServer(rows[0]?.id ?? ''); }).catch(err => setError(errorText(err)));
  }, []);

  async function run(list: boolean) {
    setBusy(true); setError(''); setResult('');
    try {
      if (list) {
        const response = await api.mcpClientTools(server);
        setTools(response.tools); setTool(response.tools[0]?.name ?? ''); setArgs('{}');
      } else {
        const parsed: unknown = JSON.parse(args);
        if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error(tr('integrations.argumenty_musza_byc_obiektem_json'));
        const response = await api.mcpClientCall(server, tool, parsed as Record<string, unknown>);
        const text = response.content?.flatMap(part => typeof part.text === 'string' ? [part.text] : []).join('\n');
        if (response.isError) setError(tr('integrations.narzedzie_zglosilo_blad'));
        const preview = text || (response.structuredContent ? JSON.stringify(response.structuredContent, null, 2) : '');
        if (!preview) setError(tr('integrations.narzedzie_zwrocilo_wynik_bez_tekstu'));
        setResult(preview.length > 18000 ? preview.slice(0, 18000) + tr('integrations.podglad_skrocony_do_18_000') : preview);
      }
    } catch (err) { setError(errorText(err)); }
    finally { setBusy(false); }
  }

  return <div className="integration-toolbox">
    <div className="section-heading"><h2>{tr('integrations.narzedzia_mcp')}</h2></div>
    {servers.length === 0 ? <p className="muted">{tr('integrations.dodaj_serwer_w_ustawieniach_serwery')}</p> : <>
      <div className="integration-actions">
        <label className="field"><span>{tr('integrations.serwer')}</span><select value={server} disabled={busy} onChange={event => { setServer(event.target.value); setTools([]); setTool(''); setResult(''); }}>{servers.map(row => <option key={row.id} value={row.id}>{row.name}</option>)}</select></label>
        <button className="button secondary small" type="button" disabled={busy || !server} onClick={() => { void run(true); }}><RefreshCw size={13}/>{tr('integrations.pobierz_narzedzia')}</button>
      </div>
      {tools.length > 0 && <>
        <label className="field"><span>{tr('integrations.narzedzie')}</span><select disabled={busy} value={tool} onChange={event => { setTool(event.target.value); setArgs('{}'); setResult(''); }}>{tools.map(row => <option key={row.name} value={row.name}>{row.name}</option>)}</select></label>
        {selected?.description && <p className="muted">{selected.description}</p>}
        {selected?.inputSchema && <details><summary>{tr('integrations.specyfikacja_argumentow')}</summary><pre>{JSON.stringify(selected.inputSchema, null, 2)}</pre></details>}
        <label className="field"><span>{tr('integrations.argumenty_json')}</span><textarea rows={3} value={args} disabled={busy} onChange={event => setArgs(event.target.value)}/></label>
        <button className="button secondary small" type="button" disabled={busy || !tool} onClick={() => { void run(false); }}><Wrench size={13}/>{tr('integrations.wywolaj_narzedzie')}</button>
      </>}
      {busy && <p role="status" className="muted">{tr('integrations.oczekiwanie_na_serwer_mcp')}</p>}
      {error && <p role="alert" className="feedback error">{error}</p>}
      {result && <label className="field"><span>{tr('integrations.podglad_wyniku_mozesz_usunac_wrazliwe')}</span><textarea rows={5} value={result} onChange={event => setResult(event.target.value)}/></label>}
      {result && <button className="button primary small" type="button" onClick={() => { if (attach(result)) setResult(''); }}>{tr('integrations.wstaw_wynik_do_szkicu')}</button>}
    </>}
  </div>;
}

