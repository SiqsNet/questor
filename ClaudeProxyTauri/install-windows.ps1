# Instalacja przenośnego wydania dla bieżącego użytkownika; bez zmiany folderu danych.
$ErrorActionPreference = 'Stop'
$releaseDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'Wydanie'
$exe = Join-Path $releaseDir 'Quaestor.exe'
if (-not (Test-Path -LiteralPath $exe)) { throw 'Najpierw wykonaj build.ps1 — brak Wydanie\Quaestor.exe.' }
foreach ($required in @('browser-runtime\node.exe', 'browser-runtime\browser.cjs', 'browser-runtime\node_modules\playwright-core\package.json')) {
    if (-not (Test-Path -LiteralPath (Join-Path $releaseDir $required))) { throw "Niepełne wydanie: $required" }
}
$shortcutShell = New-Object -ComObject WScript.Shell
$programsDir = [Environment]::GetFolderPath('Programs')
$desktopDir = [Environment]::GetFolderPath('Desktop')
foreach ($folder in @($releaseDir, $programsDir, $desktopDir)) {
    if ([string]::IsNullOrWhiteSpace($folder)) { continue }
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    $shortcut = $shortcutShell.CreateShortcut((Join-Path $folder 'Quaestor.lnk'))
    $shortcut.TargetPath = $exe
    $shortcut.WorkingDirectory = $releaseDir
    $shortcut.IconLocation = "$exe,0"
    $shortcut.Description = 'Quaestor — agenty AI, terminal i debaty'
    $shortcut.Save()
}
# Zachowaj istniejący skrót w folderze wydania, kierując go do aktualnego programu.
Get-ChildItem -LiteralPath $releaseDir -Filter '*.lnk' | ForEach-Object {
    $shortcut = $shortcutShell.CreateShortcut($_.FullName)
    if ($shortcut.TargetPath -match '(ClaudeProxyTauri|Quaestor)\.exe$') {
        $shortcut.TargetPath = $exe; $shortcut.WorkingDirectory = $releaseDir; $shortcut.IconLocation = "$exe,0"; $shortcut.Save()
    }
}
# Zmień tylko istniejący wpis MCP starej aplikacji. Pozostała konfiguracja pozostaje nietknięta.
$codexConfigPath = Join-Path ([Environment]::GetFolderPath('UserProfile')) '.codex\config.toml'
if (Test-Path -LiteralPath $codexConfigPath) {
    $configText = [IO.File]::ReadAllText($codexConfigPath)
    $oldBlock = [regex]::Match($configText, '(?ms)^\[mcp_servers\.ClaudeProxyTauri\]\r?\n.*?(?=^\[|\z)')
    if ($oldBlock.Success -and $configText -notmatch '(?m)^\[mcp_servers\.Quaestor\]') {
        $backupPath = "$codexConfigPath.przed-Quaestor-$(Get-Date -Format 'yyyyMMdd-HHmmss').bak"
        Copy-Item -LiteralPath $codexConfigPath -Destination $backupPath -Force
        $blockText = $oldBlock.Value.Replace('[mcp_servers.ClaudeProxyTauri]', '[mcp_servers.Quaestor]')
        $commandLine = "command = '" + $exe.Replace("'", "''") + "'"
        $blockText = [regex]::Replace($blockText, '(?m)^command\s*=.*$', [System.Text.RegularExpressions.MatchEvaluator]{ param($match) $commandLine })
        $configText = $configText.Substring(0, $oldBlock.Index) + $blockText + $configText.Substring($oldBlock.Index + $oldBlock.Length)
        [IO.File]::WriteAllText($codexConfigPath, $configText, [Text.UTF8Encoding]::new($false))
        Write-Output 'Zaktualizowano istniejący wpis MCP do Quaestor; kopia config.toml zachowana.'
    }
}
Write-Output "Zainstalowano skróty Quaestor: $exe"
