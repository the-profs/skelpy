#!/bin/sh
# Installs the skelpy command for this system from a release of github.com/the-profs/skelpy, checked against the sums
# the release publishes:
#
#   curl -fsSL https://raw.githubusercontent.com/the-profs/skelpy/main/install.sh | sh
#
# SKELPY_VERSION names a release, 0.6.0, rather than the latest; SKELPY_INSTALL the folder the command goes into,
# rather than ~/.local/bin. It runs on Linux and macOS, with curl or wget, and sha256sum or shasum.
set -eu

repo="https://github.com/the-profs/skelpy/releases"
say() { printf 'skelpy: %s\n' "$*" >&2; }
fail() {
  say "$*"
  exit 1
}

case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=darwin ;;
  *) fail "no command is released for $(uname -s): on Windows, run install.ps1" ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) fail "no command is released for $(uname -m)" ;;
esac
# A Mac with Apple's chips that runs this shell under Rosetta still gets the command of its own chip.
if [ "$os" = darwin ] && [ "$arch" = x64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
  arch=arm64
fi
# The command for Linux is built against glibc 2.28: a system with musl, as Alpine, or an older glibc cannot run it.
if [ "$os" = linux ]; then
  if { ldd --version 2>&1 || true; } | grep -qi musl; then
    fail "the command for Linux needs glibc 2.28 or later, and this system has musl: use a distribution with glibc"
  fi
  glibc="$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{ print $2 }')"
  if [ -n "$glibc" ]; then
    major="${glibc%%.*}"
    minor="${glibc#*.}"
    minor="${minor%%.*}"
    if [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 28 ]; }; then
      fail "the command for Linux needs glibc 2.28 or later, and this system has $glibc"
    fi
  fi
fi
name="skelpy-$os-$arch"

if [ -n "${SKELPY_VERSION:-}" ]; then
  base="$repo/download/v${SKELPY_VERSION#v}"
else
  base="$repo/latest/download"
fi
into="${SKELPY_INSTALL:-$HOME/.local/bin}"

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$2" "$1"
  else
    fail "curl or wget is needed to download the command"
  fi
}

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM
say "downloading $name from $base"
fetch "$base/$name" "$work/$name" || fail "$base/$name could not be downloaded"
fetch "$base/SHA256SUMS" "$work/SHA256SUMS" || fail "$base/SHA256SUMS could not be downloaded"

# The command is the one the release built, or nothing is installed.
expected="$(awk -v name="$name" '$2 == name { print $1 }' "$work/SHA256SUMS")"
[ -n "$expected" ] || fail "the release lists no sum for $name"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$work/$name" | awk '{ print $1 }')"
elif command -v shasum >/dev/null 2>&1; then
  actual="$(shasum -a 256 "$work/$name" | awk '{ print $1 }')"
else
  fail "sha256sum or shasum is needed to check the command"
fi
[ "$actual" = "$expected" ] || fail "$name is not the file the release built: its sum is $actual, and the release says $expected"

mkdir -p "$into"
chmod +x "$work/$name"
mv "$work/$name" "$into/skelpy"
say "$("$into/skelpy" --version) is in $into"
case ":$PATH:" in
  *":$into:"*) ;;
  *) say "$into is not on your PATH: add it, export PATH=\"$into:\$PATH\", in your shell's profile" ;;
esac
