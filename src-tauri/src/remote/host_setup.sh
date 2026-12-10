# Sent over the already authenticated SSH connection, not installed on the host.
# Keep stdout limited to the setup result. Never consume credentials from stdin.
LC_ALL=C
export LC_ALL
unset TMUX TMUX_TMPDIR

check_version() {
    tool=$1
    want_major=$2
    want_minor=$3
    shift 3
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf missing
        return
    fi
    if ! version=$("$tool" "$@" 2>/dev/null); then
        printf unavailable
        return
    fi
    # The only unquoted expansion comes from these bounded decimal captures.
    set -- $(printf '%s\n' "$version" | sed -n '1s/^[^0-9]*\([0-9]\{1,3\}\)\.\([0-9]\{1,3\}\).*/\1 \2/p')
    if [ "$#" -ne 2 ]; then
        printf unavailable
    elif [ "$1" -gt "$want_major" ] || { [ "$1" -eq "$want_major" ] && [ "$2" -ge "$want_minor" ]; }; then
        printf ready
    else
        printf outdated
    fi
}

inspect_tools() {
    git_state=$(check_version git 2 25 --version)
    python_state=$(check_version python3 3 9 --version)
    tmux_state=$(check_version tmux 3 3 -V)
}

check_tmux_socket() (
    if ! scratch=$(mktemp -d /tmp/lynx-setup.XXXXXXXX 2>/dev/null); then
        return 1
    fi
    cleanup() {
        tmux -S "$scratch/s" -N kill-server >/dev/null 2>&1 || :
        # Do not follow or recursively remove anything on the host.
        rm -f "$scratch/s" >/dev/null 2>&1 || :
        rmdir "$scratch" >/dev/null 2>&1 || :
    }
    trap cleanup EXIT
    SHELL=/bin/sh TERM=xterm-256color tmux -S "$scratch/s" -f /dev/null \
        new-session -d -s lynx-check 'exec sleep 15' </dev/null >/dev/null 2>&1 &&
        tmux -S "$scratch/s" -N has-session -t '=lynx-check' </dev/null >/dev/null 2>&1
)

# Detect the native manager from os-release and expected system paths. Never
# source this file, search a user-controlled PATH as root, or use an arbitrary
# installed manager from another family. Immutable images need their own path.
manager=none
pkg_tool=
if [ -r /etc/os-release ] && [ ! -e /run/ostree-booted ]; then
    distro=$(sed -n 's/^ID=//p' /etc/os-release | tr -d '"')
    family=$(sed -n 's/^ID_LIKE=//p' /etc/os-release | tr -d '"')
    case " $distro $family " in
        *" alpine "*)
            for binary in /sbin/apk /usr/sbin/apk; do
                if [ -x "$binary" ]; then manager=apk; pkg_tool=$binary; break; fi
            done ;;
        *" arch "*|*" manjaro "*|*" endeavouros "*)
            if [ -x /usr/bin/pacman ]; then manager=pacman; pkg_tool=/usr/bin/pacman; fi ;;
        *" opensuse "*|*" opensuse-leap "*|*" opensuse-tumbleweed "*|*" suse "*|*" sles "*)
            if [ -x /usr/bin/zypper ]; then manager=zypper; pkg_tool=/usr/bin/zypper; fi ;;
        *" debian "*|*" ubuntu "*)
            if [ -x /usr/bin/apt-get ]; then manager=apt; pkg_tool=/usr/bin/apt-get; fi ;;
        *" fedora "*|*" rhel "*|*" centos "*|*" rocky "*|*" almalinux "*|*" amzn "*|*" ol "*)
            if [ -x /usr/bin/dnf ]; then manager=dnf; pkg_tool=/usr/bin/dnf
            elif [ -x /usr/bin/dnf5 ]; then manager=dnf; pkg_tool=/usr/bin/dnf5
            elif [ -x /usr/bin/yum ]; then manager=yum; pkg_tool=/usr/bin/yum
            fi ;;
    esac
