//! Direct bot creation for the local OS user, not an agent tool on the Lynx hub.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::bot_folder::{self, NewBot};

const USAGE: &str = "Usage: lynx-ide bot create --name NAME --instructions FILE|- [--provider claude|chatgpt|opencode] [--model ID]\n\
                     Pass - as the instructions file to read Markdown from stdin. Prints the created bot as JSON.";
// A bot accepts at most 8,000 Unicode characters. Even a four-byte character fits within this bound.
const MAX_INSTRUCTIONS_BYTES: u64 = 32_000;

/// Handles only the explicit desktop CLI command. It is deliberately not a `--cli` tool.
pub fn run_if_requested(
    arguments: &[String],
    bots_dir: impl FnOnce() -> Option<PathBuf>,
) -> Option<i32> {
    (arguments.get(1).map(String::as_str) == Some("bot")).then(|| {
        run(
            &arguments[2..],
            bots_dir,
            io::stdin().lock(),
            io::stdout().lock(),
            io::stderr().lock(),
        )
    })
}

#[derive(Default)]
struct CreateArgs<'a> {
    name: Option<&'a str>,
    instructions: Option<&'a str>,
    provider: Option<&'a str>,
    model: Option<&'a str>,
}

impl<'a> CreateArgs<'a> {
    fn parse(args: &'a [String]) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            let field = match flag.as_str() {
                "--name" => &mut parsed.name,
                "--instructions" => &mut parsed.instructions,
                "--provider" => &mut parsed.provider,
                "--model" => &mut parsed.model,
                _ => return Err(format!("Unknown option: {flag}")),
            };
            if field.is_some() {
                return Err(format!("Duplicate option: {flag}"));
            }
            let value = args
                .next()
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| format!("Missing value for {flag}"))?;
            *field = Some(value);
        }
        Ok(parsed)
    }

    fn make_bot(self, input: impl Read) -> Result<NewBot, String> {
        let name = self.name.ok_or("Pass --name.")?;
        let source = self.instructions.ok_or("Pass --instructions FILE or -.")?;
        let provider = self.provider.unwrap_or("claude");
        if !matches!(provider, "claude" | "chatgpt" | "opencode") {
            return Err("Choose claude, chatgpt or opencode as the provider.".into());
        }
        let instructions = match source {
            "-" => read_instructions(input)?,
            path => read_instructions(
                File::open(Path::new(path))
                    .map_err(|error| format!("Could not open instructions: {error}"))?,
            )?,
        };
        Ok(NewBot {
            name: name.into(),
            instructions,
            color: "sky".into(),
            face: None,
            provider: provider.into(),
            model: self.model.map(str::to_owned),
            team: None,
        })
    }
}

fn read_instructions(reader: impl Read) -> Result<String, String> {
    let mut raw = Vec::new();
    reader
        .take(MAX_INSTRUCTIONS_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|error| format!("Could not read instructions: {error}"))?;
    if raw.len() as u64 > MAX_INSTRUCTIONS_BYTES {
        return Err("Instructions must be no larger than 32,000 bytes.".into());
    }
    String::from_utf8(raw).map_err(|_| "Instructions must be UTF-8.".into())
}

fn run(
    args: &[String],
    bots_dir: impl FnOnce() -> Option<PathBuf>,
    input: impl Read,
    mut out: impl Write,
    mut err: impl Write,
) -> i32 {
    let help = args.is_empty()
        || matches!(args, [flag] if flag == "help" || flag == "--help" || flag == "-h");
    if help
        || matches!(args, [verb, flag] if verb == "create" && (flag == "--help" || flag == "-h"))
    {
        let _ = writeln!(out, "{USAGE}");
        return 0;
    }
    let bot = match args {
        [verb, rest @ ..] if verb == "create" => {
            CreateArgs::parse(rest).and_then(|parsed| parsed.make_bot(input))
        }
        _ => Err("Unknown bot subcommand.".into()),
    };
    let bot = match bot {
        Ok(bot) => bot,
        Err(reason) => {
            let _ = writeln!(err, "{reason}\n{USAGE}");
            return 2;
        }
    };
    let result = bots_dir()
        .ok_or_else(|| {
            "Could not find the Lynx home folder. Set LYNX_HOME and try again.".to_owned()
        })
        .and_then(|path| bot_folder::create(&path, bot).map_err(|error| error.to_string()));
    match result {
        Ok(created) => match serde_json::to_writer(&mut out, &created)
            .and_then(|()| writeln!(out).map_err(serde_json::Error::io))
        {
            Ok(()) => 0,
            Err(error) => {
                let _ = writeln!(
                    err,
                    "Bot {} was created, but its output failed: {error}",
                    created.id
                );
                1
            }
        },
        Err(error) => {
            let _ = writeln!(err, "Could not create bot: {error}");
            1
        }
    }
}
