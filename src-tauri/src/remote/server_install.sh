set -eu
umask 077

case "$1" in
    home)
        case "${HOME:-}" in
            /*) dir="$HOME/.lynx-server/$2" ;;
            *) exit 20 ;;
        esac ;;
    runtime)
        case "${XDG_RUNTIME_DIR:-}" in
            /*) dir="$XDG_RUNTIME_DIR/lynx-server/$2" ;;
            *) exit 20 ;;
        esac ;;
    configured) dir="$4/$2" ;;
    *) exit 20 ;;
esac

case "$dir" in /*) ;; *) exit 20 ;; esac
mkdir -p -- "$dir" || exit 20
dir="$(cd -- "$dir" && pwd -P)" || exit 20
[ "$(stat -c %u:%a -- "$dir")" = "$(id -u):700" ] || exit 20
target="$dir/lynx-server"
expected="$3"
release="$6"
# The directory is keyed by release and digest, so concurrent installers can publish identical bytes.
verify() {
    [ ! -L "$1" ] && [ -f "$1" ] &&
        [ "$(sha256sum -- "$1" | cut -d ' ' -f 1)" = "$expected" ]
}
executable() {
    [ "$("$target" --version)" = "lynx-server $release" ]
}
if [ "$5" = probe ]; then
    if ! verify "$target"; then exit 21; fi
else
    temp="$(mktemp "$dir/.upload.XXXXXXXX")" || exit 20
    trap 'rm -f -- "$temp"' EXIT HUP INT TERM
    cat > "$temp" || exit 20
    verify "$temp" || exit 22
    chmod 700 -- "$temp" && mv -fT -- "$temp" "$target" || exit 20
fi
executable || exit 20
printf '%s\n' "$target"
