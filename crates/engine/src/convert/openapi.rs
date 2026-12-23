//! OpenAPI 3 and Swagger 2.
use std::collections::HashMap;

use serde_json::{Map, Value, json};

use super::variable;
use crate::model::*;

const METHODS: &[&str] = &["get", "put", "post", "delete", "options", "head", "patch", "trace"];
/// Limits for sample bodies: recursive and branching schemas would otherwise never end.
const MAX_DEPTH: usize = 8;
const MAX_NODES: usize = 2000;

pub fn is_spec(v: &Value) -> bool {
    v.get("openapi").is_some() || v.get("swagger").is_some()
}

/// Goes through the YAML tree so that keys like `200:` become strings.
pub fn parse_yaml(text: &str) -> Result<Value, String> {
    use serde_yaml_ng::Value as Yaml;
    fn convert(y: Yaml, budget: &mut usize) -> Result<Value, String> {
        *budget = budget.checked_sub(1).ok_or("The document is too large.")?;
        Ok(match y {
            Yaml::Null => Value::Null,
            Yaml::Bool(b) => b.into(),
            Yaml::Number(n) => n.as_i64().map(Value::from).or_else(|| n.as_u64().map(Value::from)).unwrap_or_else(|| n.as_f64().into()),
            Yaml::String(s) => s.into(),
            Yaml::Sequence(s) => Value::Array(s.into_iter().map(|y| convert(y, budget)).collect::<Result<_, _>>()?),
            Yaml::Mapping(m) => {
                let mut out = Map::new();
                for (k, v) in m {
                    let key = match k {
                        Yaml::String(s) => s,
                        Yaml::Number(n) => n.to_string(),
                        Yaml::Bool(b) => b.to_string(),
                        _ => continue,
                    };
                    out.insert(key, convert(v, budget)?);
                }
                out.into()
            }
            Yaml::Tagged(t) => convert(t.value, budget)?,
        })
    }
    let mut yaml: Yaml = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    yaml.apply_merge().map_err(|e| e.to_string())?;
    convert(yaml, &mut 2_000_000)
}

pub(crate) fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

pub(crate) fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn entries(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}

/// Follows local $ref chains; a cycle or an outside reference ends at null.
pub(crate) fn resolve<'a>(root: &'a Value, mut v: &'a Value) -> &'a Value {
    for _ in 0..16 {
        let Some(r) = v["$ref"].as_str() else { return v };
        v = r.strip_prefix('#').and_then(|p| root.pointer(p)).unwrap_or(&Value::Null);
    }
    &Value::Null
}

struct Sampler<'a> {
    root: &'a Value,
    refs: Vec<&'a str>,
    nodes: usize,
}

impl<'a> Sampler<'a> {
    fn sample(&mut self, schema: &'a Value, depth: usize) -> Value {
        self.nodes += 1;
        if depth > MAX_DEPTH || self.nodes > MAX_NODES {
            return Value::Null;
        }
        if let Some(r) = schema["$ref"].as_str() {
            if self.refs.contains(&r) {
                return Value::Null;
            }
            self.refs.push(r);
            let out = self.sample(resolve(self.root, schema), depth);
            self.refs.pop();
            return out;
        }
        for key in ["example", "default", "const"] {
            if let Some(v) = schema.get(key) {
                return v.clone();
            }
        }
        if let Some(v) = schema["examples"].get(0).or_else(|| schema["enum"].get(0)) {
            return v.clone();
        }
        if let Some(parts) = schema["allOf"].as_array() {
            let mut merged = Map::new();
            let mut other = Value::Null;
            for part in parts {
                match self.sample(part, depth + 1) {
                    Value::Object(o) => merged.extend(o),
                    v => other = v,
                }
            }
            if let Value::Object(own) = self.object(schema, depth) {
                merged.extend(own);
            }
            return if merged.is_empty() { other } else { merged.into() };
        }
        if let Some(first) = schema["oneOf"].get(0).or_else(|| schema["anyOf"].get(0)) {
            return self.sample(first, depth + 1);
        }
        let kind = schema["type"].as_str().or_else(|| list(&schema["type"]).iter().filter_map(Value::as_str).find(|t| *t != "null"));
        match kind {
            Some("array") => match self.sample(&schema["items"], depth + 1) {
                Value::Null => json!([]),
                v => json!([v]),
            },
            Some("integer" | "number") => 0.into(),
            Some("boolean") => false.into(),
            Some("string") => match schema["format"].as_str() {
                Some("date-time") => "2024-01-01T00:00:00Z",
                Some("date") => "2024-01-01",
                Some("uuid") => "00000000-0000-0000-0000-000000000000",
                Some("email") => "user@example.com",
                Some("uri") => "https://example.com",
                _ => "string",
            }
            .into(),
            Some("object") => self.object(schema, depth),
            _ if schema["properties"].is_object() => self.object(schema, depth),
            _ => Value::Null,
        }
    }

