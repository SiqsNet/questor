import { useState } from 'react';
import { Copy, Download, FileJson, KeyRound, ListTree, LoaderCircle, Plug, Upload } from 'lucide-react';
import { configApi, configSections, type ApiAccess, type ConfigSection, type ImportMode, type ImportPick, type ImportResult } from './config_api';
import { currentLocale } from './i18n';
import { tr } from './i18n';

type Feedback = { message: string; error?: boolean } | null;
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
const allSections = configSections.map(item => item.id) as ConfigSection[];
const label = (id: string) => configSections.find(item => item.id === id)?.label ?? id;
const date = (value?: string) => value ? new Date(value).toLocaleString(currentLocale(), { dateStyle: 'short', timeStyle: 'short' }) : tr('config_transfer.nieznana_data');
const quote = (value: string) => value.includes(' ') ? `"${value}"` : value;

async function copyText(value: string) {
  if (navigator.clipboard?.writeText) { await navigator.clipboard.writeText(value); return; }
  throw new Error(tr('config_transfer.schowek_jest_niedostepny_zaznacz_tekst'));
}
function Message({ feedback }: { feedback: Feedback }) {
  return feedback ? <p className={'feedback ' + (feedback.error ? 'error' : 'success')} role="status">{feedback.message}</p> : null;
}
function SectionPicker({ value, change, available, disabled }: { value: ConfigSection[]; change: (next: ConfigSection[]) => void; available?: Partial<Record<ConfigSection, number>>; disabled: boolean }) {
  const options = configSections.filter(item => !available || available[item.id] !== undefined);
  return <div className="config-sections" role="group" aria-label={tr('config_transfer.sekcje_pakietu')}>
    {options.map(item => <label key={item.id} className="config-section-option">
      <input type="checkbox" disabled={disabled} checked={value.includes(item.id)} onChange={event => change(event.target.checked ? [...value, item.id] : value.filter(id => id !== item.id))}/>
      <span><strong>{item.label}</strong>{available ? <small>{available[item.id]} poz.</small> : item.hint && <small>{item.hint}</small>}</span>
    </label>)}
  </div>;
}
function ReportTable({ result }: { result: ImportResult }) {
  const rows = Object.entries(result.sections);
  return <div className="config-report">
    <div className="table-scroll"><table><thead><tr><th>{tr('config_transfer.sekcja')}</th><th>{result.dry_run ? tr('config_transfer.do_dodania') : tr('config_transfer.dodano')}</th><th>{result.dry_run ? tr('config_transfer.do_aktualizacji') : tr('config_transfer.zaktualizowano')}</th><th>{result.dry_run ? tr('config_transfer.do_usuniecia') : tr('config_transfer.usunieto')}</th><th>{tr('config_transfer.bledy')}</th></tr></thead>
      <tbody>{rows.map(([id, report]) => report && <tr key={id}><td>{label(id)}</td><td>{report.created}</td><td>{report.updated}</td><td>{report.removed}</td><td>{report.errors.length}</td></tr>)}</tbody></table></div>
    {rows.flatMap(([id, report]) => report ? [...report.errors.map(text => ({ id, text, error: true })), ...report.warnings.map(text => ({ id, text, error: false }))] : []).length > 0 && <ul className="config-messages">
      {rows.flatMap(([id, report]) => report ? [...report.errors.map((text, index) => <li key={`${id}-e${index}`} className="error">{label(id)}: {text}</li>), ...report.warnings.map((text, index) => <li key={`${id}-w${index}`}>{label(id)}: {text}</li>)] : [])}
    </ul>}
    {result.needs_secrets.length > 0 && <div className="feedback error"><KeyRound size={16}/><div><strong>{result.dry_run ? tr('config_transfer.po_imporcie_trzeba_bedzie_uzupelnic') : tr('config_transfer.uzupelnij_sekrety_w_ustawieniach')}</strong><ul>{result.needs_secrets.map(item => <li key={item}>{item}</li>)}</ul></div></div>}
  </div>;
}

