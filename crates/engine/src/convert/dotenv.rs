use crate::model::*;

const SECRET: &[&str] = &["SECRET", "TOKEN", "PASSWORD", "PASSWD", "PWD", "KEY", "PRIVATE", "CREDENTIAL", "AUTHORIZATION", "DSN", "DATABASE_URL", "COOKIE"];

/// None when this is not a .env file. A file named like one may have bad lines skipped.
pub fn import(text: &str, file_name: Option<&str>) -> Option<ImportResult> {
    let named = file_name.is_some_and(|n| n.starts_with(".env") || n.ends_with(".env"));
    let mut variables: Vec<KeyValue> = vec![];
    let mut warnings = vec![];
    let mut rest = text;
    let mut line_number = 0;
    while !rest.is_empty() {
        line_number += 1;
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            rest = after;
            continue;
        }
        match entry(rest.trim_start_matches([' ', '\t'])) {
            Some((key, value, after)) => {
                let upper = key.to_uppercase();
                let row = KeyValue { secret: SECRET.iter().any(|s| upper.contains(s)), ..KeyValue::new(key, value) };
                match variables.iter_mut().find(|v| v.key == row.key) {
                    Some(old) => *old = row,
                    None => variables.push(row),
                }
                rest = after;
            }
            None if named => {
                warnings.push(format!("Line {line_number} was not understood and was skipped."));
                rest = after;
            }
            None => return None,
        }
    }
    if variables.is_empty() {
        return None;
    }
    let name = file_name.unwrap_or("Imported .env").to_string();
    let environments = vec![Environment { name, variables, ..Environment::default() }];
    Some(ImportResult { format: "dotenv".into(), environments, warnings, ..ImportResult::default() })
}

/// One assignment, and the text after its line. Quoted values may span lines.
fn entry(text: &str) -> Option<(&str, String, &str)> {
    let text = text.strip_prefix("export ").map_or(text, str::trim_start);
    let (key, value) = text.split_once('=')?;
    let key = key.trim_end();
    let mut chars = key.chars();
    if !chars.next().is_some_and(|c| c.is_alphabetic() || c == '_') || !chars.all(|c| c.is_alphanumeric() || "_.-".contains(c)) {
        return None;
    }
    let value = value.trim_start_matches([' ', '\t']);
    let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
        let (line, after) = value.split_once('\n').unwrap_or((value, ""));
        let end = line.char_indices().find(|&(i, c)| c == '#' && (i == 0 || line[..i].ends_with([' ', '\t']))).map_or(line.len(), |x| x.0);
        return Some((key, line[..end].trim().to_string(), after));
    };
    let mut out = String::new();
    let mut chars = value[1..].chars();
    loop {
        match chars.next()? {
            c if c == quote => break,
            '\\' if quote == '"' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                c @ ('"' | '\\' | '$') => out.push(c),
                c => out.extend(['\\', c]),
            },
            c => out.push(c),
        }
    }
    let rest = chars.as_str();
    let (tail, after) = rest.split_once('\n').unwrap_or((rest, ""));
    let tail = tail.trim();
    (tail.is_empty() || tail.starts_with('#')).then_some((key, out, after))
}
