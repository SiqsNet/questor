// Wykrywanie systemu w WebView: WebView2 (Windows) albo WebKitGTK (Linux).
import { tr } from './i18n';

export const isWindows = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent);

// Kroki agenta lokalnego: PowerShell na Windows, na Linuksie powłoka z ustawień (domyślnie bash).
export const localStep = () => isWindows ? 'PowerShell' : tr('platform.local_command');
export const localSteps = () => isWindows ? tr('platform.powershell_commands') : tr('platform.local_commands');
export const linuxShellName = (shell: string) => shell === 'pwsh' || shell === 'powershell' ? 'PowerShell 7' : 'bash';
