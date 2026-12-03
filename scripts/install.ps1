$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$Repo = 'simonvargasz/diskguard'
$InstallDir = if ($env:DISKGUARD_DIR) { $env:DISKGUARD_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\DiskGuard' }

if ($env:DISKGUARD_VERSION) {
    $Tag = $env:DISKGUARD_VERSION.Trim()
    if (-not $Tag.StartsWith('v')) { $Tag = "v$Tag" }
} else {
    try {
        $Rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ 'User-Agent' = 'diskguard-installer' }
        $Tag = $Rel.tag_name
    } catch {
        $Tag = 'v0.2.0'
    }
}

$Asset = "diskguard-$Tag-windows-x86_64-portable.zip"
$BaseUrl = "https://github.com/$Repo/releases/download/$Tag"
$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("diskguard_install_" + [System.Guid]::NewGuid().ToString('N'))

New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Asset
    $SumsPath = Join-Path $TmpDir 'SHA256SUMS.txt'
    $ExtractDir = Join-Path $TmpDir 'extract'

    Write-Host "Downloading DiskGuard $Tag (Windows x86_64 portable)..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri "$BaseUrl/$Asset" -OutFile $ZipPath -UseBasicParsing -Headers @{ 'User-Agent' = 'diskguard-installer' }
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath -UseBasicParsing -Headers @{ 'User-Agent' = 'diskguard-installer' }

    $Expected = $null
    foreach ($Line in Get-Content -Path $SumsPath) {
        if ($Line -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
            $Name = $Matches[2].Trim()
            if ($Name -eq $Asset -or $Name.EndsWith("/$Asset")) {
                $Expected = $Matches[1].ToLowerInvariant()
                break
            }
        }
    }
    if (-not $Expected) {
        throw "Checksum entry for '$Asset' not found in SHA256SUMS.txt"
    }

    $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Actual -ne $Expected) {
        throw "SHA-256 verification failed! Expected $Expected, got $Actual"
    }
    Write-Host "SHA-256 verified ($Actual)." -ForegroundColor Green

    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $Exe = Get-ChildItem -Path $ExtractDir -Recurse -Filter 'diskguard.exe' | Select-Object -First 1
    if (-not $Exe) {
        throw "diskguard.exe not found inside $Asset"
    }

    $DestExe = Join-Path $InstallDir 'diskguard.exe'
    Copy-Item -Path $Exe.FullName -Destination $DestExe -Force

    if (-not $env:DISKGUARD_NO_PATH) {
        $UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $Parts = @()
        if ($UserPath) { $Parts = $UserPath -split ';' | Where-Object { $_ -ne '' } }
        $AlreadyInUser = $Parts | Where-Object { $_.TrimEnd('\').Equals($InstallDir.TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase) }
        if (-not $AlreadyInUser) {
            $NewUserPath = (($Parts + $InstallDir) -join ';')
            [Environment]::SetEnvironmentVariable('Path', $NewUserPath, 'User')
            Write-Host "Added '$InstallDir' to User PATH." -ForegroundColor Yellow
        }
        $SessionParts = $env:PATH -split ';'
        if (-not ($SessionParts | Where-Object { $_.TrimEnd('\').Equals($InstallDir.TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase) })) {
            $env:PATH = "$InstallDir;$env:PATH"
        }
    }

    Write-Host ""
    Write-Host "Installed DiskGuard to: $DestExe" -ForegroundColor Green
    & $DestExe --version
    Write-Host "Run 'diskguard' to launch the TUI, or 'diskguard mcp' to start the MCP server." -ForegroundColor Gray
} finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
