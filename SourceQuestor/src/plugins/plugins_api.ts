// Wywołania backendu dla wtyczek Quaestor (plugins.rs).
import { invoke } from '@tauri-apps/api/core';
import type { Appearance, Plugin, PluginImportResult, Settings } from '../types';

export const pluginsApi = {
  list: () => invoke<{ plugins: Plugin[]; theme_tokens: string[] }>('plugins_list'),
  importPick: () => invoke<PluginImportResult | null>('plugin_import_pick'),
  importText: (text: string, allowDowngrade?: boolean) => invoke<PluginImportResult>('plugin_import_text', { text, allowDowngrade }),
  setEnabled: (id: string, enabled: boolean) => invoke<{ appearance_reset: boolean }>('plugin_set_enabled', { id, enabled }),
  remove: (id: string) => invoke<{ appearance_reset: boolean }>('plugin_delete', { id }),
  exportFile: (id: string) => invoke<{ path: string } | null>('plugin_export', { id }),
  saveAppearance: (a: Appearance) => invoke<Settings>('save_appearance_cmd', { theme: a.theme, colorTheme: a.color_theme, language: a.language }),
};

/** Błąd importu starszej wersji: `DOWNGRADE:<zainstalowana>:<nowa>`. */
export function downgradeOf(error: string): { installed: string; incoming: string } | null {
  const match = /^DOWNGRADE:([^:]+):(.+)$/.exec(error);
  return match ? { installed: match[1], incoming: match[2] } : null;
}
