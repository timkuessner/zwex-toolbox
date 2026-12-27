#!/usr/bin/env bash

set -Eeuo pipefail

TMPD=""
cleanup() {
    if [[ -n "$TMPD" && -d "$TMPD" ]]; then
        rm -rf -- "$TMPD"
    fi
}
trap cleanup EXIT

die() {
    printf 'Error: %s\n' "$*" >&2
    exit 1
}

fetch() {
    curl \
        --fail \
        --location \
        --silent \
        --show-error \
        --proto '=https' \
        --proto-redir '=https' \
        --tlsv1.2 \
        --retry 3 \
        "$1" \
        --output "$2"
}

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{ print tolower($1) }'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{ print tolower($1) }'
    else
        die "sha256sum or shasum is required to verify the downloaded binary."
    fi
}

add_path() {
    local file="$1"
    local line='export PATH="$HOME/.local/bin:$PATH"'

    touch "$file"
    if ! grep -Fqx "$line" "$file"; then
        printf '\n%s\n' "$line" >> "$file"
    fi
}

add_app() (
    umask 022
    exe="$1"
    id='com.timkuessner.zwex'
    png="$TMPD/zwex.png"

    if ! fetch 'https://raw.githubusercontent.com/timkuessner/zwex-toolbox/main/crates/gui/src/assets/zwex.png' "$png"; then
        echo 'Could not download the icon, skipping the app entry.'
        exit 0
    fi

    case "$(uname -s)" in
        Linux)
            data="${XDG_DATA_HOME:-$HOME/.local/share}"
            mkdir -p "$data/applications" "$data/icons"
            cp "$png" "$data/icons/$id.png"
            cat > "$data/applications/$id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=zwex
Comment=Install, update and run zwex tools
Exec="$exe"
Icon=$data/icons/$id.png
Terminal=false
Categories=Utility;
StartupWMClass=$id
EOF
            ;;
        Darwin)
            app="$HOME/Applications/zwex.app"
            set="$TMPD/zwex.iconset"
            mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$set"
            for size in 16 32 128 256 512; do
                sips -z $size $size "$png" --out "$set/icon_${size}x${size}.png" >/dev/null
                sips -z $((size * 2)) $((size * 2)) "$png" --out "$set/icon_${size}x${size}@2x.png" >/dev/null
            done
            iconutil -c icns "$set" -o "$app/Contents/Resources/zwex.icns"
            cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>zwex</string>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundleExecutable</key><string>zwex</string>
<key>CFBundleIconFile</key><string>zwex</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSArchitecturePriority</key><array><string>arm64</string><string>x86_64</string></array>
</dict></plist>
EOF
            printf '#!/bin/sh\nexec "%s"\n' "$exe" > "$app/Contents/MacOS/zwex"
            chmod 755 "$app/Contents/MacOS/zwex"
            touch "$app"
            ;;
    esac
)