fi

privilege=manual
if [ "$manager" != none ]; then
    if [ "$(id -u)" = 0 ]; then
        privilege=root
    elif [ -x /usr/bin/sudo ]; then
        if /usr/bin/sudo -n /usr/bin/true </dev/null >/dev/null 2>&1; then
            privilege=sudo
        else
            privilege=sudo_prompt
        fi
    fi
fi

as_admin() {
    case $privilege in
        root) "$@" ;;
        sudo|sudo_prompt)
            # Interactive mode owns a dedicated SSH PTY. Sudo reads /dev/tty,
            # never renderer-provided credentials or echoed package input.
            if [ "$mode" = install_interactive ]; then
                /usr/bin/sudo -- "$@"
            else
                /usr/bin/sudo -n -- "$@"
            fi
            ;;
        *) return 1 ;;
    esac
}

install_packages() {
    # All package tokens were derived from a fixed allowlist. In particular,
    # never sync Arch indexes alone or upgrade the entire machine for onboarding.
    case $manager in
        apt)
            as_admin /usr/bin/env DEBIAN_FRONTEND=noninteractive "$pkg_tool" \
                -o Acquire::Retries=1 -o Acquire::http::Timeout=20 -o Acquire::https::Timeout=20 \
                -o APT::Update::Error-Mode=any update &&
            as_admin /usr/bin/env DEBIAN_FRONTEND=noninteractive "$pkg_tool" \
                -o DPkg::Lock::Timeout=15 -o Acquire::Retries=1 -o Acquire::http::Timeout=20 \
                -o Acquire::https::Timeout=20 --no-install-recommends -y install "$@"
            ;;
        dnf|yum) as_admin "$pkg_tool" -y install "$@" ;;
        pacman) as_admin "$pkg_tool" -S --needed --noconfirm "$@" ;;
        zypper) as_admin "$pkg_tool" --non-interactive install --no-recommends "$@" ;;
        apk) as_admin "$pkg_tool" update && as_admin "$pkg_tool" add --no-progress "$@" ;;
        *) return 1 ;;
    esac
}

inspect_tools
result=checked
mode=$1
case $mode in
    install|install_interactive)
        shift
        # A newly missing tool was not approved, and an already ready tool is
        # never reinstalled. Keep package-manager-specific aliases local.
        packages=
        for name do
            case $name in
                git) current=$git_state ;;
                python3) current=$python_state ;;
                tmux) current=$tmux_state ;;
                *) exit 2 ;;
            esac
            case $current in
                missing|outdated)
                    if [ "$manager" = pacman ] && [ "$name" = python3 ]; then name=python; fi
                    packages="$packages $name" ;;
            esac
        done
        if [ -n "$packages" ]; then
            if [ "$privilege" = manual ] || { [ "$privilege" = sudo_prompt ] && [ "$mode" = install ]; }; then
                result=manual_required
            else
                if [ "$mode" = install_interactive ]; then
                    printf 'Preparing the host with %s. If sudo asks, type the host account password.\n' "$manager"
                    # Keep sudo's PTY prompt/diagnostics visible, not in the report.
                    install_packages $packages </dev/null || result=install_failed
                else
                    install_packages $packages </dev/null >/dev/null 2>&1 || result=install_failed
                fi
                [ "$result" = install_failed ] || result=installed
                inspect_tools
            fi
        fi ;;
    check) ;;
    *) exit 2 ;;
esac

if [ "$tmux_state" = ready ] && ! check_tmux_socket; then
    tmux_state=unavailable
fi
if [ "$mode" = install_interactive ]; then
    case $result in install_failed|manual_required) exit 1 ;; *) exit 0 ;; esac
fi
printf '\nLYNX_HOST_SETUP_V2 %s %s %s %s %s %s\n' \
    "$git_state" "$python_state" "$tmux_state" "$manager" "$privilege" "$result"
