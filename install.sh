#!/bin/sh
# Install the prebuilt NOMO Rust terminal client (nomo-tui).
# Verifies SHA-256 before installing. Never uses sudo or edits shell profiles.

set -eu

# Placeholder: embed the official minisign public key only after David approves it.
official_minisign_key=


die() {
  printf 'nomo install: error: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Install the prebuilt NOMO Rust terminal client (nomo-tui).

Usage: sh install.sh [--version latest|vX.Y.Z] [--install-dir DIR] [--libc auto|gnu|musl]
                     [--minisign-public-key KEY]

  NOMO_VERSION           latest (default), or a pinned version such as 1.0.1
  NOMO_INSTALL_DIR       destination directory (default: $HOME/.local/bin)
  NOMO_LIBC              Linux C library: auto (default), gnu or musl.
                         auto uses GNU, or musl when glibc is absent.
  NOMO_RELEASE_BASE_URL  optional HTTPS or file:// mirror using the GitHub
                         Releases layout (latest/download/ and download/vX.Y.Z/)

  NOMO_MINISIGN_PUBLIC_KEY
                         trusted minisign public key, or a path to its file.
                         No official release key has been published yet.

The archive is verified against SHA256SUMS before installation.
If a public key is provided and minisign is installed, SHA256SUMS is also
verified against SHA256SUMS.minisig. Optionally verify a downloaded archive
with: gh attestation verify ARCHIVE --repo Dawe583/nomo
EOF
}

cleanup() {
  if [ -n "$tmp" ]; then rm -rf "$tmp"; fi
  if [ -n "$staged" ]; then rm -f "$staged"; fi
}

download() {
  case "$1" in
    https://*) protocol=https ;;
    file://*) protocol="file" ;;
    *) die "unsupported download URL: $1" ;;
  esac
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 --proto "=https,file" --proto-redir "=https" -o "$2" "$1" ||
      die "could not download $1"
  elif command -v wget >/dev/null 2>&1 && [ "$protocol" = https ]; then
    wget -q --https-only -O "$2" "$1" || die "could not download $1"
  else
    die "curl is required (wget is supported for HTTPS downloads)"
  fi
}

valid_version() {
  printf '%s\n' "$1" | LC_ALL=C grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'
}

detect_linux_libc() {
  libc="$libc_choice"
  [ "$libc" = auto ] || return 0

  ldd_info=
  if command -v ldd >/dev/null 2>&1; then
    ldd_info=$(LC_ALL=C ldd --version 2>&1 || true)
  fi
  case "$ldd_info" in
    *musl*|*Musl*)
      libc=musl
      return 0
      ;;
    *GNU*|*GLIBC*|*glibc*)
      libc=gnu
      return 0
      ;;
  esac

  if command -v getconf >/dev/null 2>&1; then
    case "$(getconf GNU_LIBC_VERSION 2>/dev/null || true)" in
      glibc*)
        libc=gnu
        return 0
        ;;
    esac
  fi

  case "$arch" in
    x86_64) loaders="/lib64/ld-linux-x86-64.so.2 /lib/x86_64-linux-gnu/ld-linux-x86-64.so.2 /lib/ld-linux-x86-64.so.2" ;;
    aarch64) loaders="/lib/ld-linux-aarch64.so.1 /lib64/ld-linux-aarch64.so.1 /lib/aarch64-linux-gnu/ld-linux-aarch64.so.1" ;;
  esac
  for loader in $loaders; do
    if [ -e "$loader" ]; then
      libc=gnu
      return 0
    fi
  done
  libc=musl
}

detect_target() {
  case "$libc_choice" in
    auto | gnu | musl) ;;
    *) die "invalid NOMO_LIBC: $libc_choice (expected auto, gnu or musl)" ;;
  esac
  os=$(uname -s)
  arch=$(uname -m)
  if [ "$os" = Darwin ] && [ "$arch" = x86_64 ]; then
    if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
      arch=arm64
    fi
  fi
  case "$arch" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) die "unsupported architecture: $arch" ;;
  esac
  case "$os" in
    Darwin) target="$arch-apple-darwin" ;;
    Linux)
      detect_linux_libc
      target="$arch-unknown-linux-$libc"
      ;;
    MINGW* | MSYS* | CYGWIN* | Windows_NT)
      die "on Windows, use install.ps1" ;;
    *) die "unsupported operating system: $os" ;;
  esac
}

