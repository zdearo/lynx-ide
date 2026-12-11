pub fn run_if_requested(arguments: &[String]) -> Option<i32> {
    lynx_core::agents::tool_cli::run_with_catalog(arguments, super::tool_catalog::list_for)
}
