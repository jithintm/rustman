//! Writes a table as an Excel workbook.
use rust_xlsxwriter::{Format, FormatAlign, Workbook};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub name: String,
    /// In screen pixels.
    pub width: f64,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub name: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
}

const MAX_ROWS: usize = 1_048_575;
const MAX_TEXT: usize = 32_767;

/// Excel allows 31 characters, and not all of them.
fn sheet_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if "[]:*?/\\'".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let mut out = String::new();
    for c in clean.split_whitespace().collect::<Vec<_>>().join(" ").chars() {
        if out.encode_utf16().count() + c.len_utf16() > 31 {
            break;
        }
        out.push(c);
    }
    let out = out.trim().to_string();
    if out.is_empty() || out.eq_ignore_ascii_case("history") { "Table".into() } else { out }
}

/// Excel keeps 15 digits. A longer number, such as an id, is written as text so it stays exact.
fn exact(n: &serde_json::Number) -> Option<f64> {
    let text = n.to_string();
    let digits = text.split(['e', 'E']).next().unwrap_or("").chars().filter(char::is_ascii_digit).collect::<String>();
    let value = text.parse::<f64>().ok().filter(|v| v.is_finite())?;
    (digits.trim_start_matches('0').len() <= 15).then_some(value)
}

/// Returns how many cells were too long for Excel and had to be cut.
pub fn save_xlsx(sheet: &Sheet, path: &Path) -> Result<usize, String> {
    if sheet.rows.len() > MAX_ROWS {
        return Err(format!("Excel allows {MAX_ROWS} rows and this table has {}. Save it as CSV instead.", sheet.rows.len()));
    }
    let failed = |e: rust_xlsxwriter::XlsxError| format!("The Excel file could not be written: {e}");
    let mut book = Workbook::new();
    let page = book.add_worksheet();
    page.set_name(sheet_name(&sheet.name)).map_err(failed)?;
    let head = Format::new().set_bold().set_align(FormatAlign::Left);
    let mut cut = 0;
    let mut text = |s: &str| -> String {
        if s.encode_utf16().count() <= MAX_TEXT {
            return s.into();
        }
        cut += 1;
        let mut room = MAX_TEXT;
        s.chars().take_while(|c| room.checked_sub(c.len_utf16()).map(|r| room = r).is_some()).collect()
    };
    for (c, column) in (0u16..).zip(&sheet.columns) {
        page.write_string_with_format(0, c, text(&column.name), &head).map_err(failed)?;
        page.set_column_width(c, (column.width / 7.0).clamp(6.0, 60.0)).map_err(failed)?;
    }
    for (r, row) in (1u32..).zip(&sheet.rows) {
        for (c, value) in (0u16..).zip(row) {
            match value {
                Value::Null => continue,
                Value::Bool(b) => page.write_boolean(r, c, *b),
                Value::Number(n) => match exact(n) {
                    Some(v) => page.write_number(r, c, v),
                    None => page.write_string(r, c, n.to_string()),
                },
                // Always text, so nothing a server sends can become a formula or a link.
                Value::String(s) if s.is_empty() => continue,
                Value::String(s) => page.write_string(r, c, text(s)),
                other => page.write_string(r, c, text(&other.to_string())),
            }
            .map_err(failed)?;
        }
    }
    page.set_freeze_panes(1, 0).map_err(failed)?;
    if !sheet.columns.is_empty() {
        page.autofilter(0, 0, sheet.rows.len() as u32, sheet.columns.len() as u16 - 1).map_err(failed)?;
    }
    book.save(path).map_err(failed)?;
    Ok(cut)
}

/// The rows of a CSV file as text, the names first. Commas, semicolons and tabs are told apart by the first line.
pub fn read_csv(path: &Path) -> Result<Vec<Vec<String>>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| "This is not a CSV file in UTF-8. Save the spreadsheet as CSV UTF-8 and try again.")?;
    let first = text.lines().next().unwrap_or_default();
    let split = [',', ';', '\t'].into_iter().rev().max_by_key(|c| first.matches(*c).count()).unwrap_or(',');
    let split = if first.contains(split) { split } else { ',' };
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(split as u8).from_reader(text.as_bytes());
    let mut rows = vec![];
    for record in reader.records() {
        let row: Vec<String> = record.map_err(|e| format!("The CSV file could not be read: {e}"))?.iter().map(String::from).collect();
        if row.iter().any(|cell| !cell.trim().is_empty()) {
            rows.push(row);
        }
    }
    if rows.len() < 2 {
        return Err("The file needs a first line with variable names, and at least one line of values.".into());
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_numbers_fit_excel() {
        assert_eq!(sheet_name("products › reviews"), "products › reviews");
        assert_eq!(sheet_name("a/b:[c]"), "a b c");
        assert_eq!(sheet_name("  "), "Table");
        assert_eq!(sheet_name(&"x".repeat(50)).len(), 31);
        let n = |s: &str| exact(&serde_json::from_str(s).unwrap());
        assert_eq!(n("9.99"), Some(9.99));
        assert_eq!(n("12345678901234567890"), None);
        assert_eq!(n("-5e3"), Some(-5000.0));
        assert_eq!(n("1e999"), None);
    }
}