    fn object(&mut self, schema: &'a Value, depth: usize) -> Value {
        let mut out = Map::new();
        for (name, property) in entries(&schema["properties"]) {
            if self.nodes > MAX_NODES {
                break;
            }
            if property["readOnly"] != true {
                out.insert(name.clone(), self.sample(property, depth + 1));
            }
        }
        out.into()
    }
}

fn sample(root: &Value, schema: &Value) -> Value {
    Sampler { root, refs: vec![], nodes: 0 }.sample(schema, 0)
}

/// An example given on a parameter or media type, if any.
fn example(root: &Value, v: &Value) -> Option<Value> {
    if let Some(x) = v.get("example").or_else(|| v.get("x-example")) {
        return Some(x.clone());
    }
    entries(&v["examples"]).next().and_then(|(_, e)| resolve(root, e).get("value").cloned())
}

fn parameter_value(root: &Value, p: &Value) -> String {
    let schema = if p["schema"].is_object() { resolve(root, &p["schema"]) } else { p };
    let value = example(root, p)
        .or_else(|| ["example", "default"].iter().find_map(|k| schema.get(*k).cloned()))
        .or_else(|| schema["enum"].get(0).cloned());
    match value {
        Some(Value::Array(a)) => a.iter().map(text).collect::<Vec<_>>().join(","),
        v => v.map(|v| text(&v)).unwrap_or_default(),
    }
}

struct Import<'a> {
    root: &'a Value,
    variables: Vec<KeyValue>,
    warnings: Vec<String>,
    /// The variable that holds each credential of a security scheme.
    secrets: HashMap<(String, &'static str), String>,
}

impl Import<'_> {
    fn warn(&mut self, warning: String) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// A reference to the secret variable for one credential, called `name` if that is free.
    fn secret(&mut self, scheme: &str, credential: &'static str, name: &str) -> String {
        let variables = &mut self.variables;
        let found = self.secrets.entry((scheme.into(), credential)).or_insert_with(|| {
            let mut free = name.to_string();
            let mut n = 1;
            while variables.iter().any(|v| v.key == free) {
                n += 1;
                free = format!("{name}_{n}");
            }
            variables.push(KeyValue { secret: true, ..KeyValue::new(&free, "") });
            free
        });
        format!("{{{{{found}}}}}")
    }
}

/// Auth for the first security requirement. All its schemes apply together, but a request has one
/// auth setting, so further API keys are returned as rows.
fn security(cx: &mut Import, requirements: &Value) -> (Auth, Vec<(KeyPlace, KeyValue)>) {
    let mut auth = Auth::default();
    let mut rows = vec![];
    let root = cx.root;
    let Some(requirement) = list(requirements).iter().find(|r| entries(r).next().is_some()) else { return (auth, rows) };
    let schemes = if root["swagger"].is_null() { &root["components"]["securitySchemes"] } else { &root["securityDefinitions"] };
    let mut needed: Vec<_> = entries(requirement).map(|(name, scopes)| (name, scopes, resolve(root, &schemes[name]))).collect();
    needed.sort_by_key(|(_, _, scheme)| scheme["type"] == "apiKey");
    for (name, scopes, scheme) in needed {
        if auth.mode == AuthMode::Inherit {
            auth = scheme_auth(cx, name, scopes, scheme);
        } else if scheme["type"] == "apiKey" && scheme["in"] != "cookie" {
            let place = if scheme["in"] == "query" { KeyPlace::Query } else { KeyPlace::Header };
            rows.push((place, KeyValue::new(text(&scheme["name"]), cx.secret(name, "apiKey", name))));
        } else {
            cx.warn(format!("Security scheme \"{name}\" is also required, but was not imported."));
        }
    }
    (auth, rows)
}

