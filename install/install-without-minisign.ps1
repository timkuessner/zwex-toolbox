function Install-Zwex {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    try {
        [Net.ServicePointManager]::SecurityProtocol =
            [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }
    catch {
    }

    $Repo = 'timkuessner/zwex-toolbox'
    $BaseUrl = "https://github.com/$Repo/releases/latest/download"

    if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        throw 'LOCALAPPDATA is not set. Cannot determine the installation directory.'
    }

    $Architecture = $null
    try {
        $Architecture = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    }
    catch {
        $RawArchitecture = if ($env:PROCESSOR_ARCHITEW6432) {
            $env:PROCESSOR_ARCHITEW6432
        }
        else {
            $env:PROCESSOR_ARCHITECTURE
        }

        $Architecture = switch ($RawArchitecture) {
            'AMD64' { 'X64' }
            'ARM64' { 'Arm64' }
            default { $RawArchitecture }
        }
    }

    switch ($Architecture) {
        'X64' { $Platform = 'windows-x86_64' }
        'Arm64' { $Platform = 'windows-aarch64' }
        default { throw "Unsupported architecture: $Architecture" }
    }

    $InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\zwex'
    $Destination = Join-Path $InstallDir 'zwex.exe'
    $TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("zwex-install-" + [guid]::NewGuid().ToString('N'))
    $StagedFile = $null

    New-Item -ItemType Directory -Path $TempDir | Out-Null

    try {
        $ManifestFile = Join-Path $TempDir 'update.json'

        Write-Host "Platform: $Platform"
        Write-Host 'Downloading zwex update manifest...'
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/update.json" -OutFile $ManifestFile

        Write-Host 'Minisign verification is not used; SHA-256 verification is enabled.'

        try {
            $Manifest = Get-Content -Raw -LiteralPath $ManifestFile | ConvertFrom-Json
        }
        catch {
            throw "The downloaded update manifest is not valid JSON: $($_.Exception.Message)"
        }

        if ($null -eq $Manifest -or [int]$Manifest.schema -ne 1) {
            throw 'The update manifest is malformed or uses an unsupported schema.'
        }
        if ([string]$Manifest.version -notmatch '^\d+\.\d+\.\d+$') {
            throw 'The update manifest has an invalid version.'
        }
        if ($null -eq $Manifest.assets) {
            throw 'The update manifest has no assets object.'
        }

        $AssetProperty = $Manifest.assets.PSObject.Properties[$Platform]
        if ($null -eq $AssetProperty -or $null -eq $AssetProperty.Value) {
            throw "No zwex build is available for $Platform."
        }

        $AssetEntry = $AssetProperty.Value
        $Asset = [string]$AssetEntry.file
        $Expected = ([string]$AssetEntry.sha256).ToLowerInvariant()

        if ($Asset -notmatch '^[A-Za-z0-9._+-]{1,255}$' -or $Asset -in @('.', '..')) {
            throw 'The update manifest contains an invalid asset filename.'
        }
        if ($Expected -notmatch '^[a-f0-9]{64}$') {
            throw 'The update manifest contains an invalid SHA-256 digest.'
        }

        $BinaryFile = Join-Path $TempDir $Asset
        Write-Host "Downloading zwex $($Manifest.version) ($Asset)..."
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/$Asset" -OutFile $BinaryFile

        $Actual = (Get-FileHash -LiteralPath $BinaryFile -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($Expected -ne $Actual) {
            throw "SHA-256 verification FAILED for $Asset. Nothing was installed."
        }
        Write-Host 'Binary SHA-256 OK.'

        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
        $StagedFile = Join-Path $InstallDir ('.zwex-' + [guid]::NewGuid().ToString('N') + '.new')
        $BackupFile = Join-Path $InstallDir ('.zwex-' + [guid]::NewGuid().ToString('N') + '.old')
        Copy-Item -LiteralPath $BinaryFile -Destination $StagedFile

        $HadPreviousInstallation = Test-Path -LiteralPath $Destination -PathType Leaf
        if ($HadPreviousInstallation) {
            Move-Item -LiteralPath $Destination -Destination $BackupFile
        }

        try {
            [System.IO.File]::Move($StagedFile, $Destination)
        }
        catch {
            if (Test-Path -LiteralPath $Destination -PathType Leaf) {
                Remove-Item -LiteralPath $Destination -Force
            }
            if ($HadPreviousInstallation -and (Test-Path -LiteralPath $BackupFile -PathType Leaf)) {
                Move-Item -LiteralPath $BackupFile -Destination $Destination
            }
            throw "Could not install zwex. The previous installation was restored when possible. $($_.Exception.Message)"
        }

        if (Test-Path -LiteralPath $BackupFile) {
            Remove-Item -LiteralPath $BackupFile -Force -ErrorAction SilentlyContinue
        }

        try {
            $Icon = Join-Path $InstallDir 'zwex.ico'
            $Link = Join-Path ([Environment]::GetFolderPath('Programs')) 'zwex.lnk'
            $Shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($Link)
            $Shortcut.TargetPath = $Destination
            try {
                Invoke-WebRequest -UseBasicParsing -OutFile $Icon -Uri "https://raw.githubusercontent.com/$Repo/main/crates/gui/src/assets/zwex.ico"
                $Shortcut.IconLocation = "$Icon,0"
            }
            catch {
                Write-Warning 'Could not download the icon.'
            }
            $Shortcut.Save()
        }
        catch {
            Write-Warning "Could not create the Start menu shortcut: $($_.Exception.Message)"
        }

        try {
            $EnvironmentKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
            if ($null -eq $EnvironmentKey) {
                throw 'Could not open the current-user environment registry key.'
            }

            try {
                $RawPath = [string]$EnvironmentKey.GetValue(
                    'Path',
                    '',
                    [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames
                )
                $Entries = @($RawPath -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
                $NormalizedEntries = @($Entries | ForEach-Object { $_.Trim().TrimEnd([char]92) })
                $NormalizedInstallDir = $InstallDir.TrimEnd([char]92)

                if ($NormalizedEntries -notcontains $NormalizedInstallDir) {
                    $NewPath = (@($Entries) + $InstallDir) -join ';'
                    $EnvironmentKey.SetValue(
                        'Path',
                        $NewPath,
                        [Microsoft.Win32.RegistryValueKind]::ExpandString
                    )
                    [Environment]::SetEnvironmentVariable('Path', $NewPath, 'User')
                }
            }
            finally {
                $EnvironmentKey.Close()
            }
        }
        catch {
            Write-Warning "zwex was installed, but the user PATH could not be updated: $($_.Exception.Message)"
        }

        $SessionEntries = @($env:Path -split ';' | ForEach-Object { $_.Trim().TrimEnd([char]92) })
        if ($SessionEntries -notcontains $InstallDir.TrimEnd([char]92)) {
            if ([string]::IsNullOrWhiteSpace($env:Path)) {
                $env:Path = $InstallDir
            }
            else {
                $env:Path = "$env:Path;$InstallDir"
            }
        }

        Write-Host "Installed zwex to $Destination"
        try {
            & $Destination --version
            if ($LASTEXITCODE -ne 0) {
                Write-Warning 'zwex was installed, but its version check returned a non-zero exit code.'
            }
        }
        catch {
            Write-Warning "zwex was installed, but its version check failed: $($_.Exception.Message)"
        }
        Write-Host "Open a new terminal if 'zwex' is not found yet."
    }
    finally {
        if ($StagedFile -and (Test-Path -LiteralPath $StagedFile -PathType Leaf)) {
            Remove-Item -LiteralPath $StagedFile -Force -ErrorAction SilentlyContinue
        }
        Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Install-Zwex