main() {
  version=${NOMO_VERSION:-latest}
  install_dir=${NOMO_INSTALL_DIR:-}
  libc_choice=${NOMO_LIBC:-auto}
  minisign_key=${NOMO_MINISIGN_PUBLIC_KEY:-$official_minisign_key}

  while [ "$#" -gt 0 ]; do
    case "$1" in
      --version | --install-dir | --libc | --minisign-public-key)
        [ "$#" -ge 2 ] && [ -n "$2" ] || die "$1 requires a value"
        case "$1" in
          --version) version=$2 ;;
          --install-dir) install_dir=$2 ;;
          --libc) libc_choice=$2 ;;
          --minisign-public-key) minisign_key=$2 ;;
        esac
        shift 2
        ;;
      -h | --help)
        usage
        return 0
        ;;
      *) die "unknown argument: $1 (try --help)" ;;
    esac
  done

  if [ -z "$install_dir" ]; then
    [ -n "${HOME:-}" ] || die "HOME is not set; set NOMO_INSTALL_DIR"
    install_dir="$HOME/.local/bin"
  fi
  case "$install_dir" in
    /*) ;;
    *) install_dir="$(pwd)/$install_dir" ;;
  esac

  detect_target
  base=${NOMO_RELEASE_BASE_URL:-https://github.com/Dawe583/nomo/releases}
  while [ "${base%/}" != "$base" ]; do base=${base%/}; done
  case "$base" in
    https://* | file://*) ;;
    *) die "NOMO_RELEASE_BASE_URL must use https:// or file://" ;;
  esac

  if [ "$version" = latest ]; then
    sums_url="$base/latest/download/SHA256SUMS"
  else
    version=${version#v}
    valid_version "$version" || die "invalid version: $version"
    sums_url="$base/download/v$version/SHA256SUMS"
  fi

  tmp=$(mktemp -d "${TMPDIR:-/tmp}/nomo-install.XXXXXXXX") || die "cannot create temporary directory"
  download "$sums_url" "$tmp/SHA256SUMS.original"
  cp "$tmp/SHA256SUMS.original" "$tmp/SHA256SUMS"

  # Normalize a separate copy for parsing; verify signatures on original bytes.
  tr -d '\r' <"$tmp/SHA256SUMS.original" >"$tmp/SHA256SUMS"

  # Resolve latest from the checksum manifest, then fetch that exact version.
  if [ "$version" = latest ]; then
    versions=$(awk -v target="$target" '
      NF == 2 {
        name = $2
        sub(/^\*/, "", name)
        suffix = "-" target ".tar.gz"
        if (substr(name, 1, 5) == "nomo-" && length(name) > 5 + length(suffix) &&
            substr(name, length(name) - length(suffix) + 1) == suffix) {
          v = substr(name, 6, length(name) - 5 - length(suffix))
          if (!(v in seen)) { seen[v] = 1; print v }
        }
      }' "$tmp/SHA256SUMS")
    [ -n "$versions" ] || die "SHA256SUMS contains no archive for $target"
    case "$versions" in
      *"