main() {
    local repo='timkuessner/zwex-toolbox'
    local base_url="https://github.com/${repo}/releases/latest/download"
    local install_dir="${HOME:?HOME is not set}/.local/bin"
    local os arch platform
    local asset expected actual version staged_file

    os="$(uname -s)"
    arch="$(uname -m)"

    case "$os-$arch" in
        Linux-x86_64)
            platform='linux-x86_64'
            ;;
        Linux-aarch64|Linux-arm64)
            platform='linux-aarch64'
            ;;
        Darwin-x86_64)
            platform='macos-x86_64'
            if [[ "$(sysctl -n sysctl.proc_translated 2>/dev/null || printf '0')" == '1' ]]; then
                platform='macos-aarch64'
            fi
            ;;
        Darwin-arm64)
            platform='macos-aarch64'
            ;;
        *)
            die "Unsupported platform: ${os}-${arch}"
            ;;
    esac

    command -v curl >/dev/null 2>&1 || die 'curl is required.'
    command -v jq >/dev/null 2>&1 || die 'jq is required to read the update manifest.'

    if [[ "$os" == 'Linux' ]]; then
        local ldd_output glibc_version major minor
        ldd_output="$(ldd --version 2>&1 || true)"
        if grep -qi 'musl' <<<"$ldd_output"; then
            die 'musl-based systems (for example Alpine) are not supported.'
        fi

        glibc_version="$(sed -n '1p' <<<"$ldd_output" | grep -oE '[0-9]+\.[0-9]+$' || true)"
        if [[ -n "$glibc_version" ]]; then
            major="${glibc_version%%.*}"
            minor="${glibc_version##*.}"
            if (( major < 2 || (major == 2 && minor < 35) )); then
                die "glibc ${glibc_version} is too old; zwex needs glibc 2.35 or newer."
            fi
        fi
    fi

    umask 077
    TMPD="$(mktemp -d "${TMPDIR:-/tmp}/zwex-install.XXXXXXXX")" \
        || die 'Could not create a temporary directory.'

    printf 'Platform: %s\n' "$platform"
    printf 'Downloading zwex update manifest...\n'
    fetch "$base_url/update.json" "$TMPD/update.json" \
        || die 'Could not download the update manifest.'

    printf 'Minisign verification is not used; SHA-256 verification is enabled.\n'

    jq -e '
        type == "object"
        and .schema == 1
        and (.version | type == "string" and test("^[0-9]+\\.[0-9]+\\.[0-9]+$"))
        and (.assets | type == "object")
    ' "$TMPD/update.json" >/dev/null \
        || die 'The update manifest is malformed or uses an unsupported schema.'

    version="$(jq -er '.version' "$TMPD/update.json")" \
        || die 'The update manifest has no version.'
    asset="$(jq -er --arg platform "$platform" \
        '.assets[$platform] | select(type == "object") | .file | select(type == "string")' \
        "$TMPD/update.json")" \
        || die "No build is available for ${platform}."
    expected="$(jq -er --arg platform "$platform" \
        '.assets[$platform] | select(type == "object") | .sha256 | select(type == "string")' \
        "$TMPD/update.json" | tr '[:upper:]' '[:lower:]')" \
        || die "The update manifest has no SHA-256 digest for ${platform}."

    [[ "$asset" =~ ^[A-Za-z0-9._+-]{1,255}$ && "$asset" != '.' && "$asset" != '..' ]] \
        || die 'The update manifest contains an invalid asset filename.'
    [[ "$expected" =~ ^[a-f0-9]{64}$ ]] \
        || die 'The update manifest contains an invalid SHA-256 digest.'

    printf 'Downloading zwex %s (%s)...\n' "$version" "$asset"
    fetch "$base_url/$asset" "$TMPD/$asset" \
        || die "Could not download ${asset}."

    actual="$(sha256_file "$TMPD/$asset")"
    if [[ "$expected" != "$actual" ]]; then
        die "SHA-256 verification FAILED for ${asset}. Nothing was installed."
    fi
    printf 'Binary SHA-256 OK.\n'

    if [[ ! -x "$TMPD/$asset" ]]; then
        chmod 755 "$TMPD/$asset" || die 'Could not mark the downloaded binary as executable.'
    fi
    "$TMPD/$asset" --version >/dev/null \
        || die 'The downloaded zwex binary could not be executed. Nothing was installed.'

    mkdir -p "$install_dir" || die "Could not create ${install_dir}."
    staged_file="$(mktemp "$install_dir/.zwex.XXXXXXXX")" \
        || die "Could not create a temporary file in ${install_dir}."

    if ! cp "$TMPD/$asset" "$staged_file" || ! chmod 755 "$staged_file"; then
        rm -f -- "$staged_file"
        die 'Could not prepare the new zwex executable. The existing installation was not changed.'
    fi

    if ! mv -f -- "$staged_file" "$install_dir/zwex"; then
        rm -f -- "$staged_file"
        die 'Could not install zwex. The existing installation was not intentionally replaced.'
    fi

    printf 'Installed zwex to %s/zwex\n' "$install_dir"

    add_app "$install_dir/zwex" || echo 'Could not add the app entry.'

    case ":${PATH:-}:" in
        *":${install_dir}:"*)
            ;;
        *)
            if [[ "${ZWEX_NO_MODIFY_PATH:-}" == '1' ]]; then
                printf 'Add %s to your PATH to use zwex.\n' "$install_dir"
            else
                case "${SHELL:-}" in
                    */zsh)
                        add_path "$HOME/.zshrc"
                        add_path "$HOME/.zprofile"
                        printf 'Added %s to PATH. Open a new terminal to use it.\n' "$install_dir"
                        ;;
                    */bash)
                        add_path "$HOME/.bashrc"
                        if [[ -f "$HOME/.bash_profile" ]]; then
                            add_path "$HOME/.bash_profile"
                        else
                            add_path "$HOME/.profile"
                        fi
                        printf 'Added %s to PATH. Open a new terminal to use it.\n' "$install_dir"
                        ;;
                    */fish)
                        printf 'Run this once to add zwex to your PATH: fish_add_path %s\n' "$install_dir"
                        ;;
                    *)
                        add_path "$HOME/.profile"
                        printf 'Added %s to PATH. Log in again or open a new terminal to use it.\n' "$install_dir"
                        ;;
                esac
            fi
            ;;
    esac

    printf '\nInstallation complete.\n'
    "$install_dir/zwex" --version
}

main "$@"