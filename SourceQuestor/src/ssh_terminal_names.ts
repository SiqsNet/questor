// Nazwy powłok terminala lokalnego (klucze z backendu: local_terminal_start, tool_runs.kind = terminal:<klucz>).
// Osobny moduł, żeby App nie wciągał leniwie ładowanego okna terminala.
export const localShellNames: Record<string, string> = { bash: 'bash', pwsh: 'PowerShell 7', powershell: 'Windows PowerShell' };
