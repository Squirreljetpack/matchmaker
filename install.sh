#!/bin/sh
#
# matchmaker installation script
#

set -eu

REPO="Squirreljetpack/matchmaker"
APP_NAME="matchmaker-cli"
BINARY_BASE_NAME="mm"
MIN_GLIBC_MAJOR=2
MIN_GLIBC_MINOR=39

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

error() { printf "%bError: %s%b\n" "${RED}" "$1" "${NC}" >&2; exit 1; }
info() { printf "%b%s%b\n" "${GREEN}" "$1" "${NC}"; }
warn() { printf "%bWarning: %s%b\n" "${YELLOW}" "$1" "${NC}" >&2; }

detect_os() {
    case "$(uname -s)" in
        Linux*) echo "linux" ;;
        Darwin*) echo "mac" ;;
        CYGWIN*|MINGW*|MSYS*) error "On Windows, use the PowerShell installer: https://github.com/$REPO/releases/latest/download/${APP_NAME}-installer.ps1" ;;
        *) error "Unsupported OS: $(uname -s)" ;;
    esac
}

detect_arch() {
    _arch="$(uname -m)"
    # Detect Apple Silicon running under Rosetta 2
    if [ "$OS" = "mac" ] && [ "$_arch" = "x86_64" ]; then
        if sysctl -n hw.optional.arm64 2>/dev/null | grep -qx '1'; then
            _arch="aarch64"
        fi
    fi
    case "$_arch" in
        x86_64|amd64) echo "x86_64" ;;
        arm64|aarch64) echo "aarch64" ;;
        *) error "Unsupported architecture: $_arch" ;;
    esac
}

detect_libc() {
    if getconf GNU_LIBC_VERSION >/dev/null 2>&1; then
        echo "gnu"
        return
    fi
    if ldd --version 2>&1 | grep -qi 'musl'; then
        echo "musl"
        return
    fi
    if ldd --version 2>&1 | grep -qi -e 'glibc' -e 'gnu libc'; then
        echo "gnu"
        return
    fi
    _test_bin="$(command -v ls 2>/dev/null || command -v sh 2>/dev/null || true)"
    if [ -n "$_test_bin" ] && ldd "$_test_bin" 2>&1 | grep -qi 'musl'; then
        echo "musl"
        return
    fi
    if ls /lib/ld-musl* /lib64/ld-musl* >/dev/null 2>&1; then
        echo "musl"
        return
    fi
    echo "gnu"
}

check_glibc() {
    _ver="$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{print $NF}' || true)"
    if [ -z "$_ver" ]; then
        _ver="$(ldd --version 2>&1 | awk 'NR==1 {print $NF}' || true)"
    fi
    _major="$(printf '%s' "$_ver" | awk -F. '{print $1}' | tr -cd '0-9')"
    _minor="$(printf '%s' "$_ver" | awk -F. '{print $2}' | tr -cd '0-9')"
    if [ -z "$_major" ] || [ -z "$_minor" ]; then
        return 1
    fi
    if [ "$_major" -gt "$1" ] || { [ "$_major" -eq "$1" ] && [ "$_minor" -ge "$2" ]; }; then
        return 0
    fi
    return 1
}

get_install_dir() {
    # 1. Explicit override
    if [ -n "${INSTALL_DIR:-}" ]; then
        echo "$INSTALL_DIR"
        return
    fi

    # 2. XDG_BIN_HOME
    if [ -n "${XDG_BIN_HOME:-}" ]; then
        echo "$XDG_BIN_HOME"
        return
    fi

    # 3. Cargo bin (only if already in PATH)
    _cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"
    case ":$PATH:" in
        *":$_cargo_bin:"*) echo "$_cargo_bin"; return ;;
    esac

    # 4. Local bin
    if [ -d "$HOME/.local/bin" ] || mkdir -p "$HOME/.local/bin" 2>/dev/null; then
        echo "$HOME/.local/bin"
        return
    fi

    # 5. System fallback
    echo "/usr/local/bin"
}