"*) die "SHA256SUMS contains multiple versions for $target" ;;
    esac
    version=$versions
    valid_version "$version" || die "invalid version in SHA256SUMS: $version"
  fi

  signature_status="minisign signature not verified"
  if [ -n "$minisign_key" ] && command -v minisign >/dev/null 2>&1; then
    download "$base/download/v$version/SHA256SUMS.minisig" "$tmp/SHA256SUMS.minisig"
    if [ -f "$minisign_key" ]; then
      minisign -V -Q -p "$minisign_key" -x "$tmp/SHA256SUMS.minisig" -m "$tmp/SHA256SUMS.original" ||
        die "minisign signature verification failed for SHA256SUMS; nothing was installed"
    else
      minisign -V -Q -P "$minisign_key" -x "$tmp/SHA256SUMS.minisig" -m "$tmp/SHA256SUMS.original" ||
        die "minisign signature verification failed for SHA256SUMS; nothing was installed"
    fi
    signature_status="minisign signature verified"
  elif [ -n "$minisign_key" ]; then
    printf 'nomo install: warning: minisign is not installed; skipping signature verification.\n' >&2
  else
    printf 'nomo install: notice: no minisign public key provided; checking SHA-256 only.\n' >&2
  fi

  asset="nomo-$version-$target.tar.gz"
  expected=$(awk -v wanted="$asset" '
    {
      name = $2
      sub(/^\*/, "", name)
      if (name == wanted) {
        if (NF != 2 || length($1) != 64 || $1 ~ /[^0-9a-fA-F]/) bad = 1
        count++
        hash = tolower($1)
      }
    }
    END {
      if (bad || count != 1) exit 1
      print hash
    }' "$tmp/SHA256SUMS") || die "missing, duplicate or invalid checksum for $asset"

  download "$base/download/v$version/$asset" "$tmp/$asset"
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum <"$tmp/$asset" | awk '{print $1}')
  elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 <"$tmp/$asset" | awk '{print $1}')
  else
    die "sha256sum or shasum is required"
  fi
  [ "$actual" = "$expected" ] || die "SHA-256 mismatch for $asset; nothing was installed"

  tar -tzf "$tmp/$asset" >"$tmp/list" || die "cannot read $asset"

  # Accept nomo-tui at the archive root or in a directory named after the archive.
  count=0
  index=0
  selected=0
  while IFS= read -r line || [ -n "$line" ]; do
    index=$((index + 1))
    line=${line#./}
    case "$line" in
      nomo-tui | "nomo-$version-$target/nomo-tui")
        selected=$index
        count=$((count + 1))
        ;;
    esac
  done <"$tmp/list"
  [ "$count" -eq 1 ] || die "$asset must contain exactly one nomo-tui binary"

  # Match by entry number so the check does not depend on verbose tar columns.
  tar -tvzf "$tmp/$asset" >"$tmp/verbose" || die "cannot read $asset"
  kind=$(sed -n "$selected"p "$tmp/verbose" | cut -c1)
  [ "$kind" = - ] || die "nomo-tui in $asset is not a regular file"

  original=$(sed -n "$selected"p "$tmp/list")
  # Stream only the selected member; never extract other archive paths.
  tar -xOzf "$tmp/$asset" "$original" >"$tmp/nomo-tui" || die "cannot extract nomo-tui"
  [ -s "$tmp/nomo-tui" ] || die "nomo-tui in $asset is empty"

  mkdir -p "$install_dir" || die "cannot create $install_dir"
  dest="$install_dir/nomo-tui"
  if [ -d "$dest" ]; then die "$dest is a directory"; fi
  staged=$(mktemp "$install_dir/.nomo-tui.XXXXXXXX") || die "cannot write to $install_dir"
  cp "$tmp/nomo-tui" "$staged"
  chmod 755 "$staged"
  mv -f "$staged" "$dest"
  staged=

  printf 'Installed nomo-tui %s to %s (SHA-256 verified; %s)\n' "$version" "$dest" "$signature_status"
  printf 'Optional: download %s and run: gh attestation verify %s --repo Dawe583/nomo\n' "$asset" "$asset"
  case ":$PATH:" in
    *":$install_dir:"*) ;;
    *) printf 'Add %s to your PATH to run nomo-tui.\n' "$install_dir" ;;
  esac
  printf 'nomo-tui is the terminal frontend for the NOMO Node.js CLI.\n'
  printf 'Set NOMO_TUI_RS_BIN=%s and run: nomo tui\n' "$dest"
}

tmp=
staged=
trap cleanup 0
trap 'exit 1' 1 2 15
main "$@"