fn scheme_auth(cx: &mut Import, name: &str, scopes: &Value, scheme: &Value) -> Auth {
    let mut a = Auth::default();
    let http = scheme["scheme"].as_str().unwrap_or_default().to_ascii_lowercase();
    match scheme["type"].as_str().unwrap_or_default() {
        "basic" => a.mode = AuthMode::Basic,
        "http" if http == "basic" => a.mode = AuthMode::Basic,
        "http" if http == "bearer" => a.mode = AuthMode::Bearer,
        "apiKey" if scheme["in"] != "cookie" => {
            a.mode = AuthMode::ApiKey;
            a.key = text(&scheme["name"]);
            a.place = if scheme["in"] == "query" { KeyPlace::Query } else { KeyPlace::Header };
            a.value = cx.secret(name, "apiKey", "apiKey");
        }
        "oauth2" => {
            let flow = if scheme["flows"]["clientCredentials"].is_object() {
                &scheme["flows"]["clientCredentials"]
            } else if scheme["flow"] == "application" {
                scheme
            } else if scheme["flows"]["authorizationCode"].is_object() {
                &scheme["flows"]["authorizationCode"]
            } else if scheme["flow"] == "accessCode" {
                scheme
            } else {
                &Value::Null
            };
            if flow.is_null() {
                cx.warn(format!("\"{name}\": this kind of OAuth2 sign-in is not supported; set a bearer token."));
                a.mode = AuthMode::Bearer;
            } else {
                a.mode = AuthMode::Oauth2;
                a.oauth2.auth_url = text(&flow["authorizationUrl"]);
                if !a.oauth2.auth_url.is_empty() {
                    a.oauth2.grant = Grant::AuthorizationCode;
                }
                a.oauth2.token_url = text(&flow["tokenUrl"]);
                a.oauth2.client_id = cx.secret(name, "clientId", "clientId");
                a.oauth2.client_secret = cx.secret(name, "clientSecret", "clientSecret");
                a.oauth2.scope = list(scopes).iter().map(text).collect::<Vec<_>>().join(" ");
            }
        }
        "openIdConnect" => {
            cx.warn(format!("\"{name}\": OpenID Connect is not supported; set a bearer token."));
            a.mode = AuthMode::Bearer;
        }
        _ => cx.warn(format!("Security scheme \"{name}\" is not supported.")),
    }
    match a.mode {
        AuthMode::Bearer => a.token = cx.secret(name, "token", "token"),
        AuthMode::Basic => (a.username, a.password) = (cx.secret(name, "username", "username"), cx.secret(name, "password", "password")),
        _ => {}
    }
    a
}

pub(crate) fn base_url(root: &Value) -> String {
    if !root["swagger"].is_null() {
        let path = text(&root["basePath"]);
        let path = path.trim_end_matches('/');
        return match root["host"].as_str() {
            Some(host) => format!("{}://{host}{path}", root["schemes"][0].as_str().unwrap_or("https")),
            None => path.to_string(),
        };
    }
    server_url(&root["servers"][0])
}

pub(crate) fn server_url(server: &Value) -> String {
    let mut url = text(&server["url"]);
    for (name, v) in entries(&server["variables"]) {
        url = url.replace(&format!("{{{name}}}"), &text(&v["default"]));
    }
    url.trim_end_matches('/').to_string()
}

