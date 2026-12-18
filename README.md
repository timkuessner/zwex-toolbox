# zwex

Manage and run zwex tools.

## Installation

### Linux / macOS

**Verified install (requires Minisign 2.0+):**

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.sh | bash
```

**Without Minisign (SHA-256 verification only):**

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install-without-minisign.sh | bash
```

### Windows (PowerShell)

**Verified install (requires Minisign 2.0+):**

```powershell
irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.ps1 | iex
```

**Without Minisign (SHA-256 verification only):**

```powershell
irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install-without-minisign.ps1 | iex
```

## Usage

```bash
zwex --help
zwex --version

zwex list
zwex search tool
zwex info tool
zwex install tool
zwex install --search tool
zwex tool

zwex update tool
zwex update tool --check
zwex update self
zwex update self --check
zwex update

zwex remove tool
zwex verify
zwex clean
zwex doctor
zwex sync
```

## Community packages

Community packages are unverified and require explicit opt-in.

```bash
zwex search python --community
zwex info owner/repository
zwex install owner/repository --allow-unverified
zwex install --search python --community
zwex remove
```

## Supported platforms

- Linux: x86_64, ARM64 (glibc 2.35 or newer, for example Ubuntu 22.04+, Debian 12+, Fedora, Arch; Alpine is not supported)
- Windows: 10 and 11, x86_64 and ARM64
- macOS: 11 or newer, Intel and Apple Silicon

## License

See [LICENSE](LICENSE).