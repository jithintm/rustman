//! Canonical protobuf JSON in both directions, and sample request bodies.
use base64::{Engine, engine::general_purpose::STANDARD};
use prost::Message;
use prost_reflect::{DynamicMessage, FieldDescriptor, Kind, MessageDescriptor, MethodDescriptor, ReflectMessage, SerializeOptions};
use serde_json::{Map, Number, Value, json};

const SAMPLE_DEPTH: usize = 6;
const SAMPLE_FIELDS: usize = 400;
const MAX_NESTING: usize = 100;

pub fn encode(method: &MethodDescriptor, text: &str) -> Result<Vec<Vec<u8>>, String> {
    let input = method.input();
    let streaming = method.is_client_streaming();
    let mut value = match text.trim() {
        "" if streaming => json!([]),
        "" => json!({}),
        text => serde_json::from_str(text).map_err(|e| format!("The message is not valid JSON: {e}"))?,
    };
    normalize(&mut value);
    let values = match value {
        Value::Array(items) if streaming => items,
        Value::Array(_) if !matches!(input.full_name(), "google.protobuf.ListValue" | "google.protobuf.Value") => {
            return Err(format!("{} takes one message, not an array", method.name()));
        }
        one => vec![one],
    };
    values
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let message = DynamicMessage::deserialize(input.clone(), v).map_err(|e| {
                let which = if streaming { format!(" {}", i + 1) } else { String::new() };
                format!("Message{which} does not match {}: {e}", input.full_name())
            })?;
            Ok(message.encode_to_vec())
        })
        .collect()
}

/// With serde_json's arbitrary_precision, prost-reflect cannot read numbers such as `1.50`
/// or `1e3`, so rewrite them in the form f64 prints.
fn normalize(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(normalize),
        Value::Object(map) => map.values_mut().for_each(normalize),
        Value::Number(n) if n.as_i64().is_none() && n.as_u64().is_none() => {
            let text = n.to_string();
            let Some(float) = n.as_f64() else { return };
            // Integers just past 64 bits would round into range and be silently clamped.
            if !text.contains(['.', 'e', 'E']) && float.abs() < 1.9e19 {
                *value = Value::String(text);
            } else if let Some(canonical) = Number::from_f64(float) {
                *n = canonical;
            }
        }
        _ => {}
    }
}

/// Pretty JSON with default values. A reply that JSON cannot express (an `Any` of a type the
/// schema lacks, an impossible timestamp) is shown as base64 so nothing else is lost.
pub fn show(message: &DynamicMessage, raw: &[u8]) -> String {
    let result = if nests_within(message, MAX_NESTING) {
        let mut out = Vec::new();
        let options = SerializeOptions::new().skip_default_fields(false);
        message
            .serialize_with_options(&mut serde_json::Serializer::pretty(&mut out), &options)
            .map_err(|e| e.to_string())
            .map(|()| String::from_utf8_lossy(&out).into_owned())
    } else {
        Err("nested too deeply".into())
    };
    result.unwrap_or_else(|e| unreadable(&format!("Cannot show this reply as JSON: {e}"), raw))
}

/// Stands in for a reply that cannot be shown.
pub fn unreadable(error: &str, raw: &[u8]) -> String {
    format!("{:#}", json!({"error": error, "base64": STANDARD.encode(raw)}))
}

/// `Any` payloads are decoded separately, so prost's recursion limit does not bound a chain of them.
fn nests_within(message: &DynamicMessage, left: usize) -> bool {
    use prost_reflect::Value as P;
    fn value(v: &P, left: usize) -> bool {
        match v {
            P::Message(m) => nests_within(m, left),
            P::List(items) => items.iter().all(|v| value(v, left)),
            P::Map(map) => map.values().all(|v| value(v, left)),
            _ => true,
        }
    }
    let Some(left) = left.checked_sub(1) else { return false };
    let descriptor = message.descriptor();
    if descriptor.full_name() != "google.protobuf.Any" {
        return message.fields().all(|(_, v)| value(v, left));
    }
    let url = message.get_field_by_name("type_url");
    let body = message.get_field_by_name("value");
    let name = url.as_ref().and_then(|u| u.as_str()).and_then(|u| u.rsplit('/').next());
    let inner = name.and_then(|n| descriptor.parent_pool().get_message_by_name(n));
    match (inner, body.as_ref().and_then(|b| b.as_bytes())) {
        (Some(inner), Some(bytes)) => DynamicMessage::decode(inner, bytes.clone()).map_or(true, |m| nests_within(&m, left)),
        _ => true,
    }
}

