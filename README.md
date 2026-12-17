# zwex

Manage and run zwex tools.

### Linux / macOS

Verified install (needs minisign 2.0+):

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.sh | bash
```

Install without minisign (checksum check only):

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.sh | ZWEX_ALLOW_UNVERIFIED=1 bash
```

### Windows (PowerShell)

Verified install (needs minisign 2.0+):

```powershell
irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.ps1 | iex
```

Install without minisign (checksum check only):

```powershell
$env:ZWEX_ALLOW_UNVERIFIED = "1"; irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.ps1 | iex
```

## Usage

```bash
zwex --help
zwex --version

zwex list
zwex install zwex-hello
zwex run zwex-hello
zwex remove zwex-hello

zwex self-update
zwex self-update --check
```

## Updating

To install the newest version of zwex:

```bash
zwex self-update
```

To only check whether a newer version exists:

```bash
zwex self-update --check
```

## Supported platforms

- Linux: x86_64, ARM64 (glibc 2.35 or newer, for example Ubuntu 22.04+, Debian 12+, Fedora, Arch; Alpine is not supported)
- Windows: 10 and 11, x86_64 and ARM64
- macOS: 11 or newer, Intel and Apple Silicon

## License

See [LICENSE](LICENSE).