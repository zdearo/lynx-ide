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
# The server embeds SQLite, so it needs a C compiler for musl: `CC_<target>` when set, else zig.
zig="${ZIG:-zig}"
tools="$(mktemp -d)"
trap 'rm -rf "$tools"' EXIT

# One daemon serves every chat of a host: a panic ends its thread, not all of them.
export CARGO_PROFILE_RELEASE_PANIC=unwind

for target in "$@"; do
    case "$target" in
        x86_64-unknown-linux-musl|aarch64-unknown-linux-musl) ;;
        *) printf 'Unsupported Lynx Server target: %s\n' "$target" >&2; exit 2 ;;
    esac
    rustup target add "$target"
    cc="CC_${target//-/_}"
    if [[ -z "${!cc:-}" ]]; then
        command -v "$zig" >/dev/null || { printf 'Install zig (or set ZIG, or %s) to build %s.\n' "$cc" "$target" >&2; exit 1; }
        # cc-rs names the target in Rust's spelling, which zig does not take.
        cat > "$tools/$target-cc" <<EOF
#!/usr/bin/env bash
args=()
for arg in "\$@"; do [[ "\$arg" == --target=* ]] || args+=("\$arg"); done
exec "$zig" cc -target ${target/-unknown/} "\${args[@]}"
EOF
        printf '#!/bin/sh\nexec "%s" ar "$@"\n' "$zig" > "$tools/ar"
        chmod +x "$tools/$target-cc" "$tools/ar"
        export "$cc=$tools/$target-cc" "AR_${target//-/_}=$tools/ar"
    fi
    cargo build --manifest-path src-tauri/Cargo.toml --locked --release -p lynx-server --target "$target" \
        --config "target.$target.linker=\"rust-lld\""
    file "$target_dir/$target/release/lynx-server" | grep -Eq 'statically linked|static-pie linked'
    install -m 755 "$target_dir/$target/release/lynx-server" "src-tauri/remote-server-assets/$target"
done
