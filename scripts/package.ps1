# Builds the release and writes to dist/: the portable zip, the setup program, and the SHA-256 of each.
param([string]$Config = "$PSScriptRoot\release.psd1", [string]$Out)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $Out) { $Out = "$root\dist" }
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$cfg = Import-PowerShellDataFile $Config
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$root\target" }
$texts = 'README.md', 'LICENSE', 'UCUNCU-TARAF-LISANSLARI.md'
foreach ($f in $texts + 'docs\KULLANIM.md') { if (-not (Test-Path -LiteralPath "$root\$f" -PathType Leaf)) { throw "$f is missing in $root. It has to be delivered with the program; nothing was built." } }

# Compiled code keeps the paths of its sources for error messages. They would show the name of whoever built it.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$remap = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$cargo=cargo','--remap-path-prefix=$root=sunucuk','--remap-path-prefix=$target=target']"
function Invoke-Build([string[]]$What) {
    Push-Location $root
    try { cargo build --release --config $remap @What; if ($LASTEXITCODE) { throw "build failed: $What" } } finally { Pop-Location }
}
# The DLLs a program asks Windows for, from its import and delay import tables.
function Get-Import([string]$Exe) {
    $b = [IO.File]::ReadAllBytes($Exe)
    $u32 = { param($o) [BitConverter]::ToUInt32($b, $o) }
    $opt = (& $u32 0x3c) + 24
    $first = $opt + [BitConverter]::ToUInt16($b, $opt - 4)
    $sections = foreach ($i in 0..([BitConverter]::ToUInt16($b, $opt - 18) - 1)) { $o = $first + 40 * $i; [pscustomobject]@{ At = & $u32 ($o + 12); Size = [Math]::Max((& $u32 ($o + 8)), (& $u32 ($o + 16))); Raw = & $u32 ($o + 20) } }
    $place = { param($v) foreach ($s in $sections) { if ($v -ge $s.At -and $v -lt $s.At + $s.Size) { return [int]($v - $s.At + $s.Raw) } }; throw "$Exe cannot be read" }
    foreach ($t in @(1, 20, 12), @(13, 32, 4)) {
        $v = & $u32 ($opt + 112 + 8 * $t[0])
        if (-not $v) { continue }
        for ($o = & $place $v; $n = & $u32 ($o + $t[2]); $o += $t[1]) { $p = & $place $n; [Text.Encoding]::ASCII.GetString($b, $p, [Array]::IndexOf($b, [byte]0, $p) - $p) }
    }
}
# A clean Windows has no Visual C++ runtime, so none of our programs may ask for it (.cargo/config.toml links it in).
function Assert-NoRuntime([string]$Exe) {
    $all = @(Get-Import $Exe | ForEach-Object { $_.ToLowerInvariant() })  # -match alone misses the I of VCRUNTIME on a Turkish Windows
    if ($all -notcontains 'kernel32.dll') { throw "$Exe cannot be read" }
    $bad = $all -match '^(vcruntime|msvcp)'
    if ($bad) { throw "$Exe needs $bad. Was .cargo\config.toml overridden by RUSTFLAGS?" }
}
function Assert-NoHome([string]$Exe) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($Exe))
    foreach ($p in $env:USERPROFILE, $env:USERPROFILE.Replace('\', '/'), $root) { if ($text.IndexOf($p, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$Exe contains the path $p" } }
}
# The place for the signature. It has to happen before the files are packed and hashed.
function Set-Signature([string]$Exe) {
    if (-not $cfg.Sign) { return }
    signtool sign /sha1 $cfg.Sign /fd sha256 /tr http://timestamp.digicert.com /td sha256 $Exe
    if ($LASTEXITCODE) { throw "signtool failed: $Exe" }
}

# Self-update is only built in when there is an address and a key to check it with.
$old = $env:SUNUCUK_FEED, $env:SUNUCUK_FEED_KEY, $env:SUNUCUK_PAYLOAD, $env:CL
$stage = "$target\package"
try {
    $env:SUNUCUK_FEED, $env:SUNUCUK_FEED_KEY = $null, $null
    if ($cfg.Feed -and $cfg.Key) { $env:SUNUCUK_FEED, $env:SUNUCUK_FEED_KEY = $cfg.Feed, $cfg.Key }
    else { Write-Warning 'Feed and Key are empty in release.psd1: this package cannot update itself.' }
    # The same for the C code in our dependencies; cl.exe reads its options from CL.
    $env:CL = "/d1trimfile:`"$cargo\\`" $env:CL"
    Invoke-Build '-p', 'sunucuk'
    New-Item -ItemType Directory $stage, $Out -Force | Out-Null
    $files = foreach ($f in "$target\release\sunucuk.exe", "$target\release\snc.exe") { Assert-NoRuntime $f; Assert-NoHome $f; Copy-Item $f $stage -Force; $f = "$stage\$(Split-Path $f -Leaf)"; Set-Signature $f; $f }
    $files += foreach ($f in $texts) { Copy-Item "$root\$f" $stage -Force; "$stage\$f" }
    # The README on GitHub is a page with pictures; the one next to the program is the plain guide.
    Copy-Item "$root\docs\KULLANIM.md" "$stage\README.md" -Force
    $env:SUNUCUK_PAYLOAD = $stage
    Invoke-Build '-p', 'sunucuk-setup'
    $setup = "$Out\sunucuk-$version-setup.exe"
    Assert-NoRuntime "$target\release\sunucuk-setup.exe"
    Assert-NoHome "$target\release\sunucuk-setup.exe"
    Copy-Item "$target\release\sunucuk-setup.exe" $setup -Force
    Set-Signature $setup
} finally { $env:SUNUCUK_FEED, $env:SUNUCUK_FEED_KEY, $env:SUNUCUK_PAYLOAD, $env:CL = $old }

$zip = "$Out\sunucuk-$version-win-x64.zip"
Compress-Archive -LiteralPath $files -DestinationPath $zip -Force
foreach ($f in $setup, $zip) {
    $hash = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLower()
    [IO.File]::WriteAllText("$f.sha256", "$hash  $(Split-Path $f -Leaf)`n")
    "$f  ($([math]::Round((Get-Item -LiteralPath $f).Length / 1MB, 1)) MB)  $hash"
}
