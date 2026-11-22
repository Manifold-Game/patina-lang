# install.ps1: install the Patina creator toolchain on Windows from a release.
#
#   powershell -ExecutionPolicy Bypass -File install.ps1 -From <version folder URL or path>
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Archive <patina-....zip>
#   powershell -ExecutionPolicy Bypass -File install.ps1            (inside an unpacked release)
#   options: [-Prefix <dir>] [-NoPath] [-Unsigned] [-Uninstall]
#
# - A release is signed: SHA256SUMS.sig is an `ssh-keygen -Y` signature of SHA256SUMS by the
#   release key, whose public half is $ReleaseKey below. With -From or -Archive, the script
#   checks that signature (ssh-keygen.exe, Windows' OpenSSH client), then the archive against
#   its digest in SHA256SUMS, then every file of the release against its MANIFEST.sha256,
#   before it installs anything. -Unsigned installs an archive with no signature (a local
#   build): its files are still checked against SHA256SUMS, when there is one, and the manifest.
# - -From fetches SHA256SUMS, its signature and the Windows archive from a version folder (a
#   URL, or a folder path). Nothing else is downloaded.
# - Inside an unpacked release there is no signature to check: the files are checked against
#   the manifest only.
# - It installs the release to <Prefix>\<version> (default %LOCALAPPDATA%\Programs\Patina),
#   points the junction <Prefix>\current at it, and puts <Prefix>\current\bin on the user's
#   PATH (unless -NoPath). The release's patina.exe finds its SDK and packer beside itself.
# - -Uninstall removes the junction, every installed version and the PATH entry.
param(
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\Patina'),
    [string]$Archive = '',
    [string]$From = '',
    [switch]$NoPath,
    [switch]$Unsigned,
    [switch]$Uninstall
)
$ErrorActionPreference = 'Stop'

# The release key's public half (tools/release/release-key.pub; install.sh holds the same).
$ReleaseKey = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBrcXcMrs98GFVe5oflveJF6vwzMxoDRQiVfHmwD2rKF'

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

if ($Archive -ne '' -and $From -ne '') { Die "give -From or -Archive, not both" }

# SHA256SUMS in folder $dir, signed by the release key, or the install stops.
function Test-Signature([string]$dir, [string]$work) {
    $sums = Join-Path $dir 'SHA256SUMS'
    if (-not (Test-Path "$sums.sig" -PathType Leaf)) {
        Die "no SHA256SUMS.sig beside SHA256SUMS in ${dir}: not installing an unsigned release (-Unsigned for a local build)"
    }
    $keygen = Get-Command ssh-keygen.exe -ErrorAction SilentlyContinue
    if ($null -eq $keygen) { Die "no ssh-keygen.exe (Windows' OpenSSH client) to check the release's signature with" }
    $signers = Join-Path $work 'allowed_signers'
    [IO.File]::WriteAllText($signers, "patina-release namespaces=`"patina-release`" $ReleaseKey`n", (New-Object Text.UTF8Encoding $false))
    # SHA256SUMS goes to ssh-keygen as its bytes: a PowerShell pipe would re-encode it.
    $p = Start-Process -FilePath $keygen.Source -NoNewWindow -Wait -PassThru `
        -ArgumentList @('-Y', 'verify', '-f', "`"$signers`"", '-I', 'patina-release', '-n', 'patina-release', '-s', "`"$sums.sig`"") `
        -RedirectStandardInput $sums -RedirectStandardOutput (Join-Path $work 'verify.out') -RedirectStandardError (Join-Path $work 'verify.err')
    if ($p.ExitCode -ne 0) { Die "SHA256SUMS in $dir is not signed by the release key: not installing it" }
    Say "checked SHA256SUMS's signature (the release key)"
}

# Fetch $name from $base (a URL or a folder) into $to.
function Get-ReleaseFile([string]$base, [string]$name, [string]$to) {
    if ($base -match '^(https?|file)://') {
        $url = $base.TrimEnd('/') + '/' + $name
        try { Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $to } catch { Die "couldn't fetch ${url}: $_" }
    } else {
        $file = Join-Path $base $name
        if (-not (Test-Path $file -PathType Leaf)) { Die "no $name in $base" }
        Copy-Item $file $to
    }
}

New-Item -ItemType Directory -Force $Prefix | Out-Null
$work = Join-Path $Prefix (".install." + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $work | Out-Null
$unpacked = $null
try {
    $signed = $false
    if ($From -ne '') {
        $fetched = Join-Path $work 'from'
        New-Item -ItemType Directory -Force $fetched | Out-Null
        Get-ReleaseFile $From 'SHA256SUMS' (Join-Path $fetched 'SHA256SUMS')
        Get-ReleaseFile $From 'SHA256SUMS.sig' (Join-Path $fetched 'SHA256SUMS.sig')
        Test-Signature $fetched $work
        $name = $null
        foreach ($line in Get-Content (Join-Path $fetched 'SHA256SUMS')) {
            $f = $line -split '\s+', 2
            if ($f.Count -eq 2) {
                $n = $f[1].TrimStart('*')
                if ($null -eq $name -and $n -like 'patina-*-x86_64-pc-windows-msvc.zip') { $name = $n }
            }
        }
        if ($null -eq $name) { Die "the release at $From has no archive for x86_64-pc-windows-msvc" }
        $Archive = Join-Path $fetched $name
        Get-ReleaseFile $From $name $Archive
        Say "fetched $name"
        $signed = $true
    } elseif ($Archive -ne '') {
        if (-not (Test-Path $Archive -PathType Leaf)) { Die "no archive at $Archive" }
        if (-not $Unsigned) {
            Test-Signature (Split-Path (Resolve-Path $Archive).Path -Parent) $work
            $signed = $true
        }
    }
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
        } elseif ($signed) {
            Die "no SHA256SUMS beside $base"
        } else {
            Say "no SHA256SUMS beside ${base}: checking the files inside it only"
        }
        $unpacked = Join-Path $work 'unpack'
        Expand-Archive -Path $Archive -DestinationPath $unpacked
        $folders = @(Get-ChildItem -Directory $unpacked)
        if ($folders.Count -ne 1) { Die "$base doesn't hold one release folder" }
        $src = $folders[0].FullName
    } else {
        $src = $PSScriptRoot
        Say "installing the unpacked release in ${src}: there is no signature to check here (-From or -Archive check it)"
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
    if (Test-Path $work) { Remove-Item -Recurse -Force $work }
}
