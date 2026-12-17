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
        "X64" { $Asset = "zwex-toolbox-windows-x86_64.exe" }
        "Arm64" { $Asset = "zwex-toolbox-windows-aarch64.exe" }
        default { throw "Unsupported architecture: $Architecture" }
    }

    $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\zwex"
    $Destination = Join-Path $InstallDir "zwex.exe"

    $TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("zwex-install-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

    try {
        $BinaryFile = Join-Path $TempDir $Asset
        $SumsFile = Join-Path $TempDir "checksums.txt"
        $SigFile = Join-Path $TempDir "checksums.txt.minisig2"
        $PubFile = Join-Path $TempDir "updates.pub"

        Write-Host "Downloading zwex..."
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/checksums.txt" -OutFile $SumsFile
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/checksums.txt.minisig2" -OutFile $SigFile
        Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/$Asset" -OutFile $BinaryFile

        $Minisign = Get-Command minisign -ErrorAction SilentlyContinue
        if ($Minisign) {
            Set-Content -Path $PubFile -Encoding ascii -Value @(
                "untrusted comment: zwex updates key",
                $PubKey
            )
            & $Minisign.Source -Vq -p $PubFile -x $SigFile -m $SumsFile
            if ($LASTEXITCODE -ne 0) {
                throw "Signature verification FAILED (is your minisign version 2.0 or newer?). Nothing was installed."
            }
            Write-Host "Signature OK."
        }
        elseif ($env:ZWEX_ALLOW_UNVERIFIED -eq "1") {
            Write-Warning "minisign not found; skipping signature check."
        }
        else {
            throw ("minisign 2.0 or newer is required to verify the download " +
                "(https://github.com/jedisct1/minisign). Install it, or set " +
                "`$env:ZWEX_ALLOW_UNVERIFIED = '1' to continue with a checksum-only check.")
        }

        $Expected = $null
        foreach ($Line in Get-Content -Path $SumsFile) {
            $Parts = $Line -split "\s+", 2
            if ($Parts.Count -eq 2 -and $Parts[1].Trim().TrimStart("*") -eq $Asset) {
                $Expected = $Parts[0].ToLowerInvariant()
                break
            }
        }

        $Actual = (Get-FileHash -Path $BinaryFile -Algorithm SHA256).Hash.ToLowerInvariant()
        if (-not $Expected -or $Expected -ne $Actual) {
            throw "Checksum mismatch for $Asset. Nothing was installed."
        }
        Write-Host "Checksum OK."

        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

        if (Test-Path $Destination) {
            $Old = "$Destination.old"
            Remove-Item $Old -Force -ErrorAction SilentlyContinue
            Move-Item -Force $Destination $Old
        }
        Move-Item -Force $BinaryFile $Destination
        Remove-Item "$Destination.old" -Force -ErrorAction SilentlyContinue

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