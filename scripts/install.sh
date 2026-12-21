#!/bin/sh
# Install the latest stable Capsule release. Set CAPSULE_VERSION=vX.Y.Z to pin it.
# The subshell keeps the caller's environment intact and requires a complete script.
(
set -eu
umask 077
fail() { printf 'Capsule: %s\n' "$*" >&2; exit 1; }
hash_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    digest=$(sha256sum < "$1") || return 1
  else
    digest=$(shasum -a 256 < "$1") || return 1
  fi
  printf '%s\n' "${digest%% *}"
}
entry() {
  awk -v file="$2" '$2 == file { count++; value = $1 } END { if (count != 1) exit 1; print value }' "$1"
}
fetch() {
  curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 --connect-timeout 15 --max-time 300 "$@"
}

case "$(uname -s)" in
  Linux) platform=linux ;;
  Darwin) platform=macos ;;
  *) fail 'Expected Linux or macOS.' ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=x86_64 ;;
  arm64|aarch64) arch=aarch64 ;;
  *) fail 'Expected an x86_64 or ARM64 processor.' ;;
esac
for tool in tar awk grep mktemp; do
  command -v "$tool" >/dev/null 2>&1 || fail "Please install $tool first."
done
command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1 || fail 'Please install sha256sum or shasum.'

local_dir=
if [ "$#" -gt 0 ]; then
  [ "$#" -eq 2 ] && [ "$1" = --from-dir ] && [ -d "$2" ] || fail 'Usage: install.sh [--from-dir DIRECTORY]'
  local_dir=$(cd "$2" && pwd)
fi
base=https://github.com/whydoyouseegit/Capsule/releases
version=${CAPSULE_VERSION:-}
if [ -z "$local_dir" ]; then
  command -v curl >/dev/null 2>&1 || fail 'Please install curl first.'
  if [ -z "$version" ]; then
    url=$(fetch -o /dev/null -w '%{url_effective}' "$base/latest")
    version=${url#"$base/tag/"}
  fi
fi
printf '%s\n' "$version" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' || fail 'Expected a stable GitHub tag. Set CAPSULE_VERSION=vX.Y.Z to pin one.'
case "$version" in *[!0-9.v]*) fail 'Invalid release tag.' ;; esac

bin=${CAPSULE_INSTALL_DIR:-"$HOME/.local/bin"}
case "$bin" in /*) ;; *) fail 'CAPSULE_INSTALL_DIR must be an absolute path.' ;; esac
mkdir -p "$bin"
manifest=.capsule-install.sha256
for name in cap capsule "$manifest"; do
  file="$bin/$name"
  [ ! -L "$file" ] || fail "Refusing to overwrite a symbolic link at $file."
  if [ -e "$file" ]; then
    [ -f "$file" ] && [ -f "$bin/$manifest" ] || fail "File conflict at $file. Choose a different CAPSULE_INSTALL_DIR."
    if [ "$name" != "$manifest" ]; then
      known=$(entry "$bin/$manifest" "$name") || fail "Unmanaged file at $file."
      actual=$(hash_file "$file")
      [ "$known" = "$actual" ] || fail "File changed since installation: $file. Back it up first."
    fi
  fi
done

tmp=$(mktemp -d "$bin/.capsule-XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' INT TERM HUP
archive="capsule-$platform-$arch.tar.gz"
printf 'Downloading Capsule %s (%s, %s)...\n' "$version" "$platform" "$arch"
for file in SHA256SUMS "$archive"; do
  if [ -n "$local_dir" ]; then
    cp "$local_dir/$file" "$tmp/$file"
  else
    fetch -o "$tmp/$file" "$base/download/$version/$file"
  fi
done
expected=$(entry "$tmp/SHA256SUMS" "$archive") || fail "No unique checksum for $archive."
actual=$(hash_file "$tmp/$archive")
[ "$expected" = "$actual" ] || fail 'SHA-256 mismatch. No binaries installed.'

for name in cap capsule; do
  tar -xOzf "$tmp/$archive" "$name" > "$tmp/$name"
  chmod 755 "$tmp/$name"
  reported=$("$tmp/$name" --version)
  [ "${reported##* }" = "${version#v}" ] || fail "Wrong version for $name."
  digest=$(hash_file "$tmp/$name")
  printf '%s  %s\n' "$digest" "$name" >> "$tmp/$manifest"
done
for name in cap capsule "$manifest"; do
  mv -f "$tmp/$name" "$bin/$name"
done
printf 'Installed Capsule %s in %s\n' "$version" "$bin"
if [ "$(command -v cap || true)" != "$bin/cap" ]; then
  printf 'To use this copy of cap in the current shell, run:\n'
  if [ "$bin" = "$HOME/.local/bin" ]; then
    printf '%s\n' '  export PATH="$HOME/.local/bin:$PATH"'
  else
    printf '  export PATH="%s:$PATH"\n' "$bin"
  fi
fi
printf 'Run cap to open Capsule or cap doctor to check Docker.\n'
)
