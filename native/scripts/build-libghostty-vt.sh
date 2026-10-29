#!/usr/bin/env bash
# Builds Ghostty's libghostty-vt (the Terminal applet's emulator) as a static
# library and copies it, with its headers and licence, into
# native/vendor/libghostty-vt/, so the app's build needs no Zig. Modelled on
# T3 Code's apps/web/scripts/build-libghostty-wasm.sh: one pinned revision
# (vendor/libghostty-vt/VERSION), a cached checkout, the revision recorded in
# the library's build info.
#
#   native/scripts/build-libghostty-vt.sh            # aarch64-apple-darwin
#
# The pin is upstream Ghostty 15ff186f (August 26, 2026), the base of T3 Code's
# iOS fork; T3's web/Android pin 9f62873b needs Zig 0.15.2, whose linker can't
# link on macOS 26.5. 15ff186f builds with Zig 0.16.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NATIVE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
VENDOR_DIR="${NATIVE_DIR}/vendor/libghostty-vt"

GHOSTTY_REVISION="$(tr -d '[:space:]' < "${VENDOR_DIR}/VERSION")"
GHOSTTY_SOURCE_DIR="${GHOSTTY_SOURCE_DIR:-${HOME}/.cache/notolibra/ghostty-${GHOSTTY_REVISION:0:8}}"
GHOSTTY_ZIG_VERSION="${GHOSTTY_ZIG_VERSION:-0.16.0}"
GHOSTTY_ZIG="${GHOSTTY_ZIG:-$(command -v zig || true)}"
TARGET="${TARGET:-aarch64-apple-darwin}"

log() {
  printf '[libghostty-vt] %s\n' "$*"
}

die() {
  printf '[libghostty-vt] error: %s\n' "$*" >&2
  exit 1
}

[[ -n "${GHOSTTY_ZIG}" && -x "${GHOSTTY_ZIG}" ]] || die "Zig ${GHOSTTY_ZIG_VERSION} is required (brew install zig, or set GHOSTTY_ZIG)"
actual_zig="$("${GHOSTTY_ZIG}" version)"
[[ "${actual_zig}" == "${GHOSTTY_ZIG_VERSION}" ]] || die "Ghostty ${GHOSTTY_REVISION:0:8} builds with Zig ${GHOSTTY_ZIG_VERSION}; ${GHOSTTY_ZIG} is ${actual_zig}"

case "${TARGET}" in
  aarch64-apple-darwin) zig_target="aarch64-macos" ;;
  x86_64-apple-darwin) zig_target="x86_64-macos" ;;
  *) die "unsupported target: ${TARGET}" ;;
esac

if [[ ! -d "${GHOSTTY_SOURCE_DIR}/.git" ]]; then
  mkdir -p "$(dirname "${GHOSTTY_SOURCE_DIR}")"
  log "cloning Ghostty ${GHOSTTY_REVISION}"
  git clone --filter=blob:none --no-checkout https://github.com/ghostty-org/ghostty.git "${GHOSTTY_SOURCE_DIR}"
fi
# A cached checkout may be on an earlier pin; converge on this one.
if [[ "$(git -C "${GHOSTTY_SOURCE_DIR}" rev-parse HEAD 2>/dev/null || echo none)" != "${GHOSTTY_REVISION}" ]]; then
  log "checking out Ghostty ${GHOSTTY_REVISION}"
  git -C "${GHOSTTY_SOURCE_DIR}" fetch --depth=1 origin "${GHOSTTY_REVISION}"
  git -C "${GHOSTTY_SOURCE_DIR}" checkout --detach "${GHOSTTY_REVISION}"
fi
[[ "$(git -C "${GHOSTTY_SOURCE_DIR}" rev-parse HEAD)" == "${GHOSTTY_REVISION}" ]] || die "the checkout isn't at ${GHOSTTY_REVISION}"

build_root="$(mktemp -d)"
trap 'rm -rf "${build_root}"' EXIT

log "building ${GHOSTTY_REVISION:0:8} for ${zig_target}"
(
  cd "${GHOSTTY_SOURCE_DIR}"
  # The revision rides along as semver build metadata, so the library
  # reports its own provenance (ghostty_build_info).
  "${GHOSTTY_ZIG}" build \
    -Demit-lib-vt \
    -Dtarget="${zig_target}" \
    -Doptimize=ReleaseFast \
    -Dstrip=true \
    -Demit-xcframework=false \
    -Dlib-version-string="0.1.0-dev+${GHOSTTY_REVISION}" \
    -p "${build_root}"
)

rm -rf "${VENDOR_DIR}/include" "${VENDOR_DIR}/lib/${TARGET}"
mkdir -p "${VENDOR_DIR}/lib/${TARGET}"
cp -R "${build_root}/include" "${VENDOR_DIR}/include"
# -Dstrip leaves a static archive's debug info; strip -S takes it (10.8 MB
# to 2.6 MB) and keeps every symbol the app links.
strip -S -o "${VENDOR_DIR}/lib/${TARGET}/libghostty-vt.a" "${build_root}/lib/libghostty-vt.a"
cp "${GHOSTTY_SOURCE_DIR}/LICENSE" "${VENDOR_DIR}/LICENSE"
chmod 0644 "${VENDOR_DIR}/lib/${TARGET}/libghostty-vt.a"
log "wrote ${VENDOR_DIR}/lib/${TARGET}/libghostty-vt.a ($(du -h "${VENDOR_DIR}/lib/${TARGET}/libghostty-vt.a" | cut -f1))"
