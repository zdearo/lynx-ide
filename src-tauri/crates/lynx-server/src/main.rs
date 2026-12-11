fn main() -> std::process::ExitCode {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [version] if version == "--version" => println!("lynx-server {}", lynx_server::RELEASE),
        #[cfg(target_os = "linux")]
        [stdio] if stdio == "--stdio" => {
            if let Err(error) = lynx_server::stdio::serve(std::io::stdin().lock()) {
                eprintln!("{error}");
                return std::process::ExitCode::FAILURE;
            }
        }
        #[cfg(target_os = "linux")]
        [flag, dir] if flag == "--pty-daemon" => {
            let options = lynx_pty_daemon::server::Options {
                idle: std::time::Duration::from_secs(60),
                prepare: prepare_terminal,
                version: lynx_server::RELEASE,
            };
            if let Err(error) = lynx_pty_daemon::server::serve(std::path::Path::new(dir), &options)
                && !matches!(error, lynx_pty_daemon::server::DaemonError::AlreadyRunning)
            {
                eprintln!("{error}");
                return std::process::ExitCode::FAILURE;
            }
        }
        _ => {
            eprintln!("usage: lynx-server --version | --stdio | --pty-daemon <dir> (Linux)");
            return std::process::ExitCode::FAILURE;
        }
    }
    std::process::ExitCode::SUCCESS
}

/// The daemon runs the host account's own processes as-is; there is no app environment to clean.
#[cfg(target_os = "linux")]
fn prepare_terminal(_command: &mut portable_pty::CommandBuilder) {}
