// Ustawienia → Wtyczki: instalacja (okno wyboru albo upuszczenie pliku), lista, włącz/wyłącz, eksport, usuwanie.
import { useEffect, useState, type DragEvent } from 'react';
import { Download, LoaderCircle, Palette, Languages, Puzzle, Trash2, Upload, X } from 'lucide-react';
import type { Plugin } from '../types';
import { downgradeOf, pluginsApi } from './plugins_api';
import { currentLocale } from '../i18n';
import { tr } from '../i18n';

type Props = { plugins: Plugin[]; changed: (plugins: Plugin[], resetNotice: boolean) => void; fail: (message: string) => void };
type Notice = { ok: boolean; text: string };

const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
const date = (value: string) => value ? new Date(value).toLocaleDateString(currentLocale()) : '';

export function PluginsSettings({ plugins: initial, changed, fail }: Props) {
  const [plugins, setPlugins] = useState<Plugin[]>(initial);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [downgrade, setDowngrade] = useState<{ text: string; installed: string; incoming: string } | null>(null);
  const [deleting, setDeleting] = useState<Plugin | null>(null);
  const [dragging, setDragging] = useState(false);

  async function refresh(reset: boolean) {
    const data = await pluginsApi.list();
    setPlugins(data.plugins);
    changed(data.plugins, reset);
  }

  // Bootstrap zna tylko włączone wtyczki; lista w ustawieniach pokazuje wszystkie i odświeża się po każdej zmianie danych
  // (np. import pakietu konfiguracji w sekcji API i transfer).
  useEffect(() => { void pluginsApi.list().then(data => setPlugins(data.plugins)).catch(error => fail(errorText(error)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initial]);

  async function work(action: () => Promise<Notice | null>) {
    setBusy(true); setNotice(null);
    try { const result = await action(); if (result) setNotice(result); }
    catch (error) { setNotice({ ok: false, text: errorText(error) }); }
    finally { setBusy(false); }
  }

  const installed = (result: { plugin: Plugin; action: string; warnings: string[] }): Notice => ({ ok: true,
    text: tr('plugins_settings.wtyczke', { value: result.action === 'updated' ? tr('plugins_settings.zaktualizowano') : tr('plugins_settings.zainstalowano'), name: result.plugin.name, version: result.plugin.version, value2: result.warnings.length ? tr('plugins_settings.uwagi') + result.warnings.join('; ') : '' }) });

  async function importText(text: string, allowDowngrade = false) {
    await work(async () => {
      try {
        const result = await pluginsApi.importText(text, allowDowngrade);
        await refresh(false);
        return installed(result);
      } catch (error) {
        const older = downgradeOf(errorText(error));
        if (older) { setDowngrade({ text, ...older }); return null; }
        throw error;
      }
    });
  }

  async function pick() {
    await work(async () => {
      const result = await pluginsApi.importPick();
      if (!result) return null;
      await refresh(false);
      return installed(result);
    });
  }

  async function drop(event: DragEvent) {
    event.preventDefault(); setDragging(false);
    const file = event.dataTransfer.files[0];
    if (!file) return;
    if (file.size > 2 * 1024 * 1024) { setNotice({ ok: false, text: tr('plugins_settings.plik_wtyczki_jest_wiekszy_niz') }); return; }
    await importText(await file.text());
  }

  async function toggle(plugin: Plugin) {
    await work(async () => {
      const { appearance_reset } = await pluginsApi.setEnabled(plugin.id, !plugin.enabled);
      await refresh(appearance_reset);
      return appearance_reset ? { ok: true, text: tr('plugins_settings.wylaczono_uzywana_wtyczke_przywrocono_domyslny', { name: plugin.name }) } : null;
    });
  }

  async function remove(plugin: Plugin) {
    await work(async () => {
      const { appearance_reset } = await pluginsApi.remove(plugin.id);
      setDeleting(null);
      await refresh(appearance_reset);
      return { ok: true, text: tr('plugins_settings.usunieto_wtyczke', { name: plugin.name, value: appearance_reset ? ' ' + tr('plugins_settings.appearance_restored') : '' }) };
    });
  }

  async function exportPlugin(plugin: Plugin) {
    await work(async () => {
      const result = await pluginsApi.exportFile(plugin.id);
      return result ? { ok: true, text: tr('plugins_settings.zapisano', { path: result.path }) } : null;
    });
  }

  return <div className={`plugins-panel ${dragging ? 'dragging' : ''}`} onDragOver={event => { event.preventDefault(); setDragging(true); }} onDragLeave={() => setDragging(false)} onDrop={event => { void drop(event).catch(error => fail(errorText(error))); }}>
    <section className="settings-section">
      <div className="settings-section-title"><Puzzle size={18}/><div><h2>{tr('plugins_settings.wtyczki')}</h2><p>{tr('plugins_settings.motywy_kolorow_i_jezyki_interfejsu')}</p></div></div>
      <div className="test-buttons"><button type="button" className="button secondary small" disabled={busy} onClick={() => { void pick(); }}>{busy ? <LoaderCircle size={14} className="spin"/> : <Upload size={14}/>}{tr('plugins_settings.zainstaluj_wtyczke')}</button></div>
      {notice && <div className={`feedback ${notice.ok ? 'success' : 'error'}`} role="status"><span>{notice.text}</span></div>}
      {plugins.length === 0 ? <p className="muted">{tr('plugins_settings.brak_zainstalowanych_wtyczek')}</p> : <ul className="plugin-list">{plugins.map(plugin => <li key={plugin.id} className={plugin.enabled ? '' : 'disabled'}>
        <span className="plugin-icon">{plugin.type === 'theme' ? <Palette size={16}/> : <Languages size={16}/>}</span>
        <div className="plugin-info"><strong>{plugin.name}</strong><span className="muted"><span>{plugin.type === 'theme' ? tr('plugins_settings.motyw') : tr('plugins_settings.jezyk')}</span> · <span>{plugin.version}</span>{plugin.author && <> · {plugin.author}</>} · {date(plugin.installed_at)}</span></div>
        <button type="button" role="switch" aria-checked={plugin.enabled} aria-label={tr('plugins_settings.wlaczona', { name: plugin.name })} className={`plugin-switch ${plugin.enabled ? 'on' : ''}`} disabled={busy} onClick={() => { void toggle(plugin); }}><span/></button>
        <button type="button" className="icon-button" aria-label={tr('plugins_settings.eksportuj_wtyczke', { name: plugin.name })} title={tr('plugins_settings.eksportuj_do_pliku')} disabled={busy} onClick={() => { void exportPlugin(plugin); }}><Download size={15}/></button>
        <button type="button" className="icon-button" aria-label={tr('plugins_settings.usun_wtyczke', { name: plugin.name })} title={tr('plugins_settings.usun')} disabled={busy} onClick={() => setDeleting(plugin)}><Trash2 size={15}/></button>
      </li>)}</ul>}
    </section>
    {downgrade && <div className="modal-backdrop"><section className="modal" role="dialog" aria-modal="true" aria-label={tr('plugins_settings.starsza_wersja_wtyczki')} onKeyDown={event => { if (event.key === 'Escape') setDowngrade(null); }}>
      <div className="section-heading"><h2>{tr('plugins_settings.starsza_wersja_wtyczki')}</h2><button className="icon-button" aria-label={tr('plugins_settings.zamknij')} onClick={() => setDowngrade(null)}><X size={18}/></button></div>
      <p className="modal-description muted">{tr('plugins_settings.zainstalowana_jest_wersja_a_plik', { installed: downgrade.installed, incoming: downgrade.incoming })}</p>
      <div className="modal-actions"><button className="button secondary" onClick={() => setDowngrade(null)}>{tr('plugins_settings.anuluj')}</button><button className="button" autoFocus onClick={() => { const text = downgrade.text; setDowngrade(null); void importText(text, true); }}>{tr('plugins_settings.zainstaluj_mimo_to')}</button></div>
    </section></div>}
    {deleting && <div className="modal-backdrop"><section className="modal" role="dialog" aria-modal="true" aria-label={tr('plugins_settings.usunac_wtyczke')} onKeyDown={event => { if (event.key === 'Escape' && !busy) setDeleting(null); }}>
      <div className="section-heading"><h2>{tr('plugins_settings.usunac_wtyczke')}</h2><button className="icon-button" aria-label={tr('plugins_settings.zamknij')} disabled={busy} onClick={() => setDeleting(null)}><X size={18}/></button></div>
      <p className="modal-description muted">{tr('plugins_settings.jesli_jej_uzywasz_aplikacja_wroci', { name: deleting.name, version: deleting.version })}</p>
      <div className="modal-actions"><button className="button secondary" disabled={busy} onClick={() => setDeleting(null)}>{tr('plugins_settings.anuluj')}</button><button className="button danger" autoFocus disabled={busy} onClick={() => { void remove(deleting); }}>{tr('plugins_settings.usun')}</button></div>
    </section></div>}
  </div>;
}