/// `{{baseUrl}}`, or another variable when the path or operation has its own server.
fn base_variable(cx: &mut Import, item: &Value, op: &Value) -> String {
    let own = [op, item].into_iter().map(|v| &v["servers"][0]).find(|s| s.is_object());
    let Some(server) = own.filter(|_| cx.root["swagger"].is_null()) else { return "baseUrl".into() };
    let mut url = server_url(server);
    if !url.contains("://") {
        let joined = url::Url::parse(&base_url(cx.root)).and_then(|base| base.join(&url));
        url = joined.map_or(url, |u| u.as_str().trim_end_matches('/').to_string());
    }
    let name = variable(&mut cx.variables, "baseUrl", &url);
    if name != "baseUrl" && !url.contains("://") {
        cx.warn(format!("The document names no full address for one of its servers; set the {name} variable."));
    }
    name
}

/// `/pets/{id}` with each name replaced by the variable that holds its value.
fn path_url(cx: &mut Import, path: &str, values: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some((before, (name, after))) = rest.split_once('{').and_then(|(b, r)| Some((b, r.split_once('}')?))) {
        let value = values.get(name).map_or("", String::as_str);
        out.push_str(&format!("{before}{{{{{}}}}}", variable(&mut cx.variables, name, value)));
        rest = after;
    }
    out + rest
}

pub fn import(root: &Value) -> Result<ImportResult, String> {
    let paths = root["paths"].as_object().ok_or("The API description has no paths.")?;
    let mut warnings = vec![];
    let base = base_url(root);
    if !base.contains("://") {
        warnings.push("The document names no server address; set the baseUrl variable.".into());
    }
    let mut cx = Import { root, variables: vec![KeyValue::new("baseUrl", base)], warnings, secrets: HashMap::new() };
    let (auth, keys) = security(&mut cx, &root["security"]);

    let mut folders: Vec<(String, Vec<Item>)> = list(&root["tags"]).iter().map(|t| (text(&t["name"]), vec![])).collect();
    let mut untagged = vec![];
    for (path, item) in paths {
        let item = resolve(root, item);
        for (method, op) in entries(item).filter(|(m, _)| METHODS.contains(&m.as_str())) {
            let mut request = operation(&mut cx, path, method, item, op);
            let mut keys = keys.clone();
            if let Some(required) = op.get("security") {
                // No entries, or only the empty one, means no authentication.
                if list(required).iter().all(|r| entries(r).next().is_none()) {
                    request.auth.mode = AuthMode::None;
                    keys.clear();
                } else if *required != root["security"] {
                    (request.auth, keys) = security(&mut cx, required);
                }
            }
            for (place, key) in keys {
                let rows = if place == KeyPlace::Query { &mut request.params } else { &mut request.headers };
                let same = |r: &KeyValue| if place == KeyPlace::Query { r.key == key.key } else { r.key.eq_ignore_ascii_case(&key.key) };
                rows.retain(|r| !same(r));
                rows.push(KeyValue { id: new_id(), ..key });
            }
            match op["tags"][0].as_str() {
                Some(tag) => match folders.iter_mut().find(|f| f.0 == tag) {
                    Some(f) => f.1.push(Item::Request(request)),
                    None => folders.push((tag.to_string(), vec![Item::Request(request)])),
                },
                None => untagged.push(Item::Request(request)),
            }
        }
    }
    let mut items: Vec<Item> = folders
        .into_iter()
        .filter(|f| !f.1.is_empty())
        .map(|(name, items)| Item::Folder(Folder { name, items, ..Folder::default() }))
        .collect();
    items.extend(untagged);
    let name = root["info"]["title"].as_str().unwrap_or("Imported API").to_string();
    let collections = vec![Collection { name, auth, variables: cx.variables, items, ..Collection::default() }];
    Ok(ImportResult { format: "openapi".into(), collections, warnings: cx.warnings, ..ImportResult::default() })
}

