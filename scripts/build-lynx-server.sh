#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$root/src-tauri/target}"
if [[ "$target_dir" != /* ]]; then
    target_dir="$PWD/$target_dir"
fi
cd "$root"
export CARGO_TARGET_DIR="$target_dir"

if [[ $# == 0 ]]; then
    set -- x86_64-unknown-linux-musl aarch64-unknown-linux-musl
fi
for target in "$@"; do
    case "$target" in
        x86_64-unknown-linux-musl|aarch64-unknown-linux-musl) ;;
        *) printf 'Unsupported Lynx Server target: %s\n' "$target" >&2; exit 2 ;;
    esac
    rustup target add "$target"
    # SQLite is C. Without a named cross compiler, musl-gcc builds for this machine's own architecture.
    arch="${target%%-*}"
    cc="CC_${target//-/_}"
    if [[ -z "${!cc:-}" && "$(uname -m)" == "$arch" ]] &&
        ! command -v "$arch-linux-musl-gcc" >/dev/null && command -v musl-gcc >/dev/null; then
        export "$cc=musl-gcc"
    fi
    cargo build --manifest-path src-tauri/Cargo.toml --locked --release -p lynx-server --target "$target" \
        --config "target.$target.linker=\"rust-lld\""
    file "$target_dir/$target/release/lynx-server" | grep -Eq 'statically linked|static-pie linked'
    install -m 755 "$target_dir/$target/release/lynx-server" "src-tauri/remote-server-assets/$target"
done
