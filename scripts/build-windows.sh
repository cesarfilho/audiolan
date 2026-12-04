#!/usr/bin/env bash
set -euo pipefail

project_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_triple="x86_64-pc-windows-msvc"
cache_root="${XWIN_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/cargo-xwin}"
toolchain_file="$cache_root/cmake/clang-cl/$target_triple-toolchain.cmake"
opus_build="$project_root/target/windows-opus"
opus_install="$opus_build/install"

for tool in cargo rustup cmake ninja clang-cl lld-link llvm-rc; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf 'Ferramenta ausente: %s\n' "$tool" >&2
        exit 1
    fi
done

rustup target add "$target_triple"
cargo xwin cache xwin
cargo fetch --manifest-path "$project_root/Cargo.toml"

opus_source="$(find "${CARGO_HOME:-$HOME/.cargo}/registry/src" -type f -path '*/audiopus_sys-*/opus/CMakeLists.txt' -print -quit | sed 's#/CMakeLists.txt$##')"
if [[ -z "$opus_source" ]]; then
    printf 'Não encontrei a fonte vendorizada do Opus no cache do Cargo.\n' >&2
    exit 1
fi
if [[ ! -f "$toolchain_file" ]]; then
    printf 'Toolchain do cargo-xwin não encontrado: %s\n' "$toolchain_file" >&2
    exit 1
fi

cmake -S "$opus_source" -B "$opus_build/build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$toolchain_file" \
    -DCMAKE_INSTALL_PREFIX="$opus_install" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DOPUS_DISABLE_INTRINSICS=ON \
    -DOPUS_BUILD_SHARED_LIBRARY=OFF \
    -DOPUS_BUILD_TESTING=OFF \
    -DOPUS_BUILD_PROGRAMS=OFF
cmake --build "$opus_build/build" --target install --config Release --parallel

# audiopus_sys does not track LIBOPUS_LIB_DIR for build-script invalidation.
cargo clean --manifest-path "$project_root/Cargo.toml" -p audiopus_sys --target "$target_triple"
(
    cd "$project_root"
    CMAKE_POLICY_VERSION_MINIMUM=3.5 \
        LIBOPUS_LIB_DIR="$opus_install" \
        cargo xwin build --release --workspace --target "$target_triple"
)

printf '\nExecutável gerado:\n  %s\n' \
    "$project_root/target/$target_triple/release/audiolan.exe"
