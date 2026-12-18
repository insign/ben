& {
    $ErrorActionPreference = 'Stop'
    if ([Environment]::OSVersion.Platform -ne 'Win32NT') {
        throw 'This installer is for Windows.'
    }

    $arch = $env:PROCESSOR_ARCHITEW6432
    if (!$arch) {
        $arch = $env:PROCESSOR_ARCHITECTURE
    }
    if ($arch -eq 'AMD64') {
        $machine = Get-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
        if ($machine.PROCESSOR_ARCHITECTURE -eq 'ARM64') {
            $arch = 'ARM64'
        }
    }
    $asset = switch ($arch) {
        'AMD64' { 'ben-windows-x86_64.exe' }
        'ARM64' { 'ben-windows-arm64.exe' }
        default { throw "Unsupported Windows architecture: $arch" }
    }

    $releases = 'https://github.com/insign/ben/releases'
    $url = if (!$env:BEN_VERSION -or $env:BEN_VERSION -ceq 'latest') {
        "$releases/latest/download"
    } elseif ($env:BEN_VERSION -cmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z') {
        "$releases/download/$env:BEN_VERSION"
    } else {
        throw 'BEN_VERSION must be latest or vX.Y.Z.'
    }

    $dest = if ($env:BEN_INSTALL_DIR) {
        $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:BEN_INSTALL_DIR)
    } else {
        Join-Path $env:LOCALAPPDATA 'Programs\ben'
    }
    if ($dest.Contains(';')) {
        throw 'BEN_INSTALL_DIR cannot contain semicolons.'
    }
    $exe = Join-Path $dest 'ben.exe'
    $stage = Join-Path $dest ('.ben-install-' + [Guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($stage)
    $oldTls = [Net.ServicePointManager]::SecurityProtocol
    try {
        if ($PSVersionTable.PSVersion.Major -eq 5) {
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        }
        $binary = Join-Path $stage $asset
        $manifest = Join-Path $stage 'SHA256SUMS'
        $oldProgress = $ProgressPreference
        try {
            $ProgressPreference = 'SilentlyContinue'
            Invoke-WebRequest -UseBasicParsing -Uri "$url/$asset" -OutFile $binary
            Invoke-WebRequest -UseBasicParsing -Uri "$url/SHA256SUMS" -OutFile $manifest
        } finally {
            $ProgressPreference = $oldProgress
        }

        $pattern = '^(\S+)[ \t]+[*]?' + [regex]::Escape($asset) + '[ \t]*$'
        $entries = @(Select-String -LiteralPath $manifest -Pattern $pattern -CaseSensitive)
        if ($entries.Count -ne 1 -or $entries[0].Matches[0].Groups[1].Value -notmatch '^[0-9a-f]{64}$') {
            throw "Invalid checksum entry for $asset."
        }
        $expected = $entries[0].Matches[0].Groups[1].Value
        if ((Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash -ne $expected) {
            throw "Checksum mismatch for $asset."
        }

        if ([IO.File]::Exists($exe)) {
            [IO.File]::Replace($binary, $exe, [NullString]::Value)
        } else {
            [IO.File]::Move($binary, $exe)
        }
    } finally {
        if ($PSVersionTable.PSVersion.Major -eq 5) {
            [Net.ServicePointManager]::SecurityProtocol = $oldTls
        }
        Remove-Item -LiteralPath $stage -Recurse -Force
    }

    function Add-InstallPath([string]$path, [bool]$expand) {
        $directory = $dest.TrimEnd('\', '/')
        foreach ($entry in ($path -split ';')) {
            $candidate = $entry.Trim().Trim('"')
            if ($expand) {
                $candidate = [Environment]::ExpandEnvironmentVariables($candidate)
            }
            if ($candidate.Replace('/', '\').TrimEnd('\') -eq $directory) {
                return $path
            }
        }
        if ($path -and !$path.EndsWith(';')) {
            $path += ';'
        }
        return $path + $dest
    }

    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $userPath = $key.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
        $kind = if ($null -eq $userPath) { 'String' } else { $key.GetValueKind('Path') }
        $newPath = Add-InstallPath $userPath ($kind -eq 'ExpandString')
        if ($newPath -ne $userPath) {
            $key.SetValue('Path', $newPath, $kind)
            try {
                # Notify other Windows processes without rewriting the registry PATH value.
                [Environment]::SetEnvironmentVariable('BEN_INSTALL_REFRESH', '1', 'User')
                [Environment]::SetEnvironmentVariable('BEN_INSTALL_REFRESH', [NullString]::Value, 'User')
            } catch {
                Write-Verbose "Could not broadcast the PATH change: $_"
            }
        }
    } finally {
        $key.Dispose()
    }
    $env:Path = Add-InstallPath $env:Path $false
    Write-Output "Installed $exe and added its directory to your PATH."
}
