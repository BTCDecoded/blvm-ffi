#!/usr/bin/env bash
# Run the C harness under Valgrind. Host Valgrind on this Arch runner needs
# glibc debuginfo for ld.so memcmp; if that is missing, use an Arch container
# with matching glibc-debug rather than dropping the leak check.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HARNESS="$ROOT/tests/c_harness/build/test_blvm_ffi"
VALGRIND_ARGS=(
  --leak-check=full
  --show-leak-kinds=all
  --errors-for-leak-kinds=definite,indirect
  --error-exitcode=1
)

if [[ ! -x "$HARNESS" ]]; then
  echo "missing harness binary: $HARNESS" >&2
  exit 1
fi

host_valgrind_starts() {
  command -v valgrind >/dev/null 2>&1 || return 1
  # /bin/true still loads ld.so; a missing memcmp redirect fails before main.
  valgrind --error-exitcode=99 /bin/true >/dev/null 2>&1
}

if host_valgrind_starts; then
  exec valgrind "${VALGRIND_ARGS[@]}" "$HARNESS"
fi

if ! command -v docker >/dev/null 2>&1; then
  echo "Valgrind cannot start on this host (glibc debuginfo missing) and docker is unavailable" >&2
  exit 1
fi

echo "Host Valgrind cannot redirect ld.so memcmp; running Valgrind in an Arch container with glibc-debug"
exec docker run --rm \
  -v "$ROOT:/work" \
  -w /work \
  archlinux:latest \
  bash -lc '
    set -euo pipefail
    printf "%s\n" "Server = https://geo.mirror.pkgbuild.com/\$repo/os/\$arch" > /etc/pacman.d/mirrorlist
    pacman -Syu --noconfirm >/tmp/pacman-valgrind.log
    cat >> /etc/pacman.conf <<EOF
[core-debug]
Include = /etc/pacman.d/mirrorlist
EOF
    pacman -Sy --noconfirm valgrind glibc-debug >>/tmp/pacman-valgrind.log
    valgrind --leak-check=full --show-leak-kinds=all --errors-for-leak-kinds=definite,indirect --error-exitcode=1 \
      ./tests/c_harness/build/test_blvm_ffi
  '
