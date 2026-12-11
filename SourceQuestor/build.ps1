param([switch]$PackageOnly)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    . .\build-env.ps1
    # PackageOnly reuses the already built and verified artifacts (e.g. after releasing an EXE lock).
    if (-not $PackageOnly) {
    $pnpm = (Get-Command pnpm.cmd -ErrorAction Stop).Source
    $store = Join-Path $PSScriptRoot '.tools\pnpm-store'
    & $pnpm --config.manage-package-manager-versions=false --store-dir $store install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { throw 'Instalacja zależności interfejsu nie powiodła się.' }
    & $pnpm --config.manage-package-manager-versions=false "--config.store-dir=$store" run build
    if ($LASTEXITCODE -ne 0) { throw 'Budowa interfejsu nie powiodła się.' }
    cargo test --locked --manifest-path src-tauri/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw 'Testy aplikacji nie przeszły.' }
    cargo build --locked --release --manifest-path src-tauri/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw 'Kompilacja EXE nie powiodła się.' }
    } elseif (-not (Test-Path -LiteralPath '.\src-tauri\target\release\Quaestor.exe') -or -not (Test-Path -LiteralPath '.\dist\index.html')) {
        throw 'PackageOnly wymaga gotowego EXE release i zbudowanego interfejsu. Najpierw uruchom build.ps1.'
    }
    # Stały katalog wydania. Nie twórz numerowanych katalogów ani nie podbijaj wersji.
    $out = Join-Path (Split-Path -Parent $PSScriptRoot) 'Wydanie'
    $browser = Join-Path $out 'browser-runtime'
    $playwright = Join-Path $browser 'node_modules\playwright-core'
    $cptNode = $env:CPT_NODE_BINARY
    if (-not $cptNode) {
        $cptNode = Join-Path $browser 'node.exe'
        if (-not (Test-Path -LiteralPath $cptNode)) { $cptNode = (Get-Command node.exe -ErrorAction Stop).Source }
    }
    if ((& $cptNode --version) -ne 'v24.22.1') { throw 'Ustaw CPT_NODE_BINARY na ścieżkę do node.exe v24.22.1.' }
    New-Item -ItemType Directory -Path $playwright -Force | Out-Null
    $nodeDestination = Join-Path $browser 'node.exe'
    if ([IO.Path]::GetFullPath($cptNode) -ne [IO.Path]::GetFullPath($nodeDestination)) {
        Copy-Item -LiteralPath $cptNode -Destination $nodeDestination -Force
    }
    Copy-Item -LiteralPath '.\browser-runtime\browser.cjs','.\browser-runtime\LICENSE.node.txt' -Destination $browser -Force
    Get-ChildItem -LiteralPath '.\node_modules\playwright-core' -Force |
        Copy-Item -Destination $playwright -Recurse -Force
    New-Item -ItemType Directory -Path $out -Force | Out-Null
    try {
        Copy-Item -LiteralPath '.\src-tauri\target\release\Quaestor.exe' -Destination (Join-Path $out 'Quaestor.exe') -Force
    } catch {
        throw "Nie można podmienić Wydanie\Quaestor.exe. Zamknij aplikację oraz połączenia klientów MCP korzystających z tego EXE (adapter --mcp może działać bez okna) i ponów build.ps1. Nowy EXE jest gotowy w src-tauri\target\release. Szczegóły: $($_.Exception.Message)"
    }
    Copy-Item -LiteralPath '.\README.md' -Destination $out -Force
    New-Item -ItemType Directory -Path (Join-Path $out 'docs') -Force | Out-Null
    Copy-Item -LiteralPath '.\docs\local-agents.md' -Destination (Join-Path $out 'docs\local-agents.md') -Force
    Copy-Item -LiteralPath '.\docs\aktualizacje.md' -Destination (Join-Path $out 'docs\aktualizacje.md') -Force
    Copy-Item -LiteralPath '.\docs\skille.md','.\docs\biblioteka-kontekst.md' -Destination (Join-Path $out 'docs') -Force
    $pluginDocs = Join-Path $out 'docs\wtyczki'
    New-Item -ItemType Directory -Path $pluginDocs -Force | Out-Null
    Get-ChildItem -LiteralPath '.\docs\wtyczki' -File | Copy-Item -Destination $pluginDocs -Force
    Write-Output (Join-Path $out 'Quaestor.exe')
} finally { Pop-Location }