pub fn sample(input: &MessageDescriptor, streaming: bool) -> String {
    let mut budget = SAMPLE_FIELDS;
    let one = message(input, &mut vec![], &mut budget).unwrap_or_else(|| json!({}));
    format!("{:#}", if streaming { json!([one]) } else { one })
}

/// None for `Any`, which has no valid placeholder.
fn message(desc: &MessageDescriptor, seen: &mut Vec<String>, budget: &mut usize) -> Option<Value> {
    Some(match desc.full_name() {
        "google.protobuf.Any" => return None,
        "google.protobuf.Timestamp" => json!("1970-01-01T00:00:00Z"),
        "google.protobuf.Duration" => json!("0s"),
        "google.protobuf.FieldMask" => json!(""),
        "google.protobuf.Value" => Value::Null,
        "google.protobuf.ListValue" => json!([]),
        "google.protobuf.Struct" | "google.protobuf.Empty" => json!({}),
        "google.protobuf.BoolValue" => json!(false),
        "google.protobuf.StringValue" | "google.protobuf.BytesValue" => json!(""),
        "google.protobuf.Int64Value" | "google.protobuf.UInt64Value" => json!("0"),
        "google.protobuf.Int32Value" | "google.protobuf.UInt32Value" => json!(0),
        "google.protobuf.FloatValue" | "google.protobuf.DoubleValue" => json!(0),
        name => {
            let mut map = Map::new();
            if seen.len() < SAMPLE_DEPTH && !seen.iter().any(|s| s == name) {
                seen.push(name.into());
                let mut oneofs = vec![];
                // Declaration order; `fields()` is ordered by number.
                for proto in &desc.descriptor_proto().field {
                    let Some(field) = desc.get_field(proto.number() as u32) else { continue };
                    if let Some(oneof) = field.containing_oneof() {
                        if oneofs.contains(&oneof.name().to_string()) {
                            continue;
                        }
                        oneofs.push(oneof.name().to_string());
                    }
                    let Some(left) = budget.checked_sub(1) else { break };
                    *budget = left;
                    map.insert(field.json_name().into(), field_sample(&field, seen, budget));
                }
                seen.pop();
            }
            Value::Object(map)
        }
    })
}

fn field_sample(field: &FieldDescriptor, seen: &mut Vec<String>, budget: &mut usize) -> Value {
    match field.kind() {
        Kind::Message(entry) if field.is_map() => {
            let key = match entry.map_entry_key_field().kind() {
                Kind::String => "key",
                Kind::Bool => "false",
                _ => "0",
            };
            let value = scalar(&entry.map_entry_value_field().kind(), seen, budget);
            Value::Object(value.map(|v| (key.to_string(), v)).into_iter().collect())
        }
        kind if field.is_list() => Value::Array(scalar(&kind, seen, budget).into_iter().collect()),
        kind => scalar(&kind, seen, budget).unwrap_or(Value::Null),
    }
}

fn scalar(kind: &Kind, seen: &mut Vec<String>, budget: &mut usize) -> Option<Value> {
    Some(match kind {
        Kind::Message(m) => return message(m, seen, budget),
        Kind::Enum(e) if e.full_name() == "google.protobuf.NullValue" => Value::Null,
        Kind::Enum(e) => json!(e.values().next().map(|v| v.name().to_string()).unwrap_or_default()),
        Kind::Bool => json!(false),
        Kind::String | Kind::Bytes => json!(""),
        Kind::Int64 | Kind::Sint64 | Kind::Sfixed64 | Kind::Uint64 | Kind::Fixed64 => json!("0"),
        _ => json!(0),
    })
}
