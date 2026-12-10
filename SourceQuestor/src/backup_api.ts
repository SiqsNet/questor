import { invoke } from '@tauri-apps/api/core';

type DatabaseBackup = { name: string; size: number; created_at: string };
export type BackupOverview = { backups: DatabaseBackup[]; dir: string; pending_restore: boolean };
type SshKeyFile = { name: string; kind: 'private' | 'public'; size: number };
export type SshKeys = { dir: string; keys: SshKeyFile[] };
export type SshCopyResult = { copied: string[]; skipped: { name: string; reason: string }[]; warnings: string[] };
type SshProfilesImport = { imported: number; skipped: number; errors: string[] };

export const backupApi = {
  list: () => invoke<BackupOverview>('backup_list'),
  create: () => invoke<BackupOverview>('backup_create'),
  remove: (name: string) => invoke<BackupOverview>('backup_delete', { name }),
  restore: (name: string) => invoke<BackupOverview>('backup_restore', { name }),
  cancelRestore: () => invoke<BackupOverview>('backup_cancel_restore'),
  exportDatabase: () => invoke<string | null>('backup_export'),
  importDatabase: () => invoke<BackupOverview | null>('backup_import'),
  closeApp: () => invoke<void>('backup_close_app'),
  exportSshProfiles: () => invoke<string | null>('ssh_profiles_export'),
  importSshProfiles: () => invoke<SshProfilesImport | null>('ssh_profiles_import'),
  sshKeys: () => invoke<SshKeys>('ssh_keys_list'),
  importSshKeys: () => invoke<(SshKeys & { result: SshCopyResult }) | null>('ssh_keys_import'),
  exportSshKeys: (names: string[]) => invoke<SshCopyResult | null>('ssh_keys_export', { names }),
};
