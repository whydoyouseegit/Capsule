# Install the latest stable Capsule release. Set CAPSULE_VERSION=vX.Y.Z to pin it.
param([string]$FromDir)
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    if ($env:OS -ne 'Windows_NT' -or -not [Environment]::Is64BitOperatingSystem) {
        throw 'Capsule requires 64-bit Windows. Use install.sh on Linux or macOS.'
    }
    $base = 'https://github.com/whydoyouseegit/Capsule/releases'
    $version = $env:CAPSULE_VERSION
    if ($FromDir) {
        $FromDir = (Resolve-Path -LiteralPath $FromDir).ProviderPath
    } elseif (!$version) {
        $latest = Invoke-RestMethod -Uri 'https://api.github.com/repos/whydoyouseegit/Capsule/releases/latest' -TimeoutSec 30
        $version = $latest.tag_name
    }
    if ($version -cnotmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z' -or !$version) {
        throw 'Expected a stable GitHub tag. Set CAPSULE_VERSION=vX.Y.Z to pin one.'
    }
    $bin = $env:CAPSULE_INSTALL_DIR
    if (!$bin) { $bin = Join-Path $env:LOCALAPPDATA 'Capsule\bin' }
    if (![IO.Path]::IsPathRooted($bin)) { throw 'CAPSULE_INSTALL_DIR must be an absolute path.' }
    $bin = [IO.Directory]::CreateDirectory($bin).FullName
    $manifest = '.capsule-install.sha256'
    $names = @('cap.exe', 'capsule.exe')
    function Read-Digest([string]$Path, [string]$Name) {
        $pattern = '^([a-fA-F0-9]{64})\s+' + [regex]::Escape($Name) + '$'
        $lines = @(Get-Content -LiteralPath $Path | Where-Object { $_ -cmatch $pattern })
        if ($lines.Count -ne 1) { throw "No unique checksum for $Name." }
        $lines[0].Substring(0, 64)
    }
    foreach ($name in @($manifest) + $names) {
        $file = Join-Path $bin $name
        if (Test-Path -LiteralPath $file) {
            $item = Get-Item -LiteralPath $file -Force
            if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw "Refusing to overwrite $file."
            }
            if ($name -ne $manifest) {
                $known = Read-Digest (Join-Path $bin $manifest) $name
                if ((Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash -ne $known) {
                    throw "File conflict at $file. Choose a different CAPSULE_INSTALL_DIR."
                }
            }
        }
    }

    $tmp = Join-Path $bin ('.capsule-' + [guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($tmp)
    try {
        $archive = 'capsule-windows-x86_64.zip'
        Write-Host "Downloading Capsule $version (Windows x64)..."
        foreach ($file in @('SHA256SUMS', $archive)) {
            $target = Join-Path $tmp $file
            if ($FromDir) {
                Copy-Item -LiteralPath (Join-Path $FromDir $file) -Destination $target
            } else {
                Invoke-WebRequest -UseBasicParsing -Uri "$base/download/$version/$file" -OutFile $target -TimeoutSec 300
            }
        }
        $zip = Join-Path $tmp $archive
        $expected = Read-Digest (Join-Path $tmp 'SHA256SUMS') $archive
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
            throw 'SHA-256 mismatch. No binaries installed.'
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $reader = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            foreach ($name in $names) {
                $entry = $reader.GetEntry($name)
                if (!$entry) { throw "No $name in archive." }
                $binary = Join-Path $tmp $name
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $binary)
                $reported = & $binary --version
                if ($LASTEXITCODE -ne 0 -or !$reported -or ($reported -split ' ')[-1] -ne $version.Substring(1)) {
                    throw "Wrong version for $name."
                }
                $digest = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash
                Add-Content -LiteralPath (Join-Path $tmp $manifest) -Value "$digest  $name" -Encoding ASCII
            }
        } finally { $reader.Dispose() }
        foreach ($name in $names + @($manifest)) {
            Move-Item -LiteralPath (Join-Path $tmp $name) -Destination (Join-Path $bin $name) -Force
        }
    } finally { Remove-Item -LiteralPath $tmp -Recurse -Force }

    Write-Host "Installed Capsule $version in $bin"
    if (!$env:CAPSULE_INSTALL_DIR) {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        if (($userPath -split ';') -notcontains $bin) {
            $newPath = if ($userPath) { "$bin;$userPath" } else { $bin }
            [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        }
        if (($env:Path -split ';')[0] -ne $bin) { $env:Path = "$bin;$env:Path" }
        Write-Host 'Run cap to open Capsule or cap doctor to check Docker.'
    }
}
