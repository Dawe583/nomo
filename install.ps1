# Install the prebuilt NOMO Rust terminal client (nomo-tui.exe) on Windows.
# Usage:
#   powershell -ExecutionPolicy Bypass -File .\install.ps1 [-Version v1.0.1] [-InstallDir DIR]
# Additional option: -MinisignPublicKey <base64 key or public key file>
# Environment: NOMO_VERSION, NOMO_INSTALL_DIR, NOMO_RELEASE_BASE_URL,
#              NOMO_MINISIGN_PUBLIC_KEY.
# No official minisign public key has been published yet.
# Verifies SHA-256 before installing. Does not require administrator rights
# or change the persistent user PATH.

param(
    [string]$Version = $env:NOMO_VERSION,
    [string]$InstallDir = $env:NOMO_INSTALL_DIR,
    [string]$MinisignPublicKey = $env:NOMO_MINISIGN_PUBLIC_KEY
)

& {
    param([string]$RequestedVersion, [string]$RequestedDir, [string]$MinisignKey)

    Set-StrictMode -Version 2.0
    $ErrorActionPreference = 'Stop'

    $onWindows = $true
    if (Test-Path variable:IsWindows) { $onWindows = $IsWindows }

    function Get-ReleaseFile {
        param([string]$Url, [string]$Path)
        $uri = [Uri]$Url
        if ($uri.Scheme -eq 'file') {
            Copy-Item -LiteralPath $uri.LocalPath -Destination $Path -Force
        } elseif ($uri.Scheme -eq 'https') {
            Invoke-WebRequest -Uri $Url -OutFile $Path -UseBasicParsing
        } else {
            throw "Unsupported download URL: $Url"
        }
    }

    $versionPattern = '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'
    if ([string]::IsNullOrEmpty($RequestedVersion)) { $RequestedVersion = 'latest' }
    if ($RequestedVersion -ne 'latest') {
        if ($RequestedVersion.StartsWith('v')) { $RequestedVersion = $RequestedVersion.Substring(1) }
        if ($RequestedVersion -cnotmatch $versionPattern) {
            throw "Invalid version: $RequestedVersion"
        }
    }

    $arch = $env:PROCESSOR_ARCHITEW6432
    if ([string]::IsNullOrEmpty($arch)) { $arch = $env:PROCESSOR_ARCHITECTURE }
    if ($onWindows) {
        try {
            $native = Get-ItemPropertyValue -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment' -Name PROCESSOR_ARCHITECTURE -ErrorAction Stop
            if ($native) { $arch = $native }
        } catch {
            # Fall back to the process environment when the registry is unavailable.
        }
    }
    switch -Regex ([string]$arch) {
        '^(AMD64|x86_64|x64)$' { $arch = 'x86_64'; break }
        '^(ARM64|arm64)$' { $arch = 'arm64'; break }
        default { }
    }
    if ($arch -ne 'x86_64') {
        throw "Unsupported Windows architecture: $arch. Only x86_64-pc-windows-msvc is available."
    }
    $target = 'x86_64-pc-windows-msvc'

    if ([string]::IsNullOrEmpty($RequestedDir)) {
        $userHome = $HOME
        if ([string]::IsNullOrEmpty($userHome)) { $userHome = $env:USERPROFILE }
        if ([string]::IsNullOrEmpty($userHome)) { throw 'Home directory is not set; set NOMO_INSTALL_DIR.' }
        $RequestedDir = Join-Path (Join-Path $userHome '.local') 'bin'
    }
    $RequestedDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($RequestedDir)

    $base = $env:NOMO_RELEASE_BASE_URL
    if ([string]::IsNullOrEmpty($base)) { $base = 'https://github.com/Dawe583/nomo/releases' }
    $base = $base.TrimEnd('/')
    if ($base -notmatch '^(https|file)://') {
        throw 'NOMO_RELEASE_BASE_URL must use https:// or file://.'
    }

    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('nomo-install-' + [Guid]::NewGuid().ToString('N'))
    $staged = $null
    $previousTls = [Net.ServicePointManager]::SecurityProtocol
    try {
        New-Item -ItemType Directory -Path $tmp -Force | Out-Null
        if ($onWindows) {
            [Net.ServicePointManager]::SecurityProtocol = $previousTls -bor [Net.SecurityProtocolType]::Tls12
        }

        if ($RequestedVersion -eq 'latest') {
            $sumsUrl = "$base/latest/download/SHA256SUMS"
        } else {
            $sumsUrl = "$base/download/v$RequestedVersion/SHA256SUMS"
        }
        $sumsPath = Join-Path $tmp 'SHA256SUMS'
        Get-ReleaseFile $sumsUrl $sumsPath
        $lines = [IO.File]::ReadAllLines($sumsPath)

        $entries = @()
        foreach ($line in $lines) {
            $line = $line.TrimStart([char]0xFEFF)
            if ($line -match '^(\S+)\s+\*?(\S+)\s*$') {
                $entries += [pscustomobject]@{ Hash = $Matches[1]; Name = $Matches[2] }
            } elseif ($line -match '^\s*$') {
                continue
            } else {
                # Keep malformed entries so a malformed checksum for the
                # requested archive cannot silently pass.
                $parts = $line -split '\s+'
                foreach ($part in $parts) {
                    $entries += [pscustomobject]@{ Hash = ''; Name = $part.TrimStart([char]'*') }
                }
            }
        }

        if ($RequestedVersion -eq 'latest') {
            $found = @()
            foreach ($entry in $entries) {
                $pattern = '^nomo-(.+)-' + [regex]::Escape($target) + '\.zip$'
                if ($entry.Name -cmatch $pattern) {
                    $candidate = $Matches[1]
                    if ($found -cnotcontains $candidate) { $found += $candidate }
                }
            }
            if ($found.Count -ne 1) {
                throw "SHA256SUMS must identify exactly one version for $target."
            }
            $RequestedVersion = [string]$found[0]
            if ($RequestedVersion -cnotmatch $versionPattern) {
                throw "Invalid version in SHA256SUMS: $RequestedVersion"
            }
        }

        # Placeholder: set this only after David approves an official public key.
        $officialMinisignKey = ''
        if ([string]::IsNullOrEmpty($MinisignKey)) { $MinisignKey = $officialMinisignKey }
        $signatureStatus = 'minisign signature not verified'
        if (-not [string]::IsNullOrEmpty($MinisignKey) -and (Get-Command minisign -ErrorAction SilentlyContinue)) {
            $signaturePath = Join-Path $tmp 'SHA256SUMS.minisig'
            Get-ReleaseFile "$base/download/v$RequestedVersion/SHA256SUMS.minisig" $signaturePath
            $keyOption = '-P'
            if (Test-Path -LiteralPath $MinisignKey -PathType Leaf) { $keyOption = '-p' }
            & minisign -V -Q $keyOption $MinisignKey -x $signaturePath -m $sumsPath
            if ($LASTEXITCODE -ne 0) {
                throw 'minisign signature verification failed for SHA256SUMS; nothing was installed.'
            }
            $signatureStatus = 'minisign signature verified'
        } elseif (-not [string]::IsNullOrEmpty($MinisignKey)) {
            Write-Warning 'minisign is not installed; skipping signature verification.'
        } else {
            Write-Output 'No minisign public key provided; checking SHA-256 only.'
        }

        $asset = "nomo-$RequestedVersion-$target.zip"
        $matchesForAsset = @($entries | Where-Object { $_.Name -ceq $asset })
        if ($matchesForAsset.Count -ne 1 -or $matchesForAsset[0].Hash -notmatch '^[0-9a-fA-F]{64}$') {
            throw "Missing, duplicate or invalid checksum for $asset"
        }
        $expected = $matchesForAsset[0].Hash.ToLowerInvariant()
        $archive = Join-Path $tmp $asset
        Get-ReleaseFile "$base/download/v$RequestedVersion/$asset" $archive

        $stream = [IO.File]::OpenRead($archive)
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            $actual = ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant()
        } finally {
            $sha.Dispose()
            $stream.Dispose()
        }
        if ($actual -ne $expected) {
            throw "SHA-256 mismatch for $asset; nothing was installed."
        }

        $extracted = Join-Path $tmp 'nomo-tui.exe'
        $zip = [IO.Compression.ZipFile]::OpenRead($archive)
        try {
            $top = "nomo-$RequestedVersion-$target/nomo-tui.exe"
            $binaries = @($zip.Entries | Where-Object {
                $name = $_.FullName.Replace('\', '/')
                $name -ceq 'nomo-tui.exe' -or $name -ceq './nomo-tui.exe' -or $name -ceq $top
            })
            if ($binaries.Count -ne 1) {
                throw "$asset must contain exactly one nomo-tui.exe binary."
            }
            $binary = $binaries[0]
            $unixType = ([int64]$binary.ExternalAttributes -shr 16) -band 0xF000
            if ($unixType -ne 0 -and $unixType -ne 0x8000) {
                throw "nomo-tui.exe in $asset is not a regular file."
            }
            if ($binary.Length -eq 0) { throw "nomo-tui.exe in $asset is empty." }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($binary, $extracted, $true)
        } finally {
            $zip.Dispose()
        }

        New-Item -ItemType Directory -Path $RequestedDir -Force | Out-Null
        $dest = Join-Path $RequestedDir 'nomo-tui.exe'
        if (Test-Path -LiteralPath $dest -PathType Container) {
            throw "$dest is a directory."
        }
        $staged = Join-Path $RequestedDir ('.nomo-tui-' + [Guid]::NewGuid().ToString('N'))
        Copy-Item -LiteralPath $extracted -Destination $staged
        if (Test-Path -LiteralPath $dest) {
            [IO.File]::Replace($staged, $dest, [NullString]::Value)
            # The old binary is replaced; nothing remains at $staged.
        } else {
            [IO.File]::Move($staged, $dest)
        }
        $staged = $null

        Write-Output "Installed nomo-tui $RequestedVersion to $dest (SHA-256 verified; $signatureStatus)"
        Write-Output "Optional: download $asset and run: gh attestation verify $asset --repo Dawe583/nomo"
        $pathParts = @(([string]$env:PATH) -split [IO.Path]::PathSeparator)
        if ($pathParts -notcontains $RequestedDir) {
            Write-Output "Add $RequestedDir to your PATH to run nomo-tui."
        }
        Write-Output 'nomo-tui is the terminal frontend for the NOMO Node.js CLI.'
        Write-Output "Set NOMO_TUI_RS_BIN=$dest and run: nomo tui"
    } finally {
        [Net.ServicePointManager]::SecurityProtocol = $previousTls
        if ($staged -and (Test-Path -LiteralPath $staged)) {
            Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path -LiteralPath $tmp) {
            Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
} $Version $InstallDir $MinisignPublicKey
