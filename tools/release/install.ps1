# install.ps1: install the Patina creator toolchain on Windows from a release archive.
# Nothing is downloaded: give the archive, or run the script inside an unpacked release.
#
#   powershell -ExecutionPolicy Bypass -File install.ps1 [-Prefix <dir>] [-Archive <patina-....zip>] [-NoPath] [-Uninstall]
#
# - It checks the archive against the SHA256SUMS beside it (when there is one), and every
#   file of the release against its MANIFEST.sha256, before it installs anything.
# - It installs the release to <Prefix>\<version> (default %LOCALAPPDATA%\Programs\Patina),
#   points the junction <Prefix>\current at it, and puts <Prefix>\current\bin on the user's
#   PATH (unless -NoPath). The release's patina.exe finds its SDK and packer beside itself.
# - -Uninstall removes the junction, every installed version and the PATH entry.
param(
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\Patina'),
    [string]$Archive = '',
    [switch]$NoPath,
    [switch]$Uninstall
)
$ErrorActionPreference = 'Stop'

function Say([string]$m) { Write-Host "install.ps1: $m" }
function Die([string]$m) { Write-Error "install.ps1: $m"; exit 1 }

$current = Join-Path $Prefix 'current'
$bin = Join-Path $current 'bin'

function Set-UserPath([bool]$add) {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($null -eq $path) { $path = '' }
    $parts = @($path.Split(';') | Where-Object { $_ -ne '' -and $_ -ne $bin })
    if ($add) { $parts += $bin }
    [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), 'User')
}

if ($Uninstall) {
    if (Test-Path $current) { cmd /c rmdir "$current" | Out-Null }
    if (Test-Path $Prefix) { Remove-Item -Recurse -Force $Prefix }
    if (-not $NoPath) { Set-UserPath $false }
    Say "removed $Prefix"
    exit 0
}

$unpacked = $null
try {
    if ($Archive -ne '') {
        if (-not (Test-Path $Archive -PathType Leaf)) { Die "no archive at $Archive" }
        $Archive = (Resolve-Path $Archive).Path
        $base = Split-Path $Archive -Leaf
        $sums = Join-Path (Split-Path $Archive -Parent) 'SHA256SUMS'
        if (Test-Path $sums) {
            $want = $null
            foreach ($line in Get-Content $sums) {
                $f = $line -split '\s+', 2
                if ($f.Count -eq 2 -and ($f[1] -eq $base -or $f[1] -eq "*$base")) { $want = $f[0] }
            }
            if ($null -eq $want) { Die "$sums lists no $base" }
            $have = (Get-FileHash -Algorithm SHA256 $Archive).Hash.ToLower()
            if ($have -ne $want.ToLower()) { Die "$base doesn't match its digest in SHA256SUMS: not installing it" }
            Say "checked $base against SHA256SUMS"
        } else {
            Say "no SHA256SUMS beside ${base}: checking the files inside it only"
        }
        New-Item -ItemType Directory -Force $Prefix | Out-Null
        $unpacked = Join-Path $Prefix (".unpack." + [guid]::NewGuid().ToString('N'))
        Expand-Archive -Path $Archive -DestinationPath $unpacked
        $folders = @(Get-ChildItem -Directory $unpacked)
        if ($folders.Count -ne 1) { Die "$base doesn't hold one release folder" }
        $src = $folders[0].FullName
    } else {
        $src = $PSScriptRoot
    }

    $versionFile = Join-Path $src 'VERSION'
    $exe = Join-Path $src 'bin\patina.exe'
    $manifest = Join-Path $src 'MANIFEST.sha256'
    if (-not (Test-Path $versionFile) -or -not (Test-Path $exe)) { Die "$src is not an unpacked release (no VERSION or bin\patina.exe)" }
    if (-not (Test-Path $manifest)) { Die "$src has no MANIFEST.sha256 to check its files by" }
    $version = (Get-Content $versionFile -TotalCount 1).Trim()
    $bad = $false
    $count = 0
    foreach ($line in Get-Content $manifest) {
        if ($line.Trim() -eq '') { continue }
        $f = $line -split '\s+', 2
        $file = Join-Path $src ($f[1] -replace '/', '\')
        $count += 1
        if (-not (Test-Path $file -PathType Leaf)) { Write-Host "install.ps1: missing $($f[1])"; $bad = $true; continue }
        $have = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLower()
        if ($have -ne $f[0].ToLower()) { Write-Host "install.ps1: $($f[1]) doesn't match the manifest"; $bad = $true }
    }
    if ($bad) { Die "the release's files don't match its manifest: not installing it" }
    Say "checked $count files of patina $version"

    $dest = Join-Path $Prefix $version
    New-Item -ItemType Directory -Force $Prefix | Out-Null
    if (Test-Path "$dest.new") { Remove-Item -Recurse -Force "$dest.new" }
    Copy-Item -Recurse $src "$dest.new"
    if (Test-Path $current) { cmd /c rmdir "$current" | Out-Null }
    if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
    Move-Item "$dest.new" $dest
    New-Item -ItemType Junction -Path $current -Target $dest | Out-Null
    Say "installed patina $version in $dest ($current points at it)"
    if (-not $NoPath) {
        Set-UserPath $true
        Say "put $bin on your PATH (new terminals see it)"
    }
    & (Join-Path $bin 'patina.exe') --version
    if ($LASTEXITCODE -ne 0) { Die "the installed patina.exe didn't run" }
} finally {
    if ($null -ne $unpacked -and (Test-Path $unpacked)) { Remove-Item -Recurse -Force $unpacked }
}