export function ConfigTransferSettings() {
  const [exportSections, setExportSections] = useState<ConfigSection[]>(allSections);
  const [busy, setBusy] = useState<string | null>(null);
  const [exportFeedback, setExportFeedback] = useState<Feedback>(null);
  const [picked, setPicked] = useState<ImportPick | null>(null);
  const [importSections, setImportSections] = useState<ConfigSection[]>([]);
  const [mode, setMode] = useState<ImportMode>('merge');
  const [preview, setPreview] = useState<ImportResult | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);
  const [confirmReplace, setConfirmReplace] = useState(false);
  const [importFeedback, setImportFeedback] = useState<Feedback>(null);
  const [access, setAccess] = useState<ApiAccess | null>(null);
  const [accessFeedback, setAccessFeedback] = useState<Feedback>(null);

  async function exportFile() {
    setBusy('export'); setExportFeedback(null);
    try {
      const saved = await configApi.exportToFile(exportSections);
      if (saved) setExportFeedback({ message: tr('config_transfer.zapisano_pakiet', { path: saved.path, value: Object.entries(saved.summary).map(([id, count]) => `${label(id)}: ${count}`).join(', ') }) });
    } catch (error) { setExportFeedback({ message: errorText(error), error: true }); }
    finally { setBusy(null); }
  }
  async function pick() {
    setBusy('pick'); setImportFeedback(null); setResult(null); setConfirmReplace(false);
    try {
      const value = await configApi.pickImport();
      if (!value) return;
      setPicked(value); setPreview(value.preview); setMode('merge');
      setImportSections(allSections.filter(id => value.summary[id] !== undefined));
    } catch (error) { setImportFeedback({ message: errorText(error), error: true }); }
    finally { setBusy(null); }
  }
  async function refreshPreview(sections: ConfigSection[], nextMode: ImportMode) {
    setImportSections(sections); setMode(nextMode); setResult(null); setConfirmReplace(false);
    if (!picked || sections.length === 0) { setPreview(null); return; }
    setBusy('preview');
    try { setPreview(await configApi.importFile(picked.path, sections, nextMode, true)); }
    catch (error) { setImportFeedback({ message: errorText(error), error: true }); }
    finally { setBusy(null); }
  }
  async function apply() {
    if (!picked) return;
    if (mode === 'replace' && !confirmReplace) { setConfirmReplace(true); return; }
    setBusy('import'); setImportFeedback(null); setConfirmReplace(false);
    try {
      const done = await configApi.importFile(picked.path, importSections, mode, false);
      setResult(done); setPreview(null);
      setImportFeedback(done.totals.errors ? { message: tr('config_transfer.import_zakonczony_z_bledami_szczegoly', { errors: done.totals.errors }), error: true } : { message: tr('config_transfer.zaimportowano_dodano_zaktualizowano_usunieto', { created: done.totals.created, updated: done.totals.updated, removed: done.totals.removed }) });
    } catch (error) { setImportFeedback({ message: errorText(error), error: true }); }
    finally { setBusy(null); }
  }
  async function loadAccess() {
    setBusy('access'); setAccessFeedback(null);
    try { setAccess(await configApi.access()); } catch (error) { setAccessFeedback({ message: errorText(error), error: true }); } finally { setBusy(null); }
  }
  async function changeWrite(enabled: boolean) {
    setBusy('write');
    try { await configApi.setWriteAccess(enabled); setAccess(current => current ? { ...current, write_enabled: enabled } : current); setAccessFeedback({ message: enabled ? tr('config_transfer.klienci_mcp_i_cli_moga') : tr('config_transfer.klienci_mcp_i_cli_maja') }); }
    catch (error) { setAccessFeedback({ message: errorText(error), error: true }); }
    finally { setBusy(null); }
  }
  const shown = result ?? preview;
  const cli = access ? `${quote(access.command)} --api list_prompts` : '';
  const exportCli = access ? `${quote(access.command)} --api export_config "{\\"path\\":\\"C:\\\\Temp\\\\konfiguracja.json\\"}"` : '';

  return <>
    <section className="settings-section">
      <div className="settings-section-title"><Download size={18}/><div><h2>{tr('config_transfer.eksport_konfiguracji')}</h2><p>{tr('config_transfer.zapisuje_wybrane_sekcje_do_pliku')}</p></div></div>
      <SectionPicker value={exportSections} change={setExportSections} disabled={!!busy}/>
      <div className="test-buttons">
        <button type="button" className="button primary small" disabled={!!busy || exportSections.length === 0} onClick={() => { void exportFile(); }}>{busy === 'export' ? <LoaderCircle size={14} className="spin"/> : <FileJson size={14}/>}{tr('config_transfer.eksportuj_do_pliku')}</button>
        <button type="button" className="button secondary small" disabled={!!busy} onClick={() => setExportSections(exportSections.length === allSections.length ? [] : allSections)}>{exportSections.length === allSections.length ? tr('config_transfer.odznacz_wszystko') : tr('config_transfer.zaznacz_wszystko')}</button>
      </div>
      <Message feedback={exportFeedback}/>
    </section>

    <section className="settings-section">
      <div className="settings-section-title"><Upload size={18}/><div><h2>{tr('config_transfer.import_konfiguracji')}</h2><p>{tr('config_transfer.najpierw_zobaczysz_podglad_zmian_scalanie')}</p></div></div>
      <div className="test-buttons"><button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void pick(); }}>{busy === 'pick' ? <LoaderCircle size={14} className="spin"/> : <Upload size={14}/>}{tr('config_transfer.wybierz_plik_pakietu')}</button></div>
      {picked && <>
        <p className="muted config-file"><FileJson size={14}/><code>{picked.path}</code> {tr('config_transfer.wersja_aplikacji')} {picked.preview.package.app_version ?? '?'} {tr('config_transfer.eksport')} {date(picked.preview.package.exported_at)}</p>
        <SectionPicker value={importSections} available={picked.summary} disabled={!!busy} change={next => { void refreshPreview(next, mode); }}/>
        <label className="field narrow"><span>{tr('config_transfer.tryb_importu')}</span><select value={mode} disabled={!!busy} onChange={event => { void refreshPreview(importSections, event.target.value as ImportMode); }}><option value="merge">{tr('config_transfer.scal_dodaj_i_zaktualizuj')}</option><option value="replace">{tr('config_transfer.zastap_usun_brakujace')}</option></select></label>
        {busy === 'preview' && <p className="muted"><LoaderCircle size={14} className="spin"/> {tr('config_transfer.liczenie_podgladu')}</p>}
        {shown && <><h3 className="config-report-title">{result ? tr('config_transfer.wynik_importu') : tr('config_transfer.podglad_zmian')}</h3><ReportTable result={shown}/></>}
        {!result && <div className="test-buttons">
          <button type="button" className={'button small ' + (confirmReplace ? 'danger' : 'primary')} disabled={!!busy || importSections.length === 0} onClick={() => { void apply(); }}>{busy === 'import' ? <LoaderCircle size={14} className="spin"/> : <Upload size={14}/>}{confirmReplace ? tr('config_transfer.potwierdz_usun_i_importuj', { value: preview?.totals.removed ?? 0 }) : tr('config_transfer.importuj')}</button>
          {confirmReplace && <button type="button" className="button secondary small" onClick={() => setConfirmReplace(false)}>{tr('config_transfer.anuluj')}</button>}
        </div>}
      </>}
      <Message feedback={importFeedback}/>
    </section>

    <section className="settings-section">
      <div className="settings-section-title"><Plug size={18}/><div><h2>{tr('config_transfer.dostep_przez_api_mcp_i')}</h2><p>{tr('config_transfer.kazdy_program_uruchomiony_na_twoim')} <code>--mcp</code> {tr('config_transfer.albo_skrypt_przez')} <code>--api</code>{tr('config_transfer.konfiguracje_serwera_mcp_skopiujesz_w')}</p></div></div>
      {!access ? <div className="test-buttons"><button type="button" className="button secondary small" disabled={!!busy} onClick={() => { void loadAccess(); }}>{busy === 'access' ? <LoaderCircle size={14} className="spin"/> : <ListTree size={14}/>}{tr('config_transfer.pokaz_ustawienia_i_narzedzia_api')}</button></div> : <>
        <label className="field"><span>{tr('config_transfer.zmiany_przez_api')}</span><select value={access.write_enabled ? 'on' : 'off'} disabled={!!busy} onChange={event => { void changeWrite(event.target.value === 'on'); }}><option value="on">{tr('config_transfer.odczyt_i_zapis_ustawienia_prompty')}</option><option value="off">{tr('config_transfer.tylko_odczyt')}</option></select>
          <small className="muted">{tr('config_transfer.zapisuje_sie_od_razu_przez')}</small></label>
        <div className="config-cli">
          <span>{tr('config_transfer.przyklad_cli_wynik_json_na')}</span>
          {[cli, exportCli].map(line => <div key={line} className="database-location"><code>{line}</code><button type="button" className="icon-button" aria-label={tr('config_transfer.kopiuj_polecenie')} onClick={() => { void copyText(line).catch(error => setAccessFeedback({ message: errorText(error), error: true })); }}><Copy size={14}/></button></div>)}
          <small className="muted">{tr('config_transfer.argumenty_podasz_tez_z_pliku')}<code>@argumenty.json</code>{tr('config_transfer.albo_ze_standardowego_wejscia')}<code>-</code>{tr('config_transfer.lista_narzedzi')} <code>--api list</code>.</small>
        </div>
        <details className="config-tools"><summary>{tr('config_transfer.narzedzia_api', { length: access.tools.length })}</summary>
          <ul>{access.tools.map(tool => <li key={tool.name}><code>{tool.name}</code><span>{tool.description}</span></li>)}</ul>
        </details>
      </>}
      <Message feedback={accessFeedback}/>
    </section>
  </>;
}
