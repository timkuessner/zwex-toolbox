# zwex

Manage and run zwex tools. zwex installs command-line tools from a signed registry or from GitHub repositories, then runs them with `zwex TOOL`.

## Installation

### Linux / macOS

Verified install (requires Minisign 2.0+):

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.sh | bash
```

Without Minisign (SHA-256 verification only):

```bash
curl -fsSL https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install-without-minisign.sh | bash
```

### Windows (PowerShell)

Verified install (requires Minisign 2.0+):

```powershell
irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install.ps1 | iex
```

Without Minisign (SHA-256 verification only):

```powershell
irm https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/install/install-without-minisign.ps1 | iex
```

## Usage

```bash
zwex --help | --version
zwex list                     # registry tools + 20 community tools
zwex list installed           # installed tools only
zwex search TEXT              # search registry and community tools
zwex install --search TEXT    # search, then pick what to install
zwex install NAME             # install a verified tool
zwex install OWNER/REPO       # install a community tool
zwex update [NAME | self]     # update everything, one tool, or zwex itself
zwex remove NAME [--force]    # --force skips the pre-remove hook
zwex NAME [ARGS...]           # run an installed tool
```

Notes:

*   `zwex install` on an already-installed tool **updates** it instead of duplicating it (and never downgrades).
    
*   `zwex install --search` prints a numbered table; answer with numbers (`1`, `1 3`, `2-4`) or `all`. Enter cancels.
    
*   Community tools ask `y/N` before every install, update and run. The default is **no**, so scripts and piped input never install or run unverified tools by accident.
    
*   `zwex update` with no arguments updates all installed tools **and** zwex itself.
    

## Supported platforms

*   Linux: x86_64, ARM64 (glibc 2.35 or newer, for example Ubuntu 22.04+, Debian 12+, Fedora, Arch; Alpine is not supported)
    
*   Windows: 10 and 11, x86_64 and ARM64
    
*   macOS: 11 or newer, Intel and Apple Silicon
    

## Verified vs. community tools

|  | Verified (official registry) | Community (`OWNER/REPO`) |
| --- | --- | --- |
| Review | Reviewed by the registry maintainers | Not reviewed |
| Manifest source | Signed registry copy, compared against the repo's `zwex.json` at the release tag | The repo's `zwex.json` |
| Confirmation prompt | None | `y/N` before every install, update and run |
| Install | `zwex install NAME` | `zwex install OWNER/REPO` |

## Publishing a tool

Every tool repository needs a `zwex.json` at its root. The manifest differs by runtime:

**Python tool** (portable archive, package-local virtual environment):

```json
{
  "schema": 1,
  "name": "my-tool",
  "version": "1.0.0",
  "description": "What the tool does.",
  "license": "MIT",
  "entrypoint": { "runtime": "python", "path": "src/main.py" },
  "dependencies": { "requirements": "requirements.txt" },
  "hooks": {
    "post_install": { "script": "scripts/post_install.py" },
    "pre_remove": { "script": "scripts/pre_remove.py" }
  },
  "artifacts": {
    "any": {
      "file": "my-tool-1.0.0.tar.gz",
      "url": "https://github.com/OWNER/REPO/releases/download/v1.0.0/my-tool-1.0.0.tar.gz",
      "format": "tar.gz",
      "sha256": "64-character SHA-256 of the artifact"
    }
  }
}
```

**Native tool** (self-contained binary, one artifact per platform):

```json
{
  "schema": 1,
  "name": "my-tool",
  "version": "1.0.0",
  "description": "What the tool does.",
  "license": "MIT",
  "entrypoint": { "runtime": "native", "path": "my-tool" },
  "hooks": {
    "post_install": { "args": ["setup"] }
  },
  "artifacts": {
    "linux-x86_64": {
      "file": "my-tool-linux-x86_64",
      "url": "https://github.com/OWNER/REPO/releases/download/v1.0.0/my-tool-linux-x86_64",
      "format": "binary",
      "sha256": "64-character SHA-256 of the artifact"
    }
  }
}
``` 

### Hooks

Optional, configured in `zwex.json`:

*   `post_install` — runs after every install, update and reinstall. If it fails, the previous version is restored. Receives `ZWEX_PREVIOUS_VERSION` on updates.
    
*   `pre_remove` — runs before `zwex remove` deletes the tool. `zwex remove --force` skips it.
    

All tools and hooks receive these environment variables:
| Variable | Meaning |
| --- | --- |
| `ZWEX_TOOL_NAME` | tool name from `zwex.json` |
| `ZWEX_TOOL_VERSION` | installed version |
| `ZWEX_TOOL_DIR` | absolute path of the install folder |
| `ZWEX_DATA_DIR` | writable per-tool data directory (deleted on remove) |
| `ZWEX_HOOK` | `post_install` or `pre_remove` (hooks only) |
| `ZWEX_PREVIOUS_VERSION` | version being replaced (post_install on update only) |

### Release steps

1.  Commit `zwex.json` at the repository root.
    
2.  Tag the release `vX.Y.Z` (must match the `version` field) and attach the artifact(s) to the GitHub release.
    
3.  **Community tool:** add the `zwex-tool-unverified` topic to the repository. Users install it with `zwex install OWNER/REPO`.
    
4.  **Verified tool:** open an issue or pull request against `timkuessner/zwex-registry` adding the repository together with its exact `zwex.json`. The registry copy and the repo copy at the tag must match exactly; installs are aborted otherwise. Once the registry is re-signed and published, the tool installs as verified via `zwex install my-tool`.

## Building from source

```bash
git clone https://github.com/timkuessner/zwex-toolbox.git
cd zwex-toolbox
cargo build --release
# binary: target/release/zwex
```

Requires a current stable Rust toolchain (edition 2024).

## License

See [LICENSE](LICENSE).