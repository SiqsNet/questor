// Ustawienia → Sesje SSH: pseudonimy adresów IP, hostów i loginów w danych wysyłanych do modeli (backend: pseudonyms.rs).
import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { EyeOff } from 'lucide-react';
import { tr } from './i18n';

export function PrivacySettings() {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [error, setError] = useState('');
  useEffect(() => { invoke<boolean>('privacy_pseudonyms').then(setEnabled).catch(() => setEnabled(true)); }, []);
  async function change(next: boolean) {
    setError(''); setEnabled(next);
    try { await invoke('set_privacy_pseudonyms', { enabled: next }); } catch (reason) { setEnabled(!next); setError(String(reason)); }
  }
  return <section className="settings-section privacy-settings" aria-label={tr('privacy.prywatnosc_danych_ssh')}>
    <div className="settings-section-title"><EyeOff size={18}/><div><h2>{tr('privacy.prywatnosc_danych_dla_modeli')}</h2>
      <p>{tr('privacy.adresy_ip_nazwy_hostow_i')}</p></div></div>
    <label className="integration-check"><input type="checkbox" aria-label={tr('privacy.zastepuj_adresy_ip_hosty_i')} checked={enabled ?? true} disabled={enabled === null} onChange={event => { void change(event.target.checked); }}/>{tr('privacy.zastepuj_adresy_ip_hosty_i')}</label>
    <p className="muted">{tr('privacy.jawne_zostaja_adresy_bez_informacji')}</p>
    {error && <p className="text-error">{error}</p>}
  </section>;
}
