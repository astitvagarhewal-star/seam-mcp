#!/bin/sh
# seam-mcp prebuilt binary installer.
# Detects OS/arch, downloads the matching GitHub Release archive, verifies its
# SHA-256 when a .sha256 file is published, and installs `seam-mcp` into
# ${INSTALL_DIR:-$HOME/.local/bin}. No root required.
set -eu

REPO="astitvagarhewal-star/seam-mcp"
VERSION="${SEAM_VERSION:-latest}"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"

uname_s="$(uname -s)"
case "$uname_s" in
  Linux*)           os="linux" ;;
  Darwin*)          os="macos" ;;
  MINGW*|MSYS*|CYGWIN*) os="windows" ;;
  *)
    echo "install.sh: unsupported operating system: $uname_s" >&2
    exit 1
    ;;
esac

uname_m="$(uname -m)"
case "$uname_m" in
  x86_64|amd64) arch="x64" ;;
  arm64|aarch64) arch="arm64" ;;
  *)
    echo "install.sh: unsupported CPU architecture: $uname_m" >&2
    exit 1
    ;;
esac

case "${os}-${arch}" in
  linux-x64|macos-x64|macos-arm64|windows-x64) ;;
  *)
    echo "install.sh: no prebuilt archive is published for ${os}-${arch}" >&2
    exit 1
    ;;
esac

ASSET="seam-mcp-${os}-${arch}.tar.gz"
if [ "$VERSION" = "latest" ]; then
  BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
  VERSION_NUM="${VERSION#v}"
  BASE_URL="https://github.com/${REPO}/releases/download/v${VERSION_NUM}"
fi

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT HUP INT TERM

download() {
  url="$1"
  dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$dest"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url"
  else
    echo "install.sh: curl or wget is required" >&2
    exit 1
  fi
}

echo "Downloading ${ASSET} from ${BASE_URL} ..."
download "${BASE_URL}/${ASSET}" "${TMP_DIR}/${ASSET}"

# SHA-256 is verified when the release publishes a matching .sha256 file.
if download "${BASE_URL}/${ASSET}.sha256" "${TMP_DIR}/${ASSET}.sha256" 2>/dev/null; then
  EXPECTED="$(awk 'NR == 1 { print $1 }' "${TMP_DIR}/${ASSET}.sha256")"
  if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL="$(sha256sum "${TMP_DIR}/${ASSET}" | awk '{ print $1 }')"
  elif command -v shasum >/dev/null 2>&1; then
    ACTUAL="$(shasum -a 256 "${TMP_DIR}/${ASSET}" | awk '{ print $1 }')"
  else
    echo "install.sh: no sha256 tool found to verify the download" >&2
    exit 1
  fi
  if [ -z "$EXPECTED" ] || [ "$EXPECTED" != "$ACTUAL" ]; then
    echo "install.sh: SHA-256 mismatch for ${ASSET}" >&2
    echo "  expected: ${EXPECTED:-<missing>}" >&2
    echo "  actual:   ${ACTUAL}" >&2
    exit 1
  fi
  echo "SHA-256 verified."
else
  echo "Note: no .sha256 file published for this release; skipping checksum verification." >&2
fi

tar -xzf "${TMP_DIR}/${ASSET}" -C "$TMP_DIR"

ARCHIVE_BIN="seam-mcp-${os}-${arch}"
INSTALLED_BIN="seam-mcp"
if [ "$os" = "windows" ]; then
  ARCHIVE_BIN="${ARCHIVE_BIN}.exe"
  INSTALLED_BIN="${INSTALLED_BIN}.exe"
fi

mkdir -p "$INSTALL_DIR"
cp "${TMP_DIR}/${ARCHIVE_BIN}" "${INSTALL_DIR}/${INSTALLED_BIN}"
chmod +x "${INSTALL_DIR}/${INSTALLED_BIN}"

echo "Installed ${INSTALLED_BIN} to ${INSTALL_DIR}"
"${INSTALL_DIR}/${INSTALLED_BIN}" --version

case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *)
    echo
    echo "Add ${INSTALL_DIR} to your PATH, for example:"
    echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
    ;;
esac
