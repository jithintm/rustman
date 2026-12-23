use engine::sheet::{Sheet, save_xlsx};
use serde_json::json;

fn unzip(path: &std::path::Path, name: &str) -> String {
    let out = std::process::Command::new("unzip").arg("-p").arg(path).arg(name).output().unwrap();
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn writes_a_workbook_with_real_numbers_and_no_formulas() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.xlsx");
    let sheet: Sheet = serde_json::from_str(r#"{"name":"products","columns":[{"name":"id","width":80},{"name":"title","width":200},{"name":"tags","width":90}],
        "rows":[[12345678901234567890,"=HYPERLINK(\"http://x\")",["a","b"]],[9.99,"https://example.com",null],[2,true,""]]}"#).unwrap();
    assert_eq!(save_xlsx(&sheet, &path).unwrap(), 0);
    let cells = unzip(&path, "xl/worksheets/sheet1.xml");
    assert!(cells.contains("<v>9.99</v>") && cells.contains("autoFilter") && cells.contains("state=\"frozen\""), "{cells}");
    assert!(!cells.contains("<f>") && !cells.contains("hyperlink"), "{cells}");
    let text = unzip(&path, "xl/sharedStrings.xml");
    assert!(text.contains("12345678901234567890") && text.contains("=HYPERLINK") && text.contains("[&quot;a&quot;") | text.contains("[\"a\""), "{text}");
    assert!(unzip(&path, "xl/workbook.xml").contains("name=\"products\""));
}

#[test]
fn long_text_is_cut_and_counted() {
    let dir = tempfile::tempdir().unwrap();
    let sheet: Sheet = serde_json::from_value(json!({"name": "", "columns": [{"name": "a", "width": 1}], "rows": [["é".repeat(40_000)]]})).unwrap();
    assert_eq!(save_xlsx(&sheet, &dir.path().join("t.xlsx")).unwrap(), 1);
    assert!(save_xlsx(&sheet, &dir.path().join("missing/t.xlsx")).is_err());
}
