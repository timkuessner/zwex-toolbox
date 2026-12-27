function Install-Zwex {
    $ErrorActionPreference = "Stop"
    $ProgressPreference = "SilentlyContinue"

    try {
        [Net.ServicePointManager]::SecurityProtocol =
            [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }
    catch { }

    $PubKey = "U0xhnTSdnjhmlVmBuBt3Md7/qo/lUKRaujRCr47IYGmGsQQpfQQQ69If"

    $Repo = "timkuessner/zwex-toolbox"
    $BaseUrl = "https://github.com/$Repo/releases/latest/download"

    $Architecture = $null
    try {
        $Architecture = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    }
    catch { }

    if (-not $Architecture) {
        $Raw = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
        $Architecture = switch ($Raw) {
            "AMD64" { "X64" }
            "ARM64" { "Arm64" }
            default { $Raw }
        }
    }

    switch ($Architecture) {
        "X64" { $Platform = "windows-x86_64" }
        "Arm64" { $Platform = "windows-aarch64" }
        default { throw "Unsupported architecture: $Architecture" }
    }

    $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\zwex"
    $Destination = Join-Path $InstallDir "zwex.exe"

    $TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("zwex-install-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

    try {
        $ManifestFile = Join-Path $TempDir "update.json"
        $SignatureFile = Join-Path $TempDir "update.json.minisig2"
        $BinaryFile = $null

        Write-Host "Downloading zwex manifest..."
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/update.json" -OutFile $ManifestFile
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/update.json.minisig2" -OutFile $SignatureFile

        $Minisign = Get-Command minisign -ErrorAction SilentlyContinue
        if (-not $Minisign) {
            throw "Minisign 2.0 or newer is required to verify the update manifest (https://github.com/jedisct1/minisign)."
        }

        & $Minisign.Source -V -q -P $PubKey -x $SignatureFile -m $ManifestFile
        if ($LASTEXITCODE -ne 0) {
            throw "Manifest signature verification FAILED. Nothing was installed."
        }
        Write-Host "Manifest signature OK."

        $Manifest = Get-Content -Raw -Path $ManifestFile | ConvertFrom-Json
        if ([int]$Manifest.schema -ne 1) {
            throw "Unsupported update manifest schema: $($Manifest.schema)"
        }

        $AssetProperty = $Manifest.assets.PSObject.Properties[$Platform]
        if (-not $AssetProperty) {
            throw "No zwex build is available for $Platform."
        }

        $AssetEntry = $AssetProperty.Value
        $Asset = [string]$AssetEntry.file
        $Expected = ([string]$AssetEntry.sha256).ToLowerInvariant()

        if ($Asset -notmatch '^[A-Za-z0-9._+-]{1,255}$' -or $Asset -in @(".", "..")) {
            throw "The update manifest contains an invalid asset filename."
        }
        if ($Expected -notmatch '^[a-f0-9]{64}$') {
            throw "The update manifest contains an invalid SHA-256 digest."
        }

        $BinaryFile = Join-Path $TempDir $Asset
        Write-Host "Downloading $Asset..."
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/$Asset" -OutFile $BinaryFile

        $Actual = (Get-FileHash -Path $BinaryFile -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($Expected -ne $Actual) {
            throw "SHA-256 verification FAILED for $Asset. Nothing was installed."
        }
        Write-Host "Binary SHA-256 OK."

        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

        $Old = "$Destination.old"
        if (Test-Path $Destination) {
            Remove-Item $Old -Force -ErrorAction SilentlyContinue
            Move-Item -Force $Destination $Old
        }

        try {
            Move-Item -Force $BinaryFile $Destination
        }
        catch {
            if ((Test-Path $Old) -and -not (Test-Path $Destination)) {
                Move-Item -Force $Old $Destination
            }
            throw
        }
        Remove-Item $Old -Force -ErrorAction SilentlyContinue

        try {
            $Icon = Join-Path $InstallDir "zwex.ico"
            $Link = Join-Path ([Environment]::GetFolderPath("Programs")) "zwex.lnk"
            $Shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($Link)
            $Shortcut.TargetPath = $Destination
            try {
                Invoke-WebRequest -UseBasicParsing -OutFile $Icon -Uri "https://raw.githubusercontent.com/$Repo/main/crates/gui/src/assets/zwex.ico"
                $Shortcut.IconLocation = "$Icon,0"
            }
            catch {
                Write-Warning "Could not download the icon."
            }
            $Shortcut.Save()
        }
        catch {
            Write-Warning "Could not create the Start menu shortcut: $($_.Exception.Message)"
        }

        $Changed = $false
        $EnvKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
        try {
            $RawPath = [string]$EnvKey.GetValue(
                "Path", "",
                [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $Entries = @($RawPath -split ";" | Where-Object { $_ })
            $Normalized = @($Entries | ForEach-Object { $_.TrimEnd("\") })

            if ($Normalized -notcontains $InstallDir.TrimEnd("\")) {
                $NewPath = (@($Entries) + $InstallDir) -join ";"
                $EnvKey.SetValue("Path", $NewPath, [Microsoft.Win32.RegistryValueKind]::ExpandString)
                $Changed = $true
            }
        }
        finally {
            $EnvKey.Close()
        }

        if ($Changed) {
            try {
                [Environment]::SetEnvironmentVariable("ZWEX_PATH_REFRESH", "1", "User")
                [Environment]::SetEnvironmentVariable("ZWEX_PATH_REFRESH", $null, "User")
            }
            catch { }
        }

        $SessionEntries = @($env:Path -split ";" | ForEach-Object { $_.TrimEnd("\") })
        if ($SessionEntries -notcontains $InstallDir.TrimEnd("\")) {
            $env:Path += ";$InstallDir"
        }

        Write-Host "Installed zwex to $Destination"
        & $Destination --version
        Write-Host "Open a new terminal if 'zwex' is not found yet."
    }
    finally {
        Remove-Item -Recurse -Force $TempDir -ErrorAction SilentlyContinue
    }
}

Install-Zwex