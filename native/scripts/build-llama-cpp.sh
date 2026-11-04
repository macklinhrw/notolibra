#!/usr/bin/env bash
# Builds llama.cpp (the vault's embedding model runtime, crates/embed) as
# static libraries and copies them, with llama.h and ggml's headers and the
# licence, into native/vendor/llama-cpp/, so the app's build needs no CMake.
# Built as build-libghostty-vt.sh builds Ghostty: one pinned revision
# (vendor/llama-cpp/VERSION), a cached checkout.
#
#   native/scripts/build-llama-cpp.sh            # aarch64-apple-darwin
#
# Metal is on with its shader library embedded in the archive (no
# default.metallib to ship); BLAS, OpenMP, curl and the tools are off.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NATIVE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
VENDOR_DIR="${NATIVE_DIR}/vendor/llama-cpp"

REVISION="$(tr -d '[:space:]' < "${VENDOR_DIR}/VERSION")"
SOURCE_DIR="${LLAMA_SOURCE_DIR:-${HOME}/.cache/notolibra/llama.cpp-${REVISION:0:8}}"
TARGET="${TARGET:-aarch64-apple-darwin}"
JOBS="${CARGO_BUILD_JOBS:-4}"

log() { printf '[llama.cpp] %s\n' "$*"; }
die() { printf '[llama.cpp] error: %s\n' "$*" >&2; exit 1; }

command -v cmake >/dev/null || die "CMake is required (brew install cmake)"
case "${TARGET}" in
  aarch64-apple-darwin) arch="arm64" ;;
  *) die "unsupported target: ${TARGET}" ;;
esac

if [[ ! -d "${SOURCE_DIR}/.git" ]]; then
  mkdir -p "$(dirname "${SOURCE_DIR}")"
  log "cloning llama.cpp ${REVISION}"
  git clone --filter=blob:none --no-checkout https://github.com/ggml-org/llama.cpp.git "${SOURCE_DIR}"
fi
if [[ "$(git -C "${SOURCE_DIR}" rev-parse HEAD 2>/dev/null || echo none)" != "${REVISION}" ]]; then
  log "checking out llama.cpp ${REVISION}"
  git -C "${SOURCE_DIR}" fetch --depth=1 origin "${REVISION}"
  git -C "${SOURCE_DIR}" checkout --detach "${REVISION}"
fi
[[ "$(git -C "${SOURCE_DIR}" rev-parse HEAD)" == "${REVISION}" ]] || die "the checkout isn't at ${REVISION}"

build_root="$(mktemp -d)"
trap 'rm -rf "${build_root}"' EXIT

log "building ${REVISION:0:8} for ${TARGET}"
cmake -S "${SOURCE_DIR}" -B "${build_root}" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_OSX_ARCHITECTURES="${arch}" \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=14.0 \
  -DBUILD_SHARED_LIBS=OFF \
  -DGGML_METAL=ON \
  -DGGML_METAL_EMBED_LIBRARY=ON \
  -DGGML_BLAS=OFF \
  -DGGML_OPENMP=OFF \
  -DGGML_NATIVE=OFF \
  -DLLAMA_CURL=OFF \
  -DLLAMA_OPENSSL=OFF \
  -DLLAMA_BUILD_COMMON=OFF \
  -DLLAMA_BUILD_TESTS=OFF \
  -DLLAMA_BUILD_TOOLS=OFF \
  -DLLAMA_BUILD_EXAMPLES=OFF \
  -DLLAMA_BUILD_SERVER=OFF \
  >/dev/null
cmake --build "${build_root}" --config Release -j "${JOBS}" --target llama >/dev/null

out="${VENDOR_DIR}/lib/${TARGET}"
rm -rf "${VENDOR_DIR}/include" "${out}"
mkdir -p "${out}" "${VENDOR_DIR}/include"
# Every static archive the llama target produced (llama, ggml, ggml-base,
# ggml-cpu, ggml-metal), with debug info stripped.
find "${build_root}" -name 'lib*.a' | while read -r archive; do
  strip -S -o "${out}/$(basename "${archive}")" "${archive}"
  chmod 0644 "${out}/$(basename "${archive}")"
done
cp "${SOURCE_DIR}/include/llama.h" "${VENDOR_DIR}/include/"
cp "${SOURCE_DIR}"/ggml/include/*.h "${VENDOR_DIR}/include/"
cp "${SOURCE_DIR}/LICENSE" "${VENDOR_DIR}/LICENSE"
log "wrote $(ls "${out}" | tr '\n' ' ')($(du -sh "${out}" | cut -f1))"
