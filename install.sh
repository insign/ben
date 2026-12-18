#!/bin/sh

install_ben() {
    set -eu

    fail() {
        printf 'ben: %s\n' "$*" >&2
        exit 1
    }

    system=$(uname -s)
    arch=$(uname -m)
    case "$system/$arch" in
        Linux/x86_64) asset=ben-linux-x86_64 ;;
        Linux/aarch64|Linux/arm64) asset=ben-linux-aarch64 ;;
        Darwin/arm64) asset=ben-macos-arm64 ;;
        Darwin/x86_64)
            if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || :)" = 1 ]; then
                asset=ben-macos-arm64
            else
                asset=ben-macos-x86_64
            fi
            ;;
        *) fail "unsupported platform: $system/$arch" ;;
    esac

    releases=https://github.com/insign/ben/releases
    version=${BEN_VERSION:-latest}
    case "$version" in
        latest) url=$releases/latest/download ;;
        *[!v0-9.]*) fail 'BEN_VERSION must be latest or vX.Y.Z' ;;
        *)
            printf '%s\n' "$version" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' ||
                fail 'BEN_VERSION must be latest or vX.Y.Z'
            url=$releases/download/$version
            ;;
    esac

    download() {
        if command -v curl >/dev/null 2>&1; then
            curl -fsSL --proto '=https' --proto-redir '=https' -o "$2" "$1"
        elif command -v wget >/dev/null 2>&1; then
            wget -q -O "$2" "$1"
        else
            fail 'curl or wget is required'
        fi
    }

    dest=${BEN_INSTALL_DIR:-"$HOME/.local/bin"}
    case "$dest" in
        /*) ;;
        *) dest=$PWD/$dest ;;
    esac
    mkdir -p "$dest"
    stage=$(mktemp -d "$dest/.ben-install.XXXXXXXX")
    trap 'rm -rf "$stage"' EXIT
    trap 'exit 1' HUP INT TERM

    download "$url/$asset" "$stage/$asset" || fail "could not download $asset"
    download "$url/SHA256SUMS" "$stage/SHA256SUMS" || fail 'could not download SHA256SUMS'
    expected=$(LC_ALL=C awk -v asset="$asset" '
        { sub(/\r$/, "") }
        NF == 2 && ($2 == asset || $2 == "*" asset) { count++; hash = $1 }
        END {
            if (count != 1 || length(hash) != 64 || hash ~ /[^[:xdigit:]]/) exit 1
            print tolower(hash)
        }
    ' "$stage/SHA256SUMS") || fail "invalid checksum entry for $asset"

    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum < "$stage/$asset")
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 < "$stage/$asset")
    else
        fail 'sha256sum or shasum is required'
    fi
    [ "${actual%% *}" = "$expected" ] || fail "checksum mismatch for $asset"

    [ ! -d "$dest/ben" ] || fail "$dest/ben is a directory"
    chmod 755 "$stage/$asset"
    mv -f "$stage/$asset" "$dest/ben"
    printf 'Installed %s/ben. Add %s to your PATH if needed.\n' "$dest" "$dest"
}

install_ben
