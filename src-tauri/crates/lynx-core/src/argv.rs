//! What a literal command line may be.

const MAX_ARGS: usize = 40;
const MAX_ARG: usize = 4096;

pub fn validate_argv(argv: &[String]) -> Result<(), String> {
    let program = argv.first().map(String::as_str).unwrap_or_default();
    if program.is_empty()
        || program.starts_with('-')
        || argv.len() > MAX_ARGS
        || argv
            .iter()
            .any(|arg| arg.len() > MAX_ARG || arg.chars().any(char::is_control))
    {
        return Err(
            "Supply an executable and up to 39 literal arguments without control characters."
                .into(),
        );
    }
    Ok(())
}
