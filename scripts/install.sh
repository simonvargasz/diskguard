#!/usr/bin/env bash
set -euo pipefail

REPO="simonvargasz/diskguard"
OS="$(uname -s)"
ARCH="$(uname -m)"

if [ "$OS" != "Linux" ]; then
  echo "Error: install.sh currently supports Linux / WSL x86_64 (detected OS: $OS)." >&2
  exit 1
fi

case "$ARCH" in
  x86_64|amd64) ;;
  *)
    echo "Error: prebuilt Linux portable archive is x86_64 only (detected arch: $ARCH)." >&2
    exit 1
    ;;
esac

if ! command -v curl >/dev/null 2>&1; then
  echo "Error: 'curl' is required to install DiskGuard." >&2
  exit 1
fi

INSTALL_DIR="${DISKGUARD_DIR:-$HOME/.local/bin}"

if [ -n "${DISKGUARD_VERSION:-}" ]; then
  TAG="$DISKGUARD_VERSION"
  case "$TAG" in
    v*) ;;
    *) TAG="v$TAG" ;;
  esac
else
  TAG="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
    | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' \
    | head -n 1 || true)"
  if [ -z "$TAG" ]; then
    TAG="v0.2.0"
  fi
fi

ASSET="diskguard-${TAG}-linux-x86_64-portable.tar.gz"
BASE_URL="https://github.com/$REPO/releases/download/$TAG"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Downloading DiskGuard $TAG (Linux x86_64 portable)..."
curl -fsSL "$BASE_URL/$ASSET" -o "$TMP_DIR/$ASSET"
curl -fsSL "$BASE_URL/SHA256SUMS.txt" -o "$TMP_DIR/SHA256SUMS.txt"

EXPECTED="$(awk -v f="$ASSET" '$2 == f || $2 == "*"f || $2 ~ ("/"f"$") { print tolower($1); exit }' "$TMP_DIR/SHA256SUMS.txt")"
if [ -z "$EXPECTED" ]; then
  echo "Error: checksum entry for '$ASSET' not found in SHA256SUMS.txt" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "$TMP_DIR/$ASSET" | awk '{print tolower($1)}')"
elif command -v shasum >/dev/null 2>&1; then
  ACTUAL="$(shasum -a 256 "$TMP_DIR/$ASSET" | awk '{print tolower($1)}')"
else
  echo "Error: sha256sum or shasum is required to verify download integrity." >&2
  exit 1
fi

if [ "$ACTUAL" != "$EXPECTED" ]; then
  echo "Error: SHA-256 verification failed (expected $EXPECTED, got $ACTUAL)." >&2
  exit 1
fi
echo "SHA-256 verified ($ACTUAL)."

mkdir -p "$TMP_DIR/extract" "$INSTALL_DIR"
tar -xzf "$TMP_DIR/$ASSET" -C "$TMP_DIR/extract"

BIN_SRC="$(find "$TMP_DIR/extract" -type f -name diskguard | head -n 1)"
if [ -z "$BIN_SRC" ]; then
  echo "Error: diskguard binary not found inside $ASSET" >&2
  exit 1
fi

cp "$BIN_SRC" "$INSTALL_DIR/diskguard"
chmod 755 "$INSTALL_DIR/diskguard"

echo ""
echo "Installed DiskGuard to: $INSTALL_DIR/diskguard"
"$INSTALL_DIR/diskguard" --version

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    echo "Note: add '$INSTALL_DIR' to your PATH to run 'diskguard' from anywhere:"
    echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
    ;;
esac
