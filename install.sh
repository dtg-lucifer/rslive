#!/usr/bin/env sh
set -eu

REPO="${RSLIVE_REPO:-${YT_CHAT_TUI_REPO:-dtg-lucifer/yt-rschat}}"
ASSET_NAME="rslive"
BIN_NAME="rslive"
DEFAULT_INSTALL_DIR="/usr/bin"
INSTALL_DIR="${INSTALL_DIR:-$DEFAULT_INSTALL_DIR}"
VERSION="${RSLIVE_VERSION:-${YT_CHAT_TUI_VERSION:-latest}}"
FORCE_TARBALL=0

usage() {
  cat <<EOF
Install ${BIN_NAME} from GitHub Releases (Linux only).

Automatically detects your architecture (x86_64 / aarch64) and distribution:
  - On Debian/Ubuntu-based systems (with default /usr/bin target), installs the .deb package.
  - On other Linux distributions (or custom --dir / INSTALL_DIR), installs the .tar.gz binary as '${BIN_NAME}'.

Usage:
  install.sh [--version <tag>] [--dir <install_dir>] [--tarball]

Options:
  -v, --version <tag>   Release tag to install (e.g. v1.1.0). Defaults to latest.
  -d, --dir <dir>       Target directory in PATH. Defaults to /usr/bin.
  -t, --tarball         Force .tar.gz binary install instead of .deb on Debian-based systems.
  -h, --help            Show this help message.

Environment variables:
  RSLIVE_VERSION        Same as --version (legacy alias: YT_CHAT_TUI_VERSION)
  INSTALL_DIR           Same as --dir
  RSLIVE_REPO           GitHub repository (default: ${REPO})
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    -v|--version)
      [ "$#" -ge 2 ] || { echo "Error: $1 requires an argument" >&2; exit 1; }
      VERSION="$2"
      shift 2
      ;;
    -d|--dir)
      [ "$#" -ge 2 ] || { echo "Error: $1 requires an argument" >&2; exit 1; }
      INSTALL_DIR="$2"
      shift 2
      ;;
    -t|--tarball)
      FORCE_TARBALL=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

for cmd in curl tar install uname mktemp; do
  if ! command -v "${cmd}" >/dev/null 2>&1; then
    echo "Error: required command '${cmd}' not found." >&2
    exit 1
  fi
done

OS="$(uname -s)"
if [ "${OS}" != "Linux" ]; then
  echo "Error: prebuilt binaries are currently only available for Linux (detected: ${OS})." >&2
  echo "You can still build from source with: cargo install --git https://github.com/${REPO}.git" >&2
  exit 1
fi

RAW_ARCH="$(uname -m)"
case "${RAW_ARCH}" in
  x86_64|amd64)
    ARCH="x86_64"
    DEB_ARCH="amd64"
    ;;
  aarch64|arm64)
    ARCH="aarch64"
    DEB_ARCH="arm64"
    ;;
  *)
    echo "Error: unsupported Linux architecture '${RAW_ARCH}' (supported: x86_64, aarch64)." >&2
    exit 1
    ;;
esac

is_debian_based() {
  command -v dpkg >/dev/null 2>&1 || return 1
  if [ -f /etc/debian_version ]; then
    return 0
  fi
  if [ -r /etc/os-release ] && grep -Eq '^(ID|ID_LIKE)=.*(debian|ubuntu)' /etc/os-release; then
    return 0
  fi
  return 1
}

if [ "${VERSION}" = "latest" ]; then
  EFFECTIVE_URL="$(curl -fsSL -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest")"
  case "${EFFECTIVE_URL}" in
    */releases/tag/*)
      TAG="${EFFECTIVE_URL##*/}"
      ;;
    *)
      echo "Error: no published releases found at https://github.com/${REPO}/releases." >&2
      exit 1
      ;;
  esac
else
  case "${VERSION}" in
    v*) TAG="${VERSION}" ;;
    *)  TAG="v${VERSION}" ;;
  esac
fi

REL_VERSION="${TAG#v}"
BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
CHECKSUM_URL="${BASE_URL}/SHA256SUMS.txt"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT INT TERM

HAS_CHECKSUMS=0
if command -v sha256sum >/dev/null 2>&1; then
  if curl -fsSL "${CHECKSUM_URL}" -o "${TMP_DIR}/SHA256SUMS.txt" 2>/dev/null; then
    HAS_CHECKSUMS=1
  fi
fi

