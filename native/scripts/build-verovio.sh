#!/usr/bin/env bash
# Builds Verovio (the music engraver, crates/score; docs/sheet-music.md) as a
# shared library, libverovio.dylib, with its C API, and copies it with the
# resources it reads at run time (the Bravura and Leipzig SMuFL fonts and
# the text fonts, under the OFL) and its licence into native/vendor/verovio/.
# Verovio is LGPL-3.0, so it stays its own library the app loads at run time
# (THIRD_PARTY_NOTICES.md). One pinned revision (vendor/verovio/VERSION), a
# cached checkout, as build-llama-cpp.sh.
#
#   native/scripts/build-verovio.sh            # aarch64-apple-darwin

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NATIVE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
VENDOR_DIR="${NATIVE_DIR}/vendor/verovio"

REVISION="$(tr -d '[:space:]' < "${VENDOR_DIR}/VERSION")"
SOURCE_DIR="${VEROVIO_SOURCE_DIR:-${HOME}/.cache/notolibra/verovio-${REVISION:0:8}}"
TARGET="${TARGET:-aarch64-apple-darwin}"
JOBS="${CARGO_BUILD_JOBS:-4}"

log() { printf '[verovio] %s\n' "$*"; }
die() { printf '[verovio] error: %s\n' "$*" >&2; exit 1; }

command -v cmake >/dev/null || die "CMake is required (brew install cmake)"
case "${TARGET}" in
  aarch64-apple-darwin) arch="arm64" ;;
  *) die "unsupported target: ${TARGET}" ;;
esac

if [[ ! -d "${SOURCE_DIR}/.git" ]]; then
  mkdir -p "$(dirname "${SOURCE_DIR}")"
  log "cloning Verovio ${REVISION}"
  git clone --filter=blob:none --no-checkout https://github.com/rism-digital/verovio.git "${SOURCE_DIR}"
fi
if [[ "$(git -C "${SOURCE_DIR}" rev-parse HEAD 2>/dev/null || echo none)" != "${REVISION}" ]]; then
  log "checking out Verovio ${REVISION}"
  git -C "${SOURCE_DIR}" fetch --depth=1 origin "${REVISION}"
  git -C "${SOURCE_DIR}" checkout --detach "${REVISION}"
fi
[[ "$(git -C "${SOURCE_DIR}" rev-parse HEAD)" == "${REVISION}" ]] || die "the checkout isn't at ${REVISION}"

build_root="$(mktemp -d)"
trap 'rm -rf "${build_root}"' EXIT

log "building ${REVISION:0:8} for ${TARGET}"
# DARMS and the runtime clock stay off (Verovio's defaults). NO_EDIT_SUPPORT
# doesn't compile at this revision, so the editor code is built too.
cmake -S "${SOURCE_DIR}/cmake" -B "${build_root}" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_OSX_ARCHITECTURES="${arch}" \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=14.0 \
  -DCMAKE_INSTALL_NAME_DIR=@rpath \
  -DBUILD_AS_LIBRARY=ON \
  >/dev/null
cmake --build "${build_root}" --config Release -j "${JOBS}" --target verovio >/dev/null

out="${VENDOR_DIR}/lib/${TARGET}"
rm -rf "${VENDOR_DIR}/include" "${VENDOR_DIR}/data" "${out}"
mkdir -p "${out}" "${VENDOR_DIR}/include" "${VENDOR_DIR}/data"
library="$(find "${build_root}" -name 'libverovio*.dylib' -type f | head -1)"
[[ -n "${library}" ]] || die "the build made no libverovio.dylib"
strip -x -o "${out}/libverovio.dylib" "${library}"
install_name_tool -id @rpath/libverovio.dylib "${out}/libverovio.dylib"
codesign --force --sign - "${out}/libverovio.dylib" 2>/dev/null
chmod 0644 "${out}/libverovio.dylib"
cp "${SOURCE_DIR}/tools/c_wrapper.h" "${VENDOR_DIR}/include/"
# Bravura (every glyph's name comes from it) and Leipzig (the default) are
# the only music fonts Verovio always loads (Resources::InitFonts).
for item in Bravura Bravura.xml Leipzig Leipzig.xml text tuning-glyphnames.json; do
  cp -R "${SOURCE_DIR}/data/${item}" "${VENDOR_DIR}/data/"
done
cp "${SOURCE_DIR}/COPYING.LESSER" "${VENDOR_DIR}/LICENSE"
cp "${SOURCE_DIR}/COPYING" "${VENDOR_DIR}/COPYING"
cp "${SOURCE_DIR}/fonts/README.md" "${VENDOR_DIR}/FONTS.md"
log "done: ${out}/libverovio.dylib ($(du -h "${out}/libverovio.dylib" | cut -f1)), data $(du -sh "${VENDOR_DIR}/data" | cut -f1)"
