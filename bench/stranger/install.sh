#!/usr/bin/env bash
# First-contact test (#85): install rbqn the way the README tells a stranger to, run the README's own
# three examples, and diff what they print against what the README shows.
#
#   install.sh crate                 README's `cargo install rbqn` in a clean Linux container (docker)
#   install.sh crate --local         same container, but the crate comes from this checkout
#   install.sh binary TAG            the release binary for this machine, from GitHub releases
#   install.sh binary FILE           the same checks on a binary already on disk
#   install.sh check BIN             only the examples, on BIN
#
# EXPECT_VERSION=0.1.0 also requires that version from `rbqn --version`.
# On Linux, `binary` starts from an image without libffi and checks the README's list of dynamic
# dependencies there. Nothing outside a container or a temporary directory is written.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
readme=$root/README.md
RUST_IMAGE=${RUST_IMAGE:-rust:1-slim-trixie}   # cargo and a linker, no libffi
BARE_IMAGE=${BARE_IMAGE:-debian:trixie-slim}   # no Rust, no libffi
RELEASES=https://github.com/4esv/RBQN/releases/download

die() { echo "FAIL: $*" >&2; exit 1; }

# block N: the Nth fenced block of the README (1 = install command, 2 = the examples).
block() { awk -v n="$1" '/^```/ { f = !f; if (f) k++; next } f && k == n' "$readme"; }

# check BIN: an input line is exactly three spaces of prompt, then code; its output is everything
# up to the next input line. Rebuild the transcript from BIN and diff it with the README's.
check() {
  local bin=$1 want got n=0 line
  want=$(mktemp) got=$(mktemp)
  block 2 > "$want"
  while IFS= read -r line; do
    n=$((n + 1))
    printf '%s\n' "$line"
    "$bin" -p "${line#   }" < /dev/null
  done < <(grep -E '^ {3}[^ ]' "$want") > "$got"
  n=$(grep -cE '^ {3}[^ ]' "$want" || true)
  [ "$n" -eq 3 ] || die "expected 3 examples in the README's second block, found $n"
  diff -u "$want" "$got" || die "README examples print something else (- README, + rbqn)"
  "$bin" --version
  if [ -n "${EXPECT_VERSION:-}" ]; then
    [ "$("$bin" --version | head -1)" = "rbqn $EXPECT_VERSION" ] || die "expected version $EXPECT_VERSION"
  fi
  echo "ok: $n README examples match"
}

# Runs inside RUST_IMAGE. $1 is the install command.
in_rust_image() {
  local t0=$SECONDS
  # Building links libffi, so the README asks for its development package on Linux.
  if ! echo 'int main(void) { return 0; }' | cc -xc - -lffi -o /dev/null 2> /dev/null; then
    echo "no libffi to link on this image: apt install libffi-dev"
    apt-get update -qq && apt-get install -qq -y libffi-dev > /dev/null
  fi
  echo "\$ $1"
  (cd /tmp && sh -ec "$1")
  check "$(command -v rbqn)"
  echo "install to first result: $((SECONDS - t0)) s"
}

# Runs inside BARE_IMAGE. The binary must need exactly what the README lists, and nothing but
# libffi8 may have to be installed for it to start.
in_bare_image() {
  local bin=$1 listed needed
  listed=$(grep -oE 'on Linux lists `[^`]+`' "$readme" | grep -oE '[a-z_]+\.so\.[0-9]+' | sort)
  needed=$(ldd "$bin" | grep -oE '^[[:space:]]*lib[a-z_]+\.so\.[0-9]+' | tr -d '[:blank:]' | sort)
  diff <(echo "$listed") <(echo "$needed") || die "dynamic dependencies differ (< README, > ldd)"
  echo "ok: dynamic dependencies are the README's:" $needed
  # Without libffi the loader has to name it and nothing else.
  if ldd "$bin" | grep 'not found' | grep -v 'libffi\.so'; then die "missing more than libffi on $(. /etc/os-release; echo "$PRETTY_NAME")"; fi
  apt-get update -qq && apt-get install -qq -y libffi8 > /dev/null
  check "$bin"
}

target() {
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) echo aarch64-apple-darwin ;;
    Darwin-x86_64) echo x86_64-apple-darwin ;;
    Linux-x86_64) echo x86_64-unknown-linux-gnu ;;
    MINGW*-x86_64 | MSYS*-x86_64) echo x86_64-pc-windows-msvc.exe ;;
    *) die "no release binary for $(uname -sm)" ;;
  esac
}

# The checkout is mounted read-only at its own path in the container.
contained() {
  local image=$1; shift
  docker run --rm -e EXPECT_VERSION -v "$root:$root:ro" ${mounts[@]+"${mounts[@]}"} "$image" bash "$here/install.sh" "$@"
}

mounts=()
case "${1:-}" in
  crate)
    cmd=$(block 1)
    [ "$cmd" = "cargo install rbqn" ] || die "the README's first block is not the install command: $cmd"
    if [ "${2:-}" = --local ]; then
      # The mount is read-only and cargo writes Cargo.lock, so build a copy.
      cmd="mkdir src && cp -r $root/Cargo.toml $root/crates src && cargo install --path src/crates/rbqn"
    fi
    contained "$RUST_IMAGE" in-rust-image "$cmd" ;;
  binary)
    [ $# -eq 2 ] || die "usage: install.sh binary TAG|FILE"
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    t=$(target)
    case "$t" in *.exe) bin=$tmp/rbqn.exe ;; *) bin=$tmp/rbqn ;; esac
    if [ -f "$2" ]; then cp "$2" "$bin"; else curl -fsSL --retry 3 -o "$bin" "$RELEASES/$2/rbqn-$t"; fi
    chmod +x "$bin"
    if [ "$(uname -s)" = Linux ]; then
      mounts=(-v "$tmp:/opt/rbqn:ro")
      contained "$BARE_IMAGE" in-bare-image /opt/rbqn/rbqn
    else
      check "$bin"
    fi ;;
  check) [ $# -eq 2 ] || die "usage: install.sh check BIN"; check "$2" ;;
  in-rust-image) in_rust_image "$2" ;;
  in-bare-image) in_bare_image "$2" ;;
  *) sed -n '2,14s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
