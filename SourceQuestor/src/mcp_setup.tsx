import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import { isWindows } from './platform';
import { Activity, ArrowLeft, ArrowRight, Check, CheckCircle2, CircleAlert, Copy, ExternalLink, LoaderCircle, Plug, Plus, RefreshCw, ShieldCheck, Terminal, Trash2, X } from 'lucide-react';
import { api } from './api';
import type { McpServer, McpStatus } from './types';
import { currentLocale } from './i18n';
import { tr } from './i18n';

const blank: McpServer = { id: '', name: '', transport: 'http', target: '', args: [], token_present: false };
const errorText = (value: unknown) => value instanceof Error ? value.message : String(value);
const quotePowerShell = (value: string) => "'" + value.replaceAll("'", "''") + "'";

async function copyText(value: string) {
  if (navigator.clipboard?.writeText) { await navigator.clipboard.writeText(value); return; }
  const input = document.createElement('textarea'); input.value = value; input.style.position = 'fixed'; input.style.opacity = '0';
  document.body.append(input); input.select();
  const copied = document.execCommand('copy'); input.remove();
  if (!copied) throw new Error(tr('mcp_setup.nie_udalo_sie_skopiowac_zaznacz'));
}

export function McpSetup() {
  const [servers, setServers] = useState<McpServer[]>([]);
  const [loading, setLoading] = useState(true);
  const [dialog, setDialog] = useState<'choose' | 'external' | 'status' | null>(null);
  const [step, setStep] = useState(1);
  const [form, setForm] = useState<McpServer>(blank);
  const [original, setOriginal] = useState<McpServer>(blank);
  const [argsText, setArgsText] = useState('');
  const [argsMode, setArgsMode] = useState<'lines' | 'json'>('lines');
  const [token, setToken] = useState('');
  const [clearToken, setClearToken] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState<string | null>(null);
  const [statusBusy, setStatusBusy] = useState(false);
  const [status, setStatus] = useState<McpStatus | null>(null);
  const [checkedAt, setCheckedAt] = useState('');
  const [error, setError] = useState('');
  const [feedback, setFeedback] = useState('');
  const [notice, setNotice] = useState('');
  const modal = useRef<HTMLElement>(null);
  const sequence = useRef(0);
  const dialogRef = useRef(dialog); dialogRef.current = dialog;
  const busy = saving || !!testing;
  const targetChanged = original.transport !== form.transport || original.target.trim() !== form.target.trim();

  useEffect(() => {
    let stopped = false;
    void api.mcpServers().then(rows => { if (!stopped) setServers(rows); }).catch(reason => { if (!stopped) setNotice(errorText(reason)); }).finally(() => { if (!stopped) setLoading(false); });
    return () => { stopped = true; ++sequence.current; };
  }, []);

  useEffect(() => {
    if (!dialog) return;
    const previous = document.activeElement as HTMLElement | null;
    return () => { if (previous?.isConnected) previous.focus(); };
  }, [!!dialog]);

  useEffect(() => {
    if (!dialog) return;
    const timer = window.setTimeout(() => {
      const first = modal.current?.querySelector<HTMLElement>('[data-mcp-autofocus]');
      (first ?? modal.current)?.focus();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [dialog, step]);

  function close() {
    if (saving) return;
    ++sequence.current; setDialog(null); setStatusBusy(false); setToken(''); setClearToken(false); setError(''); setFeedback('');
  }

  function trapFocus(event: KeyboardEvent<HTMLElement>) {
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); close(); return; }
    if (event.key !== 'Tab') return;
    const focusable = Array.from(modal.current?.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex="0"]') ?? []).filter(element => element.getClientRects().length > 0);
    if (!focusable.length) { event.preventDefault(); modal.current?.focus(); return; }
    const current = document.activeElement;
    if (event.shiftKey && (current === focusable[0] || current === modal.current)) { event.preventDefault(); focusable.at(-1)?.focus(); }
    else if (!event.shiftKey && (current === focusable.at(-1) || current === modal.current)) { event.preventDefault(); focusable[0].focus(); }
  }

  function choose() { setError(''); setFeedback(''); setDialog('choose'); }
  function edit(server: McpServer) {
    const json = server.args.some(arg => arg === '' || arg.includes('\n') || arg.includes('\r'));
    setForm({ ...server, args: [...server.args] }); setOriginal({ ...server, args: [...server.args] });
    setArgsMode(json ? 'json' : 'lines'); setArgsText(json ? JSON.stringify(server.args, null, 2) : server.args.join('\n'));
    setToken(''); setClearToken(false); setStep(1); setError(''); setFeedback(''); setDialog('external');
  }

  async function checkStatus() {
    const current = ++sequence.current; setStatusBusy(true); setError(''); setFeedback('');
    try {
      const result = await api.mcpStatus();
      if (current !== sequence.current || dialogRef.current !== 'status') return;
      setStatus(result); setCheckedAt(new Date().toISOString());
    } catch (reason) { if (current === sequence.current && dialogRef.current === 'status') { setError(errorText(reason)); setStatus(null); } }
    finally { if (current === sequence.current) setStatusBusy(false); }
  }
  function openStatus() { setStatus(null); setCheckedAt(''); setError(''); setFeedback(''); setDialog('status'); }
  useEffect(() => { if (dialog === 'status') void checkStatus(); }, [dialog]);

  function parseArgs(): string[] {
    if (form.transport !== 'stdio') return [];
    const parsed: unknown = argsMode === 'json' ? JSON.parse(argsText || '[]') : argsText.split(/\r?\n/).filter(line => line.length > 0);
    if (!Array.isArray(parsed) || !parsed.every(arg => typeof arg === 'string')) throw new Error(tr('mcp_setup.argumenty_musza_byc_tablica_tekstow'));
    if (parsed.length > 40 || parsed.some(arg => arg.length > 4096 || arg.includes('\0'))) throw new Error(tr('mcp_setup.podaj_do_40_argumentow_kazdy'));
    return parsed;
  }
  function validateConnection() {
    const target = form.target.trim();
    if (!target || target.length > 2048) throw new Error(tr('mcp_setup.podaj_adres_lub_sciezke_do'));
    if (form.transport === 'http') {
      let url: URL; try { url = new URL(target); } catch { throw new Error(tr('mcp_setup.podaj_poprawny_adres_mcp_np')); }
      const local = ['localhost', '127.0.0.1', '[::1]', '::1'].includes(url.hostname.toLowerCase());
      if ((url.protocol !== 'https:' && !(url.protocol === 'http:' && local)) || url.username || url.password || url.search || url.hash) throw new Error(tr('mcp_setup.uzyj_https_bez_loginu_hasla'));
      if (token.length > 4096 || (token.trim() && !/^[\x21-\x7e]+$/.test(token.trim()))) throw new Error(tr('mcp_setup.nieprawidlowy_format_tokenu_bearer'));
    } else {
      if (isWindows && (!/^(?:[a-z]:[\\/]|\\\\[^\\]+\\[^\\]+\\)/i.test(target) || !/\.exe$/i.test(target))) throw new Error(tr('mcp_setup.podaj_pelna_sciezke_do_programu'));
      if (!isWindows && !target.startsWith('/')) throw new Error(tr('mcp_setup.podaj_pelna_sciezke_do_pliku'));
      parseArgs();
    }
  }
  function advance(event: FormEvent) {
    event.preventDefault(); setError('');
    try {
      if (step === 1) { if (!form.name.trim() || form.name.trim().length > 100) throw new Error(tr('mcp_setup.podaj_nazwe_serwera_do_100')); }
      else validateConnection();
      setStep(current => Math.min(3, current + 1));
    } catch (reason) { setError(errorText(reason)); }
  }
  async function save(event: FormEvent) {
    event.preventDefault(); if (saving) return; setError('');
    try {
      validateConnection(); const args = parseArgs(); setSaving(true);
      const rows = await api.saveMcpServer({ ...form, name: form.name.trim(), target: form.target.trim(), args }, token, clearToken);
      setServers(rows); setToken(''); setClearToken(false); setDialog(null); setNotice(tr('mcp_setup.zapisano_konfiguracje_mcp_przycisk_test'));
    } catch (reason) { setError(errorText(reason)); }
    finally { setSaving(false); }
  }
  async function test(server: McpServer) {
    if (busy) return; setTesting(server.id); setNotice('');
    try { const result = await api.mcpClientTools(server.id); setNotice(tr('mcp_setup.polaczenie_dziala_dostepne_narzedzia_nie', { name: server.name, length: result.tools.length })); }
    catch (reason) { setNotice(`${server.name}: ${errorText(reason)}`); }
    finally { setTesting(null); }
  }
  async function remove(server: McpServer) {
    if (busy || !window.confirm(tr('mcp_setup.confirm_remove_server', { name: server.name }))) return;
    setTesting(server.id); setNotice('');
    try { setServers(await api.removeMcpServer(server.id)); setNotice(tr('mcp_setup.usunieto_konfiguracje_serwera_mcp')); }
    catch (reason) { setNotice(errorText(reason)); }
    finally { setTesting(null); }
  }
  async function copy(value: string, name: string) {
    try { await copyText(value); setFeedback(tr('mcp_setup.skopiowano', { name })); }
    catch (reason) { setError(errorText(reason)); }
  }
  const command = status?.command ? '& ' + [status.command, ...status.args].map(quotePowerShell).join(' ') : '';
  const configuration = status && Object.keys(status.config).length ? JSON.stringify(status.config, null, 2) : '';
  const secretSummary = form.transport === 'stdio' ? tr('mcp_setup.nie_dotyczy_transportu_stdio') : clearToken ? tr('mcp_setup.zapisany_token_zostanie_usuniety') : token.trim() ? tr('mcp_setup.nowy_token_zostanie_zapisany_przez') : original.token_present && !targetChanged ? tr('mcp_setup.zapisany_token_zostanie_zachowany') : original.token_present && targetChanged ? tr('mcp_setup.poprzedni_token_zostanie_usuniety_po') : tr('mcp_setup.bez_tokenu_bearer');

  return <section className="settings-section mcp-setup">
    <div className="settings-section-title"><Plug size={18}/><div><h2>{tr('mcp_setup.serwery_mcp')}</h2><p>{tr('mcp_setup.udostepnij_quaestor_innemu_narzedziu_albo')}</p></div></div>
    <div className="mcp-setup-actions"><button type="button" className="button primary small" disabled={busy} onClick={choose}><Plus size={14}/>{tr('mcp_setup.kreator_mcp')}</button><button type="button" className="button secondary small" disabled={busy} onClick={openStatus}><Activity size={14}/>{tr('mcp_setup.status_mcp_tej_aplikacji')}</button></div>
    <h3 className="mcp-external-heading">{tr('mcp_setup.podlaczone_serwery_zewnetrzne')}</h3>
    {loading ? <p className="muted">{tr('mcp_setup.wczytywanie_konfiguracji')}</p> : !servers.length && <p className="muted">{tr('mcp_setup.nie_dodano_jeszcze_zewnetrznego_serwera')}</p>}
    <ul className="integration-list">{servers.map(server => <li key={server.id}><div><strong>{server.name}</strong><small>{server.transport === 'http' ? tr('mcp_setup.streamable_http') : 'STDIO'} · {server.target}</small>{server.token_present && <small>{tr('mcp_setup.token_zapisany_przez_windows_dpapi')}</small>}</div><div className="integration-actions"><button type="button" className="button secondary small" disabled={busy} onClick={() => { void test(server); }}>{testing === server.id ? <LoaderCircle size={13} className="spin"/> : <RefreshCw size={13}/>}{tr('mcp_setup.test_polaczenia')}</button><button type="button" className="button secondary small" disabled={busy} onClick={() => edit(server)}>{tr('mcp_setup.edytuj')}</button><button type="button" className="icon-button" aria-label={tr('mcp_setup.usun_konfiguracje_mcp', { name: server.name })} disabled={busy} onClick={() => { void remove(server); }}><Trash2 size={14}/></button></div></li>)}</ul>
    {servers.length > 0 && <p className="muted mcp-setup-note">{tr('mcp_setup.test_pobiera_liste_narzedzi_z')}</p>}
    {notice && <p role="status" className="feedback">{notice}</p>}
    {dialog && <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) close(); }}><section ref={modal} className="modal mcp-setup-modal" role="dialog" aria-modal="true" aria-labelledby="mcp-setup-title" tabIndex={-1} onKeyDown={trapFocus}>
      <div className="section-heading"><h2 id="mcp-setup-title">{dialog === 'choose' ? tr('mcp_setup.co_chcesz_polaczyc_przez_mcp') : dialog === 'status' ? tr('mcp_setup.mcp_quaestor') : form.id ? tr('mcp_setup.edytuj_polaczenie_mcp') : tr('mcp_setup.nowe_polaczenie_mcp')}</h2><button type="button" className="icon-button" aria-label={tr('mcp_setup.zamknij_kreator_mcp')} disabled={saving} onClick={close}><X size={18}/></button></div>
      {dialog === 'choose' && <div className="mcp-direction-grid"><button data-mcp-autofocus type="button" className="mcp-direction-card" onClick={openStatus}><ExternalLink size={23}/><strong>{tr('mcp_setup.udostepnij_te_aplikacje')}</strong><span>{tr('mcp_setup.pobierz_konfiguracje_ktora_wkleisz_do')}</span><ArrowRight size={17}/></button><button type="button" className="mcp-direction-card" onClick={() => edit(blank)}><Plug size={23}/><strong>{tr('mcp_setup.podlacz_zewnetrzny_mcp')}</strong><span>{tr('mcp_setup.dodaj_usluge_https_lub_program')}</span><ArrowRight size={17}/></button></div>}
      {dialog === 'status' && <div className="mcp-status-content">
        <div className={`mcp-live-status ${status?.running ? 'online' : 'offline'}`} role="status">{statusBusy ? <LoaderCircle size={18} className="spin"/> : status?.running ? <CheckCircle2 size={18}/> : <CircleAlert size={18}/>}<div><strong>{statusBusy ? tr('mcp_setup.sprawdzanie_lokalnego_polaczenia_mcp') : status?.running ? tr('mcp_setup.mcp_tej_aplikacji_dziala') : tr('mcp_setup.mcp_tej_aplikacji_nie_odpowiada')}</strong><small>{checkedAt ? tr('mcp_setup.sprawdzono', { value: new Date(checkedAt).toLocaleTimeString(currentLocale()) }) : tr('mcp_setup.test_sprawdza_lokalny_most_ipc')}</small></div><button type="button" className="button secondary small" disabled={statusBusy} onClick={() => { void checkStatus(); }}><RefreshCw size={13}/>{tr('mcp_setup.sprawdz_ponownie')}</button></div>
        {status?.error && <p className="feedback error" role="alert">{status.error}</p>}
        <p className="mcp-setup-note">{tr('mcp_setup.w_innym_narzedziu_wybierz_transport')} <strong>STDIO</strong> {tr('mcp_setup.i_uzyj_konfiguracji_ponizej')} {isWindows ? tr('mcp_setup.quaestor_musi_byc_otwarty_na') : tr('mcp_setup.quaestor_musi_byc_otwarty_na_2')} {tr('mcp_setup.ta_aplikacja_nie_udostepnia_publicznego')}</p>
        <p className="mcp-sharing-note"><ShieldCheck size={16}/><span>{tr('mcp_setup.podlaczony_klient_otrzyma_dostep_do')} <code>send_prompt</code>{tr('mcp_setup.wysylanie_promptow_moze_powodowac_koszty')}</span></p>
        <label className="field"><span>{tr('mcp_setup.gotowa_konfiguracja_klienta_mcp')}</span><textarea data-mcp-autofocus aria-label={tr('mcp_setup.konfiguracja_mcpservers')} readOnly rows={8} spellCheck={false} value={configuration || tr('mcp_setup.konfiguracja_pojawi_sie_po_odczytaniu')}/></label><button type="button" className="button secondary small" disabled={!configuration || statusBusy} onClick={() => { void copy(configuration, tr('mcp_setup.konfiguracje_mcp')); }}><Copy size={13}/>{tr('mcp_setup.kopiuj_konfiguracje_mcpservers')}</button>
        <label className="field mcp-command-field"><span>{tr('mcp_setup.polecenie_uruchomienia_serwera_stdio_w')}</span><textarea aria-label={tr('mcp_setup.polecenie_mcp')} readOnly rows={2} spellCheck={false} value={command}/></label><button type="button" className="button secondary small" disabled={!command || statusBusy} onClick={() => { void copy(command, tr('mcp_setup.polecenie_stdio')); }}><Terminal size={13}/>{tr('mcp_setup.kopiuj_polecenie')}</button>
        {status && <><details className="mcp-internal-details"><summary>{tr('mcp_setup.wewnetrzne_polaczenie_aplikacji')}</summary><dl><dt>{status.running ? tr('mcp_setup.potwierdzony_kanal_wewnetrzny_ipc_named') : tr('mcp_setup.adres_kanalu_z_pliku_wykrywania')}</dt><dd><code>{status.pipe || tr('mcp_setup.brak_adresu_kanalu')}</code></dd><dt>{tr('mcp_setup.plik_wykrywania_mostu')}</dt><dd><code>{status.discovery_path}</code></dd></dl><p className="muted">{tr('mcp_setup.named_pipe_nie_jest_adresem')}</p></details><details className="mcp-status-tools"><summary>{tr('mcp_setup.dostepne_narzedzia', { length: status.tools.length })}</summary><ul>{status.tools.map(tool => <li key={tool.name}><code>{tool.name}</code>{tool.description && <span>{tool.description}</span>}</li>)}</ul></details></>}
      </div>}
      {dialog === 'external' && <form className="mcp-wizard" onSubmit={event => { if (step < 3) advance(event); else void save(event); }}>
        <ol className="mcp-step-list" aria-label={tr('mcp_setup.kroki_konfiguracji')}><li aria-current={step === 1 ? 'step' : undefined}><span>1</span>{tr('mcp_setup.serwer')}</li><li aria-current={step === 2 ? 'step' : undefined}><span>2</span>{tr('mcp_setup.polaczenie')}</li><li aria-current={step === 3 ? 'step' : undefined}><span>3</span>{tr('mcp_setup.podsumowanie')}</li></ol>
        {step === 1 && <><label className="field"><span>{tr('mcp_setup.nazwa_serwera')}</span><input data-mcp-autofocus required maxLength={100} value={form.name} onChange={event => setForm({ ...form, name: event.target.value })} placeholder={tr('mcp_setup.np_dokumenty_firmowe')}/></label><label className="field"><span>{tr('mcp_setup.transport_mcp')}</span><select value={form.transport} onChange={event => { setToken(''); setClearToken(false); setForm({ ...form, transport: event.target.value as McpServer['transport'], target: '' }); }}><option value="http">{tr('mcp_setup.streamable_http_usluga_sieciowa')}</option><option value="stdio">{tr('mcp_setup.stdio_program_lokalny')}</option></select></label><p className="muted mcp-setup-note">{tr('mcp_setup.wybierz_sposob_polaczenia_podany_przez')}</p></>}
        {step === 2 && <><label className="field"><span>{form.transport === 'http' ? tr('mcp_setup.adres_mcp') : isWindows ? tr('mcp_setup.pelna_sciezka_do_programu_exe') : tr('mcp_setup.pelna_sciezka_do_pliku_wykonywalnego')}</span><input data-mcp-autofocus required maxLength={2048} value={form.target} onChange={event => setForm({ ...form, target: event.target.value })} placeholder={form.transport === 'http' ? 'https://serwer.example/mcp' : isWindows ? tr('mcp_setup.c_programy_mojmcp_server_exe') : '/usr/local/bin/moj-mcp'}/></label>{form.transport === 'http' ? <><label className="field"><span>{tr('mcp_setup.token_bearer_opcjonalny')}</span><input type="password" autoComplete="off" spellCheck={false} maxLength={4096} disabled={clearToken} value={token} onChange={event => setToken(event.target.value)} placeholder={original.token_present && !targetChanged ? tr('mcp_setup.zapisany_pozostaw_puste_aby_zachowac') : tr('mcp_setup.wpisz_jesli_serwer_wymaga_tokenu')}/></label>{original.token_present && <label className="integration-check"><input type="checkbox" checked={clearToken} onChange={event => setClearToken(event.target.checked)}/>{tr('mcp_setup.usun_zapisany_token_przy_zapisie')}</label>}{original.token_present && targetChanged && <p className="text-warning mcp-setup-note">{tr('mcp_setup.zmiana_adresu_lub_transportu_usuwa')}</p>}</> : <><label className="field"><span>{argsMode === 'lines' ? tr('mcp_setup.argumenty_programu_po_jednym_w') : tr('mcp_setup.argumenty_programu_tablica_json')}</span><textarea aria-label={tr('mcp_setup.argumenty_programu_mcp')} rows={4} spellCheck={false} value={argsText} onChange={event => setArgsText(event.target.value)}/><small>{argsMode === 'lines' ? tr('mcp_setup.spacje_w_wierszu_pozostaja_czescia') : tr('mcp_setup.przyklad_folder_c_dokumenty')}</small></label><button type="button" className="button secondary small" onClick={() => { try { const values = parseArgs(); if (argsMode === 'json' && values.some(value => !value || value.includes('\n') || value.includes('\r'))) throw new Error(tr('mcp_setup.te_argumenty_wymagaja_trybu_json')); setArgsText(argsMode === 'lines' ? JSON.stringify(values, null, 2) : values.join('\n')); setArgsMode(argsMode === 'lines' ? 'json' : 'lines'); setError(''); } catch (reason) { setError(errorText(reason)); } }}>{argsMode === 'lines' ? tr('mcp_setup.edytuj_jako_json') : tr('mcp_setup.edytuj_po_jednym_w_wierszu')}</button><p className="muted mcp-setup-note">{tr('mcp_setup.program_dziala_na_twoim_koncie')}</p></>}</>}
        {step === 3 && <><h3 data-mcp-autofocus tabIndex={-1}>{tr('mcp_setup.sprawdz_konfiguracje_przed_zapisem')}</h3><dl className="mcp-review"><dt>{tr('mcp_setup.nazwa')}</dt><dd>{form.name.trim()}</dd><dt>{tr('mcp_setup.transport')}</dt><dd>{form.transport === 'http' ? tr('mcp_setup.streamable_http') : 'STDIO'}</dd><dt>{form.transport === 'http' ? tr('mcp_setup.adres') : tr('mcp_setup.program')}</dt><dd><code>{form.target.trim()}</code></dd>{form.transport === 'stdio' && <><dt>{tr('mcp_setup.argumenty')}</dt><dd><pre>{JSON.stringify(parseArgs(), null, 2)}</pre></dd></>}<dt>{tr('mcp_setup.token')}</dt><dd><ShieldCheck size={13}/>{secretSummary}</dd></dl><p className="muted mcp-setup-note">{tr('mcp_setup.zapis_nie_wykonuje_narzedzi_mcp')}</p></>}
        {error && <div className="feedback error" role="alert"><CircleAlert size={15}/>{error}</div>}
        <div className="modal-actions"><button type="button" className="button secondary small" disabled={saving} onClick={() => { if (step > 1) { setStep(value => value - 1); setError(''); } else choose(); }}><ArrowLeft size={13}/>{step > 1 ? tr('mcp_setup.wstecz') : tr('mcp_setup.wybor_kierunku')}</button><button type="submit" className="button primary small" disabled={saving}>{saving ? <LoaderCircle size={14} className="spin"/> : step < 3 ? <ArrowRight size={14}/> : <Check size={14}/>} {step < 3 ? tr('mcp_setup.dalej') : tr('mcp_setup.zapisz_konfiguracje')}</button></div>
      </form>}
      {dialog !== 'external' && error && <div className="feedback error" role="alert"><CircleAlert size={15}/>{error}</div>}
      {feedback && <div className="feedback success" role="status"><CheckCircle2 size={15}/>{feedback}</div>}
    </section></div>}
  </section>;
}