select_asset() {
    case "$OS:$ARCH" in
        mac:aarch64)     echo "${APP_NAME}-aarch64-apple-darwin.tar.xz" ;;
        mac:x86_64)      echo "${APP_NAME}-x86_64-apple-darwin.tar.xz" ;;
        linux:aarch64)
            if [ "$LIBC" = "musl" ]; then
                error "No musl build available for linux (aarch64)"
            fi
            if ! check_glibc "$MIN_GLIBC_MAJOR" "$MIN_GLIBC_MINOR"; then
                error "System glibc is older than ${MIN_GLIBC_MAJOR}.${MIN_GLIBC_MINOR} and no aarch64 musl build is available"
            fi
            echo "${APP_NAME}-aarch64-unknown-linux-gnu.tar.xz"
            ;;
        linux:x86_64)
            _libc="$LIBC"
            if [ "$_libc" = "gnu" ] && ! check_glibc "$MIN_GLIBC_MAJOR" "$MIN_GLIBC_MINOR"; then
                warn "System glibc is older than ${MIN_GLIBC_MAJOR}.${MIN_GLIBC_MINOR}; falling back to musl build"
                _libc="musl"
            fi
            echo "${APP_NAME}-x86_64-unknown-linux-${_libc}.tar.xz"
            ;;
        *)
            error "No prebuilt binary available for $OS ($ARCH)"
            ;;
    esac
}

main() {
    OS="$(detect_os)"
    ARCH="$(detect_arch)"
    BINARY_NAME="$BINARY_BASE_NAME"

    LIBC=""
    if [ "$OS" = "linux" ]; then
        LIBC="$(detect_libc)"
        info "Detected OS: $OS ($ARCH, $LIBC)"
    else
        info "Detected OS: $OS ($ARCH)"
    fi

    INSTALL_DIR="$(get_install_dir)"
    ASSET_NAME="$(select_asset)"

    if [ -n "${VERSION:-}" ]; then
        DOWNLOAD_URL="https://github.com/$REPO/releases/download/$VERSION/$ASSET_NAME"
    else
        DOWNLOAD_URL="https://github.com/$REPO/releases/latest/download/$ASSET_NAME"
    fi

    TEMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t "$APP_NAME")"
    trap 'rm -rf "$TEMP_DIR"' EXIT INT TERM

    info "Downloading $ASSET_NAME..."
    curl --proto '=https' --tlsv1.2 -fsSL "$DOWNLOAD_URL" -o "$TEMP_DIR/$ASSET_NAME" \
        || error "Download failed. The asset might not exist for this architecture/version."

    info "Extracting $ASSET_NAME..."
    case "$ASSET_NAME" in
        *.tar.xz) tar -xJf "$TEMP_DIR/$ASSET_NAME" -C "$TEMP_DIR" ;;
        *)        tar -xzf "$TEMP_DIR/$ASSET_NAME" -C "$TEMP_DIR" ;;
    esac

    FOUND_BIN="$(find "$TEMP_DIR" -name "$BINARY_NAME" -type f | head -n 1)"
    [ -z "$FOUND_BIN" ] && error "Binary $BINARY_NAME not found in archive"

    # Ensure install directory exists and determine whether sudo is needed
    SUDO=""
    if [ ! -d "$INSTALL_DIR" ]; then
        if ! mkdir -p "$INSTALL_DIR" 2>/dev/null; then
            warn "No write permission to create $INSTALL_DIR. Attempting sudo..."
            SUDO="sudo"
            $SUDO mkdir -p "$INSTALL_DIR"
        fi
    elif [ ! -w "$INSTALL_DIR" ]; then
        warn "No write permission for $INSTALL_DIR. Attempting sudo..."
        SUDO="sudo"
    fi

    TMP_TARGET="$INSTALL_DIR/.${BINARY_NAME}.tmp.$$"
    $SUDO cp "$FOUND_BIN" "$TMP_TARGET"
    $SUDO chmod +x "$TMP_TARGET"
    $SUDO mv -f "$TMP_TARGET" "$INSTALL_DIR/$BINARY_NAME"

    info "Successfully installed to $INSTALL_DIR/$BINARY_NAME"

    case ":$PATH:" in
        *":$INSTALL_DIR:"*) ;;
        *) warn "$INSTALL_DIR is not in PATH. Please add it." ;;
    esac
}

main "$@"
