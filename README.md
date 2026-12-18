# zwex

Manage and run zwex tools.

### Linux / macOS

**Verified install (requires Minisign 2.0+):**

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.sh | bash
```

**Install without Minisign (SHA-256 checksum verification only):**

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install-without-minisign.sh | bash
```

### Windows (PowerShell)

**Verified install (requires Minisign 2.0+):**

```powershell
irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.ps1 | iex
```

**Install without Minisign (SHA-256 checksum verification only):**

```powershell
irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install-without-minisign.ps1 | iex
```

## Usage

```bash
zwex --help
zwex --version

zwex list
zwex install zwex-hello
zwex zwex-hello
zwex remove zwex-hello
zwex update zwex-hello

zwex update self
zwex update self --check
```

## Updating

To install the newest version of zwex:

```bash
zwex update self
```

To only check whether a newer version exists:

```bash
zwex update self --check
```

## Supported platforms

- Linux: x86_64, ARM64 (glibc 2.35 or newer, for example Ubuntu 22.04+, Debian 12+, Fedora, Arch; Alpine is not supported)
- Windows: 10 and 11, x86_64 and ARM64
- macOS: 11 or newer, Intel and Apple Silicon

## License

See [LICENSE](LICENSE).