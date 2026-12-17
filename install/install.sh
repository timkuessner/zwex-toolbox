#!/usr/bin/env bash

set -euo pipefail

TMPD=""
cleanup() {
    if [[ -n "$TMPD" ]]; then
        rm -rf "$TMPD"
    fi
    return 0
}
trap cleanup EXIT

die() {
    echo "$*" >&2
    exit 1
}

main() {
    local PUBKEY='U0xhnTSdnjhmlVmBuBt3Md7/qo/lUKRaujRCr47IYGmGsQQpfQQQ69If'

    local REPO="timkuessner/zwex-toolbox"
    local BASE_URL="https://github.com/${REPO}/releases/latest/download"
    local INSTALL_DIR="${HOME:?HOME is not set}/.local/bin"

    local OS ARCH PLATFORM
    OS="$(uname -s)"
    ARCH="$(uname -m)"

    case "$OS-$ARCH" in
        Linux-x86_64)
            PLATFORM="linux-x86_64"
            ;;
        Linux-aarch64|Linux-arm64)
            PLATFORM="linux-aarch64"
            ;;
        Darwin-x86_64)
            PLATFORM="macos-x86_64"
            if [[ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" == "1" ]]; then
                PLATFORM="macos-aarch64"
            fi
            ;;
        Darwin-arm64)
            PLATFORM="macos-aarch64"
            ;;
        *)
            die "Unsupported platform: $OS-$ARCH"
            ;;
    esac

    command -v curl >/dev/null 2>&1 || die "curl is required."
    command -v jq >/dev/null 2>&1 || die "jq is required to read the signed update manifest."
    command -v minisign >/dev/null 2>&1 || die "Minisign 2.0 or newer is required to verify the update manifest."

    if [[ "$OS" == "Linux" ]]; then
        local LDD_OUT GLIBC_VERSION
        LDD_OUT="$(ldd --version 2>&1 || true)"
        if grep -qi musl <<<"$LDD_OUT"; then
            die "musl-based systems (for example Alpine) are not supported."
        fi
        GLIBC_VERSION="$(sed -n '1p' <<<"$LDD_OUT" | grep -oE '[0-9]+\.[0-9]+$' || true)"
        if [[ -n "$GLIBC_VERSION" ]]; then
            local MAJOR="${GLIBC_VERSION%%.*}" MINOR="${GLIBC_VERSION##*.}"
            if (( MAJOR < 2 || (MAJOR == 2 && MINOR < 35) )); then
                die "glibc $GLIBC_VERSION is too old; zwex needs glibc 2.35 or newer."
            fi
        fi
    fi

    TMPD="$(mktemp -d)"

    fetch() {
        curl --fail --location --silent --show-error \
            --proto '=https' --tlsv1.2 \
            "$1" --output "$2"
    }

    echo "Downloading zwex update manifest..."
    fetch "$BASE_URL/update.json" "$TMPD/update.json"
    fetch "$BASE_URL/update.json.minisig2" "$TMPD/update.json.minisig2"

    if ! minisign -V -q -P "$PUBKEY" \
        -x "$TMPD/update.json.minisig2" \
        -m "$TMPD/update.json"; then
        die "Manifest signature verification FAILED. Nothing was installed."
    fi
    echo "Manifest signature OK."

    jq -e '.schema == 1' "$TMPD/update.json" >/dev/null \
        || die "Unsupported or malformed update manifest."

    local ASSET EXPECTED
    ASSET="$(jq -er --arg platform "$PLATFORM" '.assets[$platform].file | strings' "$TMPD/update.json")" \
        || die "No build is available for $PLATFORM."
    EXPECTED="$(jq -er --arg platform "$PLATFORM" '.assets[$platform].sha256 | strings' "$TMPD/update.json" | tr '[:upper:]' '[:lower:]')" \
        || die "The update manifest has no SHA-256 digest for $PLATFORM."

    [[ "$ASSET" =~ ^[A-Za-z0-9._+-]{1,255}$ && "$ASSET" != "." && "$ASSET" != ".." ]] \
        || die "The update manifest contains an invalid asset filename."
    [[ "$EXPECTED" =~ ^[a-f0-9]{64}$ ]] \
        || die "The update manifest contains an invalid SHA-256 digest."

    echo "Downloading $ASSET..."
    fetch "$BASE_URL/$ASSET" "$TMPD/$ASSET"

    local ACTUAL
    if command -v sha256sum >/dev/null 2>&1; then
        ACTUAL="$(sha256sum "$TMPD/$ASSET" | awk '{ print $1 }')"
    elif command -v shasum >/dev/null 2>&1; then
        ACTUAL="$(shasum -a 256 "$TMPD/$ASSET" | awk '{ print $1 }')"
    else
        die "sha256sum or shasum is required."
    fi

    if [[ "$EXPECTED" != "$ACTUAL" ]]; then
        die "SHA-256 verification FAILED for $ASSET. Nothing was installed."
    fi
    echo "Binary SHA-256 OK."

    mkdir -p "$INSTALL_DIR"
    cp "$TMPD/$ASSET" "$INSTALL_DIR/.zwex.new"
    chmod 755 "$INSTALL_DIR/.zwex.new"
    mv -f "$INSTALL_DIR/.zwex.new" "$INSTALL_DIR/zwex"

    echo "Installed zwex to $INSTALL_DIR/zwex"

    add_path() {
        local file="$1"
        local line='export PATH="$HOME/.local/bin:$PATH"'

        touch "$file"
        if ! grep -Fqx "$line" "$file"; then
            printf '\n%s\n' "$line" >> "$file"
        fi
    }

    case ":$PATH:" in
        *":$INSTALL_DIR:"*)
            ;;
        *)
            if [[ "${ZWEX_NO_MODIFY_PATH:-}" == "1" ]]; then
                echo "Add $INSTALL_DIR to your PATH to use zwex."
            else
                case "${SHELL:-}" in
                    */zsh)
                        add_path "$HOME/.zshrc"
                        add_path "$HOME/.zprofile"
                        echo "Added $INSTALL_DIR to PATH. Open a new terminal to use it."
                        ;;
                    */bash)
                        add_path "$HOME/.bashrc"
                        if [[ -f "$HOME/.bash_profile" ]]; then
                            add_path "$HOME/.bash_profile"
                        else
                            add_path "$HOME/.profile"
                        fi
                        echo "Added $INSTALL_DIR to PATH. Open a new terminal to use it."
                        ;;
                    */fish)
                        echo "Run this once to add zwex to your PATH: fish_add_path $INSTALL_DIR"
                        ;;
                    *)
                        add_path "$HOME/.profile"
                        echo "Added $INSTALL_DIR to PATH. Log in again or open a new terminal to use it."
                        ;;
                esac
            fi
            ;;
    esac

    export PATH="$INSTALL_DIR:$PATH"

    echo
    echo "Installation complete."
    "$INSTALL_DIR/zwex" --version || true
}

main "$@"