verify_checksum() {
  file_name="$1"
  if [ "${HAS_CHECKSUMS}" -eq 1 ]; then
    expected_line="$(grep -E "[ *]${file_name}\$" "${TMP_DIR}/SHA256SUMS.txt" || true)"
    if [ -n "${expected_line}" ]; then
      echo "Verifying SHA-256 checksum for ${file_name}..."
      (cd "${TMP_DIR}" && printf '%s\n' "${expected_line}" | sha256sum -c - >/dev/null)
    fi
  fi
}

install_tarball() {
  archive="${ASSET_NAME}-${TAG}-linux-${ARCH}.tar.gz"
  archive_url="${BASE_URL}/${archive}"

  echo "Downloading ${ASSET_NAME} ${TAG} (linux-${ARCH})..."
  curl -fL --progress-bar "${archive_url}" -o "${TMP_DIR}/${archive}"
  verify_checksum "${archive}"

  tar -xzf "${TMP_DIR}/${archive}" -C "${TMP_DIR}"
  if [ -f "${TMP_DIR}/${BIN_NAME}" ]; then
    src_bin="${TMP_DIR}/${BIN_NAME}"
  elif [ -f "${TMP_DIR}/${ASSET_NAME}" ]; then
    src_bin="${TMP_DIR}/${ASSET_NAME}"
  elif [ -f "${TMP_DIR}/yt-chat-tui" ]; then
    src_bin="${TMP_DIR}/yt-chat-tui"
  else
    echo "Error: expected binary '${BIN_NAME}' not found in archive." >&2
    exit 1
  fi

  if [ -d "${INSTALL_DIR}" ] && [ -w "${INSTALL_DIR}" ]; then
    install -m 0755 "${src_bin}" "${INSTALL_DIR}/${BIN_NAME}"
  elif [ "$(id -u)" -eq 0 ]; then
    install -d -m 0755 "${INSTALL_DIR}"
    install -m 0755 "${src_bin}" "${INSTALL_DIR}/${BIN_NAME}"
  elif command -v sudo >/dev/null 2>&1; then
    echo "Installing to ${INSTALL_DIR}/${BIN_NAME} (requires sudo)..."
    sudo install -d -m 0755 "${INSTALL_DIR}"
    sudo install -m 0755 "${src_bin}" "${INSTALL_DIR}/${BIN_NAME}"
  else
    echo "Error: cannot write to '${INSTALL_DIR}' and 'sudo' is not available." >&2
    echo "Re-run as root or specify a user-writable directory: INSTALL_DIR=\"\$HOME/.local/bin\"" >&2
    exit 1
  fi
}

install_deb() {
  deb_pkg="${ASSET_NAME}_${REL_VERSION}_${DEB_ARCH}.deb"
  deb_url="${BASE_URL}/${deb_pkg}"

  echo "Detected Debian-based Linux (${DEB_ARCH}); downloading ${deb_pkg}..."
  if ! curl -fL --progress-bar "${deb_url}" -o "${TMP_DIR}/${deb_pkg}"; then
    echo "Debian package not found for ${TAG}; falling back to binary tarball..."
    install_tarball
    return
  fi
  verify_checksum "${deb_pkg}"

  if [ "$(id -u)" -eq 0 ]; then
    dpkg -i "${TMP_DIR}/${deb_pkg}"
  elif command -v sudo >/dev/null 2>&1; then
    echo "Installing ${deb_pkg} via dpkg (requires sudo)..."
    sudo dpkg -i "${TMP_DIR}/${deb_pkg}"
  else
    echo "Error: installing .deb packages requires root or 'sudo'." >&2
    echo "Alternatively, install the binary tarball without root: INSTALL_DIR=\"\$HOME/.local/bin\"" >&2
    exit 1
  fi
}

if [ "${FORCE_TARBALL}" -eq 0 ] && [ "${INSTALL_DIR}" = "${DEFAULT_INSTALL_DIR}" ] && is_debian_based; then
  install_deb
else
  install_tarball
fi

echo "Installed ${ASSET_NAME} ${TAG} as ${INSTALL_DIR}/${BIN_NAME}"
if command -v "${BIN_NAME}" >/dev/null 2>&1; then
  "${BIN_NAME}" --version
elif [ -x "${INSTALL_DIR}/${BIN_NAME}" ]; then
  "${INSTALL_DIR}/${BIN_NAME}" --version
  echo "Note: ensure '${INSTALL_DIR}' is in your PATH."
else
  echo "Note: ensure '${INSTALL_DIR}' is in your PATH."
fi
