import { invoke } from '@tauri-apps/api/core';
import { tr } from './i18n';

export const configSections = [
  { id: 'settings', get label() { return tr('config_api.ustawienia_ogolne'); }, get hint() { return tr('config_api.proxy_motyw_powershell_retencja_zespol'); } },
  { id: 'autonomy', get label() { return tr('config_api.tryb_autonomiczny'); }, get hint() { return tr('config_api.budzet_zgody_kompresja_i_autonauka'); } },
  { id: 'providers', get label() { return tr('config_api.dostawcy_ai'); }, get hint() { return tr('config_api.modele_openrouter_openai_i_fallback'); } },
  { id: 'ssh_profiles', get label() { return tr('config_api.profile_ssh'); }, get hint() { return tr('config_api.bez_hasel'); } },
  { id: 'mcp_servers', get label() { return tr('config_api.serwery_mcp'); }, get hint() { return tr('config_api.bez_tokenow_bearer'); } },
  { id: 'prompts', get label() { return tr('config_api.prompty'); }, hint: '' },
  { id: 'jobs', get label() { return tr('config_api.harmonogram'); }, get hint() { return tr('config_api.zadania_i_terminy'); } },
  { id: 'documents', get label() { return tr('config_api.skille_i_referencje'); }, get hint() { return tr('config_api.z_trescia'); } },
  { id: 'project_memory', get label() { return tr('config_api.pamiec_projektow'); }, get hint() { return tr('config_api.aliasy_ssh_i_notatki'); } },
  { id: 'memory', get label() { return tr('config_api.pamiec_dlugoterminowa'); }, get hint() { return tr('config_api.wpisy_i_szkice_scalane_bez'); } },
  { id: 'plugins', get label() { return tr('config_api.wtyczki'); }, get hint() { return tr('config_api.motywy_i_jezyki'); } },
] as const;
export type ConfigSection = typeof configSections[number]['id'];
export type ImportMode = 'merge' | 'replace';

type SectionReport = { created: number; updated: number; removed: number; unchanged: number; errors: string[]; warnings: string[] };
export type ImportResult = {
  dry_run: boolean; mode: ImportMode;
  package: { app_version?: string; exported_at?: string; version: number };
  sections: Partial<Record<ConfigSection, SectionReport>>;
  needs_secrets: string[];
  totals: { created: number; updated: number; removed: number; errors: number };
};
export type ImportPick = { path: string; summary: Partial<Record<ConfigSection, number>>; preview: ImportResult };
type ApiTool = { name: string; description?: string; inputSchema?: Record<string, unknown> };
export type ApiAccess = { write_enabled: boolean; command: string; tools: ApiTool[] };

export const configApi = {
  exportToFile: (sections: ConfigSection[]) => invoke<{ path: string; summary: Partial<Record<ConfigSection, number>> } | null>('config_export_save', { sections }),
  pickImport: () => invoke<ImportPick | null>('config_import_pick'),
  importFile: (path: string, sections: ConfigSection[], mode: ImportMode, dryRun: boolean) => invoke<ImportResult>('config_import', { path, sections, mode, dryRun }),
  access: () => invoke<ApiAccess>('api_access'),
  setWriteAccess: (enabled: boolean) => invoke<void>('set_api_write_access', { enabled }),
};
