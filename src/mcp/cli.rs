//! Terminal commands for the same tool catalog and proposal session as MCP.
use super::{send, serve_lines, tool_error, tools};
use clap::{Args, Subcommand};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io;

#[derive(Debug, Args)]
pub(crate) struct Options {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List the tool catalog and argument schemas.
    List,
    /// Invoke one tool with optional JSON arguments.
    Call {
        name: String,
        #[arg(default_value = "{}")]
        arguments: String,
    },
    /// Read JSON lines with name and arguments. Retain proposals across calls.
    Session,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    name: String,
    #[serde(default = "empty_arguments")]
    arguments: Value,
}

fn empty_arguments() -> Value {
    json!({})
}

fn invoke(session: &mut tools::Session, request: Request) -> Value {
    if !tools::NAMES.contains(&request.name.as_str()) {
        return tool_error("Unknown Underglow tool");
    }
    if !request.arguments.is_object() {
        return tool_error("Expected tool arguments to be an object");
    }
    session
        .call(&request.name, request.arguments)
        .unwrap_or_else(|error| tool_error(&error))
}

pub(crate) fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let mut output = io::stdout().lock();
    if matches!(options.command, Command::List) {
        return Ok(send(&mut output, &json!({"tools": tools::list()}))?);
    }
    let mut session = tools::Session::new(underglow::control::state_dir()?);
    match options.command {
        Command::List => unreachable!(),
        Command::Call { name, arguments } => {
            let response = match serde_json::from_str(&arguments) {
                Ok(arguments) => invoke(&mut session, Request { name, arguments }),
                Err(error) => tool_error(&format!("Invalid arguments: {error}")),
            };
            send(&mut output, &response)?;
            if response["isError"] == true {
                return Err("tool call failed; see JSON response".into());
            }
        }
        Command::Session => serve_lines(
            io::stdin().lock(),
            output,
            |request| {
                Some(match serde_json::from_value(request) {
                    Ok(request) => invoke(&mut session, request),
                    Err(error) => tool_error(&format!("Invalid tool request: {error}")),
                })
            },
            tool_error,
            "Tool request exceeds 1 MiB",
        )?,
    }
    Ok(())
}
