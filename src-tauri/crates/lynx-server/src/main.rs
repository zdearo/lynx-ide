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
        _ => {
            eprintln!("usage: lynx-server --version | --stdio (Linux)");
            return std::process::ExitCode::FAILURE;
        }
    }
    std::process::ExitCode::SUCCESS
}
