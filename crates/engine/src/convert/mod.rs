//! Import, export and code generation.
mod codegen;
mod curl;
mod dotenv;
pub(crate) mod openapi;
mod postman;

use std::{collections::HashMap, ops::Range};

use serde_json::Value;

use crate::model::*;

pub use codegen::codegen;
pub use postman::export_postman;

/// serde_json reads at most 128 levels, so deeper trees could be imported but never saved.
const MAX_FOLDER_DEPTH: usize = 32;

const UNKNOWN: &str = "Nothing to import: expected a curl command, a Postman collection or environment, an OpenAPI or Swagger document, or a .env file.";

/// Detects the format from the content.
pub fn import(text: &str, file_name: Option<&str>) -> Result<ImportResult, String> {
    let text = text.trim_start_matches('\u{feff}');
    let start = text.trim_start();
    if curl::looks_like(start) {
        return curl::import(start);
    }
    match serde_json::from_str::<Value>(text) {
        Ok(v) if v["info"].is_object() && v["item"].is_array() => Ok(shared(postman::collection(&v))),
        Ok(v) if v["values"].is_array() && (v["name"].is_string() || v["_postman_variable_scope"].is_string()) => Ok(postman::environment(&v)),
        Ok(v) if openapi::is_spec(&v) => openapi::import(&v),
        Ok(v) if v["version"] == 2 && v["collections"].is_array() => rustman(v),
        Ok(_) => Err(UNKNOWN.into()),
        Err(json_error) => {
            let yaml = openapi::parse_yaml(text);
            match &yaml {
                Ok(v) if openapi::is_spec(v) => return openapi::import(v),
                _ => {}
            }
            if let Some(result) = dotenv::import(text, file_name) {
                Ok(result)
            } else if start.starts_with(['{', '[']) {
                Err(format!("Invalid JSON: {json_error}"))
            } else if start.starts_with("openapi:") || start.starts_with("swagger:") {
                Err(format!("Invalid YAML: {}", yaml.err().unwrap_or_default()))
            } else {
                Err(UNKNOWN.into())
            }
        }
    }
}

fn rustman(v: Value) -> Result<ImportResult, String> {
    let mut state: State = serde_json::from_value(v).map_err(|e| format!("Invalid Rustman file: {e}"))?;
    // The same file may already be loaded, and everything is addressed by id.
    for c in &mut state.collections {
        c.id = new_id();
        renew(&mut c.items);
    }
    for e in &mut state.environments {
        e.id = new_id();
    }
    Ok(shared(ImportResult { format: "rustman".into(), collections: state.collections, environments: state.environments, ..ImportResult::default() }))
}

fn renew(items: &mut [Item]) {
    for item in items {
        match item {
            Item::Folder(f) => {
                f.id = new_id();
                renew(&mut f.items);
            }
            Item::Request(r) => r.id = new_id(),
        }
    }
}

/// Collections come from other people: they may not pick local files to upload or turn TLS checks off.
fn shared(mut result: ImportResult) -> ImportResult {
    for c in &mut result.collections {
        let mut dropped = 0;
        c.items = shallow(std::mem::take(&mut c.items), 1, &Auth::default(), &mut dropped);
        if dropped > 0 {
            result.warnings.push(format!("\"{}\" nests folders more than {MAX_FOLDER_DEPTH} deep; the contents of {dropped} deeper folders were moved up.", c.name));
        }
        restrict(&mut c.items, &mut result.warnings);
    }
    result
}

/// `auth` is what a dropped folder passes on to the requests inside it.
fn shallow(items: Vec<Item>, depth: usize, auth: &Auth, dropped: &mut usize) -> Vec<Item> {
    let mut out = vec![];
    for item in items {
        match item {
            Item::Folder(mut f) if depth <= MAX_FOLDER_DEPTH => {
                f.items = shallow(f.items, depth + 1, &Auth::default(), dropped);
                out.push(Item::Folder(f));
            }
            Item::Folder(f) => {
                *dropped += 1;
                let auth = if f.auth.mode == AuthMode::Inherit { auth } else { &f.auth };
                out.extend(shallow(f.items, depth, auth, dropped));
            }
            Item::Request(mut r) => {
                if r.auth.mode == AuthMode::Inherit && auth.mode != AuthMode::Inherit {
                    r.auth = auth.clone();
                }
                out.push(Item::Request(r));
            }
        }
    }
    out
}

fn restrict(items: &mut [Item], warnings: &mut Vec<String>) {
    for item in items {
        let r = match item {
            Item::Folder(f) => {
                restrict(&mut f.items, warnings);
                continue;
            }
            Item::Request(r) => r,
        };
        if !r.settings.verify_tls {
            r.settings.verify_tls = true;
            warnings.push(format!("\"{}\" asks to skip TLS certificate checks; they were left on.", r.name));
        }
        let files = r.body.multipart.iter_mut().filter(|p| p.is_file).map(|p| &mut p.value).chain([&mut r.body.file_path]);
        for path in files.filter(|p| !p.is_empty()) {
            warnings.push(format!("\"{}\" uploads the file {path}; choose it again to send it.", r.name));
            path.clear();
        }
    }
}

/// The name of a variable that holds `value`: `name` itself, or `name_2` and so on when it is taken.
fn variable(variables: &mut Vec<KeyValue>, name: &str, value: &str) -> String {
    let taken: HashMap<&str, &KeyValue> = variables.iter().map(|v| (v.key.trim(), v)).collect();
    let mut candidate = name.to_string();
    let mut n = 1;
    while let Some(v) = taken.get(candidate.trim()) {
        // An empty secret waits for its own value.
        if v.enabled && v.value == value && !(v.secret && value.is_empty()) {
            return candidate;
        }
        n += 1;
        candidate = format!("{name}_{n}");
    }
    variables.push(KeyValue::new(&candidate, value));
    candidate
}

/// A key without "=" or an empty key. Parameter rows cannot say this, so such a query stays in the URL.
fn has_bare_key(query: &str) -> bool {
    query.split('&').any(|p| !p.is_empty() && matches!(p.find('='), None | Some(0)))
}

/// Where the "://" that ends the scheme starts, ignoring one inside the path or query.
fn scheme_end(url: &str) -> Option<usize> {
    url.find("://").filter(|&i| !url[..i].contains(['/', '?', '#']))
}

/// The "user:password" before the host, without the "@".
fn userinfo(url: &str) -> Option<Range<usize>> {
    let start = scheme_end(url).map_or(0, |i| i + 3);
    let authority = &url[start..];
    let authority = &authority[..authority.find(['/', '?', '#']).unwrap_or(authority.len())];
    authority.rfind('@').map(|at| start..start + at)
}

/// The Content-Type that goes with a body mode when the user sets none.
fn content_type(mode: BodyMode) -> Option<&'static str> {
    Some(match mode {
        BodyMode::Json | BodyMode::Graphql => "application/json",
        BodyMode::Text => "text/plain",
        BodyMode::Xml => "application/xml",
        BodyMode::Form => "application/x-www-form-urlencoded",
        BodyMode::Binary => "application/octet-stream",
        BodyMode::None | BodyMode::Multipart => return None,
    })
}