fn operation(cx: &mut Import, path: &str, method: &str, item: &Value, op: &Value) -> Request {
    let root = cx.root;
    let name = op["summary"].as_str().or_else(|| op["operationId"].as_str()).map_or_else(|| format!("{} {path}", method.to_uppercase()), str::to_string);
    let mut r = Request { name, method: method.to_uppercase(), ..Request::default() };
    r.notes = text(&op["description"]);

    // Operation parameters override path parameters with the same name and place.
    let mut parameters: Vec<&Value> = vec![];
    for p in list(&item["parameters"]).iter().chain(list(&op["parameters"])) {
        let p = resolve(root, p);
        parameters.retain(|q| (&q["name"], &q["in"]) != (&p["name"], &p["in"]));
        parameters.push(p);
    }
    let consumes = if op["consumes"].is_array() { &op["consumes"] } else { &root["consumes"] };
    let mut form = vec![];
    let mut has_file = false;
    let mut path_values = HashMap::new();
    for p in parameters {
        let name = text(&p["name"]);
        let value = parameter_value(root, p);
        let row = KeyValue { enabled: p["required"] == true, ..KeyValue::new(&name, &value) };
        match p["in"].as_str().unwrap_or_default() {
            "path" => {
                path_values.insert(name, value);
            }
            "query" => r.params.push(row),
            "header" if ["accept", "content-type", "authorization"].iter().any(|h| name.eq_ignore_ascii_case(h)) => {}
            "header" => r.headers.push(row),
            "body" => {
                let value = sample(root, &p["schema"]);
                (r.body.mode, r.body.json) = (BodyMode::Json, format!("{value:#}"));
            }
            "formData" => {
                has_file |= p["type"] == "file";
                form.push(KeyValue { is_file: p["type"] == "file", ..row });
            }
            other => cx.warnings.push(format!("{}: the {other} parameter \"{name}\" was not imported.", r.name)),
        }
    }
    if !form.is_empty() {
        if has_file || list(consumes).iter().any(|c| c == "multipart/form-data") {
            (r.body.mode, r.body.multipart) = (BodyMode::Multipart, form);
        } else {
            (r.body.mode, r.body.form) = (BodyMode::Form, form);
        }
    }
    request_body(root, &resolve(root, &op["requestBody"])["content"], &mut r, &mut cx.warnings);
    r.url = format!("{{{{{}}}}}{}", base_variable(cx, item, op), path_url(cx, path, &path_values));
    r
}

fn request_body(root: &Value, content: &Value, r: &mut Request, warnings: &mut Vec<String>) {
    let json_type = |k: &str| k.contains("json") || k == "*/*";
    let Some((kind, media)) = entries(content).find(|(k, _)| json_type(k)).or_else(|| entries(content).next()) else { return };
    let value = example(root, media).unwrap_or_else(|| sample(root, &media["schema"]));
    let not_text = format!("{}: no {kind} example could be made, so the body is empty.", r.name);
    let plain = || value.as_str().map_or_else(String::new, str::to_string);
    let b = &mut r.body;
    if json_type(kind) {
        (b.mode, b.json) = (BodyMode::Json, format!("{value:#}"));
    } else if kind == "application/x-www-form-urlencoded" || kind.starts_with("multipart/") {
        let schema = resolve(root, &media["schema"]);
        let rows: Vec<KeyValue> = entries(&value)
            .map(|(k, v)| {
                let property = resolve(root, &schema["properties"][k]);
                let is_file = property["format"] == "binary" || property["items"]["format"] == "binary";
                KeyValue { is_file, ..KeyValue::new(k, if is_file { String::new() } else { text(v) }) }
            })
            .collect();
        if kind.starts_with("multipart/") {
            (b.mode, b.multipart) = (BodyMode::Multipart, rows);
        } else {
            (b.mode, b.form) = (BodyMode::Form, rows);
        }
    } else if kind.contains("xml") {
        (b.mode, b.xml) = (BodyMode::Xml, plain());
        if !value.is_string() {
            warnings.push(not_text);
        }
    } else if kind.starts_with("text/") {
        (b.mode, b.text) = (BodyMode::Text, plain());
        if !value.is_string() {
            warnings.push(not_text);
        }
    } else if kind == "application/octet-stream" {
        b.mode = BodyMode::Binary;
    } else {
        warnings.push(format!("{}: the {kind} body was not imported.", r.name));
    }
}
