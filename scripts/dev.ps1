# Fast development build: builds while InkForge keeps running, then swaps
# the running copy for the new one (target\debug\inkforge.dev.exe).
# The release build and the setup come from scripts\package.ps1.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$sw = [Diagnostics.Stopwatch]::StartNew()
cargo build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host ("Built in {0:n1} s" -f $sw.Elapsed.TotalSeconds)

# One InkForge at a time: close the dev copy and the installed one.
foreach ($name in 'inkforge.dev.exe', 'inkforge.exe') {
    & taskkill /F /IM $name 2>$null | Out-Null
    if (Get-Process ($name -replace '\.exe$') -ErrorAction SilentlyContinue) {
        Start-Process taskkill -ArgumentList '/F', '/IM', $name -Verb RunAs -Wait -WindowStyle Hidden
    }
}
# Every copy shares the data in %LOCALAPPDATA%\InkForge.
# A closed process can hold its exe for a moment.
for ($i = 0; $i -lt 40; $i++) {
    try { Copy-Item target\debug\inkforge.exe target\debug\inkforge.dev.exe -Force -ErrorAction Stop; break }
    catch { if ($i -eq 39) { throw }; Start-Sleep -Milliseconds 250 }
}
# Through Explorer: started from a packaged app (an editor, Claude), Windows
# would give it that app's private copy of %LOCALAPPDATA%, not the real data.
Start-Process explorer.exe -ArgumentList "`"$(Resolve-Path target\debug\inkforge.dev.exe)`""
exit 0
