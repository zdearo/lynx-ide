"""Run the production POSIX setup helper with disposable package-manager doubles."""

from pathlib import Path
import os
import subprocess
import tempfile

SOURCE = Path(__file__).resolve().parents[2] / "src-tauri/src/remote/host_setup.sh"
HEADER = "LYNX_HOST_SETUP_V2"


def write_tool(path, body):
    path.write_text("#!/bin/sh\nset -eu\n" + body, encoding="utf-8")
    path.chmod(0o700)


def run_test(directory):
    root = Path(directory)
    tools = root / "bin"
    tools.mkdir()
    release = root / "os-release"
    release.write_text('ID="debian"\n', encoding="utf-8")
    # Only the tests redirect fixed system paths. The shipped script always
    # invokes the host's real absolute package manager and privilege helper.
    script = (
        SOURCE.read_text(encoding="utf-8")
        .replace("/usr/bin/apt-get", str(tools / "apt-get"))
        .replace("/usr/bin/sudo", str(tools / "sudo"))
        .replace("/usr/bin/dnf5", str(tools / "dnf5"))
        .replace("/usr/bin/dnf", str(tools / "dnf"))
        .replace("/usr/bin/yum", str(tools / "yum"))
        .replace("/usr/bin/pacman", str(tools / "pacman"))
        .replace("/usr/bin/zypper", str(tools / "zypper"))
        .replace("/sbin/apk /usr/sbin/apk", str(tools / "apk"))
        .replace("/run/ostree-booted", str(root / "ostree-booted"))
        .replace("/etc/os-release", str(release))
        .replace("/tmp/lynx-setup.", str(root / "lynx-setup."))
    )
    for name in ["sed", "tr", "mktemp", "rm", "rmdir", "touch"]:
        (tools / name).symlink_to("/usr/bin/" + name)
    write_tool(tools / "id", 'printf "%s\\n" "$TEST_UID"')
    sudo_script = '''
case "$1" in
    -n) test "$TEST_SUDO" = yes || exit 1; shift ;;
    --) printf 'interactive sudo\\n' >> "$TEST_DIR/sudo.log" ;;
    *) exit 1 ;;
esac
if [ "$1" = -- ]; then shift; fi
exec "$@"
'''
    write_tool(tools / "python3", '''
if [ -f "$TEST_DIR/python_installed" ]; then
    printf 'Python 3.12.1\\n'
else
    printf 'Python %s\\n' "$TEST_PYTHON"
fi
''')
    write_tool(tools / "git", '''
if [ -f "$TEST_DIR/git_installed" ]; then
    printf 'git version 2.50.0\\n'
else
    printf 'git version %s\\n' "$TEST_GIT"
fi
''')
    tmux_script = '''
if [ "$1" = "-V" ]; then
    printf 'tmux 3.5a\\n'
else
    test "$1" = "-S"
    case " $* " in
        *" new-session "*) test "$TEST_SOCKET" = working && touch "$2" ;;
        *" has-session "*) test -f "$2" ;;
        *" kill-server "*) rm -f "$2" ;;
        *) exit 1 ;;
    esac
fi
'''
    write_tool(tools / "tmux-payload", tmux_script)
    manager_script = '''
printf '%s %s\\n' "${0##*/}" "$*" >> "$TEST_DIR/packages.log"
test "$TEST_APT" != fail || exit 1
case " $* " in
    *" install "*|*" -S "*|*" add "*)
        case " $* " in *" git "*) touch "$TEST_DIR/git_installed" ;; esac
        case " $* " in *" python "*|*" python3 "*) touch "$TEST_DIR/python_installed" ;; esac
        case " $* " in *" tmux "*) /bin/cp "$TEST_DIR/bin/tmux-payload" "$TEST_DIR/bin/tmux" ;; esac
        ;;
esac
'''
    for executable in ("apt-get", "dnf", "dnf5", "yum", "pacman", "zypper", "apk"):
        write_tool(tools / executable, manager_script)

    settings = {
        "PATH": str(tools),
        "TEST_DIR": str(root),
        "TEST_UID": "1000",
        "TEST_SUDO": "no",
        "TEST_PYTHON": "3.9.0",
        "TEST_GIT": "2.45.0",
        "TEST_APT": "ok",
        "TEST_SOCKET": "working",
    }

    def call(*args, **overrides):
        result = subprocess.run(
            ["/bin/sh", "-s", "--", *args],
            input=script,
            encoding="utf-8",
            env={**settings, **overrides},
            capture_output=True,
            check=True,
            timeout=10,
        )
        output = result.stdout.strip()
        assert output.startswith(HEADER), output
        assert not list(root.glob("lynx-setup.*")), "private tmux socket was not cleaned up"
        return output.removeprefix(HEADER + " ")

    log = root / "packages.log"
    assert call("check") == "ready ready missing apt manual checked"
    assert call("install", "tmux") == "ready ready missing apt manual manual_required"
    assert not log.exists(), "a read-only check or non-admin install ran apt"
    write_tool(tools / "sudo", sudo_script)
    assert call("check") == "ready ready missing apt sudo_prompt checked"
    assert call("install", "tmux") == "ready ready missing apt sudo_prompt manual_required"
    assert not log.exists(), "a non-interactive command tried to prompt for sudo"

    assert (
        call("install", "tmux", TEST_UID="0", TEST_APT="fail")
        == "ready ready missing apt root install_failed"
    )
    assert len(log.read_text().splitlines()) == 1
    log.unlink()

    assert (
        call("install", "tmux", "python3", TEST_SUDO="yes", TEST_GIT="2.24.0")
        == "outdated ready ready apt sudo installed"
    )
    apt_actions = log.read_text().splitlines()
    assert len(apt_actions) == 2
    assert apt_actions[1].endswith("install tmux"), apt_actions
    assert (
        call("install", "tmux", TEST_SUDO="yes")
        == "ready ready ready apt sudo checked"
    ), "an already ready host should not run apt again"
    assert log.read_text().splitlines() == apt_actions
    assert (
        call("check", TEST_PYTHON="3.8.9", TEST_SOCKET="broken")
        == "ready outdated unavailable apt sudo_prompt checked"
    ), "major/minor and actual socket tests gate readiness"
    # Test unknown tokens without invoking apt or installing any packages.
    refused = subprocess.run(
        ["/bin/sh", "-s", "--", "install", "not-a-package"],
        input=script,
        encoding="utf-8",
        env={**settings, "TEST_UID": "0"},
        capture_output=True,
        timeout=10,
    )
    assert refused.returncode == 2
    assert log.read_text().splitlines() == apt_actions

    # The explicitly selected sudo PTY path can prompt, while the ordinary
    # install command cannot. The double records the flag, not any password.
    (tools / "tmux").unlink()
    interactive = subprocess.run(
        ["/bin/sh", "-s", "--", "install_interactive", "tmux"],
        input=script,
        encoding="utf-8",
        env=settings,
        capture_output=True,
        check=True,
        timeout=10,
    )
    assert "Preparing the host with apt" in interactive.stdout
    assert (root / "sudo.log").read_text().splitlines() == ["interactive sudo"] * 2
    assert call("check") == "ready ready ready apt sudo_prompt checked"

    for dist, manager, expected in [
        ("fedora", "dnf", "dnf -y install python3 tmux"),
        ("centos", "yum", "yum -y install python3 tmux"),
        ("omarchy", "pacman", "pacman -S --needed --noconfirm python tmux"),
        ("opensuse-tumbleweed", "zypper", "zypper --non-interactive install --no-recommends python3 tmux"),
        ("alpine", "apk", "apk add --no-progress python3 tmux"),
    ]:
        if manager == "yum":
            (tools / "dnf").unlink()
            (tools / "dnf5").unlink()
        release.write_text(f'ID="{dist}"\n' + ('ID_LIKE="arch"\n' if dist == "omarchy" else ""), encoding="utf-8")
        log.unlink()
        (tools / "tmux").unlink()
        (root / "python_installed").unlink(missing_ok=True)
        assert (
            call("install", "python3", "tmux", TEST_UID="0", TEST_PYTHON="3.8.9")
            == f"ready ready ready {manager} root installed"
        )
        assert log.read_text().splitlines()[-1] == expected
        if manager == "pacman":
            assert log.read_text().splitlines() == [expected], "never sync or upgrade Arch"

    release.write_text("ID=void\n", encoding="utf-8")
    assert call("check") == "ready ready ready none manual checked"
    release.write_text("ID=arch\n", encoding="utf-8")
    (root / "ostree-booted").touch()
    assert call("check") == "ready ready ready none manual checked"


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="lynx-host-setup-") as directory:
        run_test(directory)
    print("Remote host setup: read-only, permissions, package allowlist, minimum versions, socket, retry and idempotence passed.")
