fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().collect();
    use lynx_core::agents::hook_relay;
    #[cfg(not(target_os = "linux"))]
    use lynx_core::agents::tool_cli;
    #[cfg(target_os = "linux")]
    let cli = lynx_server::bot_tools::run_if_requested;
    #[cfg(not(target_os = "linux"))]
    let cli = tool_cli::run_if_requested;
    if let Some(code) = hook_relay::run_if_requested(&args).or_else(|| cli(&args)) {
        return std::process::ExitCode::from(code as u8);
    }
    match &args[1..] {
        [version] if version == "--version" => println!("lynx-server {}", lynx_server::RELEASE),
        #[cfg(target_os = "linux")]
        [stdio, host @ ..] if stdio == "--stdio" && (host.len() <= 1 || lane_is_bulk(host)) => {
            lynx_server::terminal_daemon::adopt_login_path();
            if let Err(error) = lynx_server::stdio::serve(
                std::io::stdin().lock(),
                host.first().map(String::as_str),
                lane_is_bulk(host),
            ) {
                eprintln!("{error}");
                return std::process::ExitCode::FAILURE;
            }
        }
        #[cfg(target_os = "linux")]
        [flag, dir] if flag == "--bot-daemon" => {
            if let Err(error) = lynx_server::bot_daemon::serve(std::path::Path::new(dir)) {
                eprintln!("{error}");
                return std::process::ExitCode::FAILURE;
            }
        }
        #[cfg(target_os = "linux")]
        [flag, dir] if flag == "--browser-daemon" => {
            if let Err(error) = lynx_server::browser_daemon::serve(std::path::Path::new(dir)) {
                eprintln!("{error}");
                return std::process::ExitCode::FAILURE;
            }
        }
        #[cfg(target_os = "linux")]
        [flag, dir] if flag == "--pty-daemon" => {
            let options = lynx_pty_daemon::server::Options {
                idle: std::time::Duration::from_secs(60),
                prepare: prepare_terminal,
                version: lynx_server::terminal_daemon::DAEMON_VERSION,
            };
            if let Err(error) = lynx_pty_daemon::server::serve(std::path::Path::new(dir), &options)
                && !matches!(error, lynx_pty_daemon::server::DaemonError::AlreadyRunning)
            {
                eprintln!("{error}");
                return std::process::ExitCode::FAILURE;
            }
        }
        _ => {
            eprintln!(
                "usage: lynx-server --version | --stdio [host-id [bulk]] | --cli <tool> | --pty-daemon <dir> (Linux)"
            );
            return std::process::ExitCode::FAILURE;
        }
    }
    std::process::ExitCode::SUCCESS
}

/// The second connection of a host, for transfers that must not delay typing.
#[cfg(target_os = "linux")]
fn lane_is_bulk(arguments: &[String]) -> bool {
    matches!(arguments, [_, lane] if lane == "bulk")
}

/// The daemon runs the host account's own processes as-is; there is no app environment to clean.
#[cfg(target_os = "linux")]
fn prepare_terminal(_command: &mut portable_pty::CommandBuilder) {}
