use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use engine::mock::{Mock, Options, serve};
use serde_json::json;

const HELP: &str = "Mock server for OpenAPI, Swagger, Postman, Rustman and .proto files.

Usage:
  rustman-cli mock <file>... [--port 4010] [--host 127.0.0.1] [--delay MS] [--json]
  rustman-cli routes <file>... [--json]

Options:
  --port   Port to listen on; 0 picks a free one
  --host   Address to listen on (default: this computer only)
  --delay  Milliseconds to wait before each response
  --json   One JSON object per line: first the address and routes, then each request

Examples:
  rustman-cli mock openapi.yaml
  rustman-cli mock collection.json --port 0 --json
  rustman-cli routes openapi.yaml --json
  rustman-cli mock greeter.proto --port 50051    (gRPC over plaintext HTTP/2)
  curl -H 'Prefer: code=404' http://127.0.0.1:4010/pets/7
  curl http://127.0.0.1:4010/__rustman/requests";

/// A closed pipe must not end the server.
fn say(line: impl std::fmt::Display) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

async fn run(args: Vec<String>) -> Result<(), String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        say(HELP);
        return Ok(());
    }
    let mut args = args.into_iter();
    let command = args.next().unwrap_or_default();
    if command != "mock" && command != "routes" {
        return Err(format!("Unknown command '{command}'. Try rustman-cli --help."));
    }
    let mut options = Options { port: 4010, ..Options::default() };
    let (mut files, mut as_json) = (vec![], false);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value."));
        match arg.as_str() {
            "--json" => as_json = true,
            "--port" if command == "mock" => options.port = value()?.parse().map_err(|_| "The port must be a number from 0 to 65535.")?,
            "--host" if command == "mock" => options.host = value()?,
            "--delay" if command == "mock" => options.delay_ms = value()?.parse().map_err(|_| "The delay must be a number of milliseconds.")?,
            a if a.starts_with('-') => return Err(format!("Unknown option '{a}'. Try rustman-cli --help.")),
            _ => files.push(arg),
        }
    }
    let mock = Mock::load(files).await?;
    for warning in mock.warnings() {
        eprintln!("Warning: {warning}");
    }
    let routes = mock.routes();
    let table = || routes.iter().for_each(|r| say(format_args!("  {:<7} {}", r.method, r.path)));
    if command == "routes" {
        if as_json { say(json!({ "routes": routes })) } else { table() }
        return Ok(());
    }
    let log = Arc::new(move |e: &engine::mock::Entry| {
        if as_json {
            say(json!({ "time": e.time, "method": e.method, "path": e.path, "query": e.query, "status": e.status }));
        } else {
            say(format_args!("{} {} {}", e.method, e.path, e.status));
        }
    });
    let server = serve(mock, options, log).await?;
    let url = format!("http://{}", server.addr);
    if as_json {
        say(json!({ "url": url, "routes": routes }));
    } else {
        say(format_args!("Listening on {url}"));
        table();
    }
    server.wait().await;
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
