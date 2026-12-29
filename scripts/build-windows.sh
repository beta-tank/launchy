#!/usr/bin/env bash
# Build the working tree, including local edits, on x86-64 Linux or WSL2.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
  ''|--tests) ;;
  *) echo "Usage: $0 [--tests]" >&2; exit 2 ;;
esac

if [[ $(uname -sm) != 'Linux x86_64' ]]; then
  echo 'Requires x86-64 Linux (including WSL2).' >&2
  exit 1
fi
if command -v llvm-config >/dev/null; then
  PATH="$(llvm-config --bindir):$PATH"
fi
# Some Debian/Ubuntu clang packages omit the clang-cl driver symlink.
if ! command -v clang-cl >/dev/null && command -v clang >/dev/null; then
  mkdir -p target/llvm-bin
  ln -sf "$(command -v clang)" target/llvm-bin/clang-cl
  PATH="$PWD/target/llvm-bin:$PATH"
fi
for tool in python3 rustup cargo clang-cl lld-link llvm-rc llvm-lib; do
  command -v "$tool" >/dev/null || { echo "Missing $tool; see README.md" >&2; exit 1; }
done
python3 -c 'import tomllib'
target=x86_64-pc-windows-msvc
rustup target add "$target"

check_sdk() {
  for lib in crt/lib/x86_64/vcruntime.lib sdk/lib/um/x86_64/kernel32.lib sdk/lib/ucrt/x86_64/ucrt.lib; do
    [[ -s $1/$lib ]] || { echo "Incomplete Windows SDK: missing $1/$lib" >&2; exit 1; }
  done
}

install_sdk() (
    flock 9
    [[ ! -d $sdk ]] || exit 0
    tmp=$(mktemp -d "$cache/install.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    echo "Installing Microsoft Windows SDK $sdk_version and CRT $crt_version"
    archive=xwin-0.10.0-x86_64-unknown-linux-musl
    curl -fsSL --retry 3 "https://github.com/Jake-Shadle/xwin/releases/download/0.10.0/$archive.tar.gz" -o "$tmp/xwin.tar.gz"
    echo "d870eb4b2f390878af6da1ccd3cf321d22fcb72720984853b4be732ae597fc88  $tmp/xwin.tar.gz" | sha256sum -c -
    tar -xzf "$tmp/xwin.tar.gz" -C "$tmp" "$archive/xwin"
    # Prompt locally. Only CI supplies XWIN_ACCEPT_LICENSE after explicit consent.
    "$tmp/$archive/xwin" --cache-dir "$tmp/cache" --arch x86_64 --http-retry 3 \
      --sdk-version "$sdk_version" --crt-version "$crt_version" \
      splat --output "$tmp/sdk"
    check_sdk "$tmp/sdk"
    mv -T "$tmp/sdk" "$sdk"
)

# xwin's default layout, including case aliases for the case-sensitive host.
sdk=${LAUNCHY_WINDOWS_SDK:-/opt/windows-sdk}
if [[ -z ${LAUNCHY_WINDOWS_SDK:-} && ! -d $sdk ]]; then
  sdk_version=10.0.26100
  crt_version=14.44.17.14
  cache="${XDG_CACHE_HOME:-$HOME/.cache}/launchy"
  sdk="$cache/xwin-0.10.0-x64-$sdk_version-$crt_version"
  mkdir -p "$cache"
  install_sdk 9>"$cache/install.lock"
fi
sdk=$(realpath "$sdk")
if [[ $sdk =~ [[:space:]] ]]; then
  echo 'Set LAUNCHY_WINDOWS_SDK to an xwin directory without spaces.' >&2
  exit 1
fi
check_sdk "$sdk"
echo "Windows SDK root: $sdk"

export CARGO_TARGET_DIR="$PWD/target"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=lld-link
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-Lnative=$sdk/crt/lib/x86_64 -Lnative=$sdk/sdk/lib/um/x86_64 -Lnative=$sdk/sdk/lib/ucrt/x86_64"
export CC_x86_64_pc_windows_msvc=clang-cl CXX_x86_64_pc_windows_msvc=clang-cl
export AR_x86_64_pc_windows_msvc=llvm-lib
export CFLAGS_x86_64_pc_windows_msvc="--target=$target -Wno-unused-command-line-argument /vctoolsdir $sdk/crt /winsdkdir $sdk/sdk"
export CXXFLAGS_x86_64_pc_windows_msvc="$CFLAGS_x86_64_pc_windows_msvc"
export GPUI_SHADERS_DIR="$PWD/scripts/gpui-shaders"

if [[ ${1:-} == --tests ]]; then
  cargo clippy --locked --workspace --target "$target" --all-targets -- -D warnings
  python3 -B scripts/windows_tests.py build
else
  cargo build --locked --release --target "$target" -p launchy-cli -p launchy-ui
  python3 -B scripts/package.py
fi
