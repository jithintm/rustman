use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl Method {
    pub fn as_str(&self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Head => "HEAD",
            Method::Options => "OPTIONS",
        }
    }

    pub fn all() -> &'static [Method] {
        &[
            Method::Get,
            Method::Post,
            Method::Put,
            Method::Patch,
            Method::Delete,
            Method::Head,
            Method::Options,
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyValue {
    pub key: String,
    pub value: String,
    pub enabled: bool,
}

impl KeyValue {
    pub fn new() -> Self {
        Self { key: String::new(), value: String::new(), enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Auth {
    None,
    Bearer(String),
    Basic { username: String, password: String },
    ApiKey { key: String, value: String, in_header: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BodyKind {
    None,
    RawJson(String),
    RawText(String),
    FormUrlEncoded(Vec<KeyValue>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestSpec {
    pub name: String,
    pub method: Method,
    pub url: String,
    pub params: Vec<KeyValue>,
    pub headers: Vec<KeyValue>,
    pub auth: Auth,
    pub body: BodyKind,
}

impl Default for RequestSpec {
    fn default() -> Self {
        Self {
            name: "New Request".into(),
            method: Method::Get,
            url: String::new(),
            params: vec![KeyValue::new()],
            headers: vec![KeyValue::new()],
            auth: Auth::None,
            body: BodyKind::None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResponseData {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub size_bytes: usize,
    pub elapsed_ms: u128,
    pub content_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub request: RequestSpec,
    pub status: u16,
    pub elapsed_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    pub requests: Vec<RequestSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Environment {
    pub name: String,
    pub vars: HashMap<String, String>,
}

/// Replace `{{key}}` occurrences with values from env.
pub fn substitute(s: &str, env: &Environment) -> String {
    let mut result = s.to_string();
    for (k, v) in &env.vars {
        result = result.replace(&format!("{{{{{}}}}}", k), v);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitute_replaces_known_vars() {
        let mut env = Environment::default();
        env.vars.insert("host".into(), "api.example.com".into());
        env.vars.insert("token".into(), "abc123".into());
        let s = "https://{{host}}/v1?key={{token}}";
        assert_eq!(substitute(s, &env), "https://api.example.com/v1?key=abc123");
    }

    #[test]
    fn substitute_leaves_unknown_vars_intact() {
        let env = Environment::default();
        let s = "https://{{host}}/path";
        assert_eq!(substitute(s, &env), "https://{{host}}/path");
    }
}
