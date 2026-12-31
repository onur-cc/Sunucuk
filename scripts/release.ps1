# Writes and signs dist/sunucuk.json, the file installed copies look at, for the package scripts/package.ps1 made. Uploads nothing.
# scripts/release.ps1 -PrivateKey E:\sunucuk.key -NotesTr ozel\notlar\1.1.0.tr.md -NotesEn ozel\notlar\1.1.0.en.md [-Minimum 1.0.0]
param(
    [Parameter(Mandatory)][string]$PrivateKey,
    [Parameter(Mandatory)][string]$NotesTr,
    [Parameter(Mandatory)][string]$NotesEn,
    [string]$Minimum = '',
    [string]$Config,
    [string]$Out
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
# Not a default above: Windows PowerShell does not know $PSScriptRoot there yet.
if (-not $Config) { $Config = "$PSScriptRoot\release.psd1" }
if (-not $Out) { $Out = "$root\dist" }
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$cfg = Import-PowerShellDataFile $Config
foreach ($k in 'Feed', 'Key', 'Files') { if (-not $cfg.$k) { throw "$k is empty in $Config" } }
$zip = "$Out\sunucuk-$version-win-x64.zip"
if (-not (Test-Path -LiteralPath $zip)) { throw "$zip is missing; run scripts\package.ps1 first" }
$key = (Resolve-Path -LiteralPath $PrivateKey).Path
if ($key.StartsWith("$root\", 'OrdinalIgnoreCase')) { throw 'The private key must not lie in the project folder.' }
# The zip must be the one that was hashed when it was built.
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower()
if ((Get-Content -LiteralPath "$zip.sha256" -Raw).Split(' ')[0] -ne $hash) { throw "$zip has changed since it was packed" }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$root\target" }
$url = $cfg.Files.Replace('{version}', $version)
# snc asks for the password of the key itself.
& "$target\package\snc.exe" release sign "--key=$key" "--public=$($cfg.Key)" "--zip=$zip" "--version=$version" "--minimum=$Minimum" "--url=$url" "--notes-tr=$((Resolve-Path -LiteralPath $NotesTr).Path)" "--notes-en=$((Resolve-Path -LiteralPath $NotesEn).Path)" "--out=$Out\sunucuk.json"
if ($LASTEXITCODE) { throw 'signing failed' }
"Upload first: $zip  ->  $url"
"Upload last:  $Out\sunucuk.json  ->  $($cfg.Feed)"
