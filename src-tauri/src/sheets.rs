//! Pure-Rust spreadsheet reading (calamine + RFC 4180 CSV/TSV)
//! and patch-editing writes (umya-spreadsheet for .xlsx/.xlsm, RFC 4180 for .csv/.tsv).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calamine::{open_workbook_auto, Data, ExcelDateTime, Reader};
use serde::{Deserialize, Serialize};

pub const MAX_ROWS: usize = 2000;
pub const MAX_COLS: usize = 200;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SheetCell {
    /// 0-based row index.
    pub r: usize,
    /// 0-based column index.
    pub c: usize,
    /// Display value.
    pub value: String,
    /// Formula without leading '=', when present.
    pub formula: Option<String>,
    /// "string" | "number" | "bool" | "date" | "error" | "empty"
    pub kind: &'static str,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SheetData {
    pub name: String,
    pub rows: usize,
    pub cols: usize,
    pub cells: Vec<SheetCell>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SheetBook {
    pub writable: bool,
    pub format: String,
    pub truncated: bool,
    pub sheets: Vec<SheetData>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct SheetEdit {
    pub sheet: String,
    /// 0-based row index.
    pub r: usize,
    /// 0-based column index.
    pub c: usize,
    pub value: String,
}

fn ext_of(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn read_sheet(path: &Path) -> Result<SheetBook, String> {
    let ext = ext_of(path);
    match ext.as_str() {
        "csv" => read_delimited(path, ',', "csv"),
        "tsv" => read_delimited(path, '\t', "tsv"),
        "xlsx" | "xlsm" => read_workbook(path, &ext, true),
        "xls" | "ods" | "xlsb" => read_workbook(path, &ext, false),
        _ => Err(format!("Unsupported spreadsheet format: .{ext}")),
    }
}

pub fn write_sheet(path: &Path, edits: &[SheetEdit]) -> Result<(), String> {
    if edits.is_empty() {
        return Ok(());
    }
    let ext = ext_of(path);
    match ext.as_str() {
        "csv" => write_delimited(path, ',', edits),
        "tsv" => write_delimited(path, '\t', edits),
        "xlsx" | "xlsm" => write_xlsx(path, edits),
        "xls" | "ods" | "xlsb" => Err(format!(
            "In-place saving is not supported for .{ext} files. Save as .xlsx to preserve formatting and edit in NoteDeck."
        )),
        _ => Err(format!("Unsupported spreadsheet format: .{ext}")),
    }
}

// ------------------------------------------------------------------ calamine reader

fn format_excel_datetime(dt: &ExcelDateTime) -> String {
    if dt.is_duration() {
        let total_secs = (dt.as_f64() * 86_400.0).round() as i64;
        let sign = if total_secs < 0 { "-" } else { "" };
        let abs = total_secs.unsigned_abs();
        let h = abs / 3600;
        let m = (abs % 3600) / 60;
        let s = abs % 60;
        return format!("{sign}{h:02}:{m:02}:{s:02}");
    }
    let (y, m, d, hh, mm, ss, _ms) = dt.to_ymd_hms_milli();
    if hh == 0 && mm == 0 && ss == 0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
    }
}

fn format_data(cell: &Data) -> (String, &'static str) {
    match cell {
        Data::Empty => (String::new(), "empty"),
        Data::String(s) => (s.clone(), "string"),
        Data::Int(n) => (n.to_string(), "number"),
        Data::Float(f) => {
            if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
                (format!("{}", *f as i64), "number")
            } else {
                (f.to_string(), "number")
            }
        }
        Data::Bool(b) => (if *b { "TRUE" } else { "FALSE" }.to_string(), "bool"),
        Data::DateTime(dt) => (format_excel_datetime(dt), "date"),
        Data::DateTimeIso(s) | Data::DurationIso(s) => (s.clone(), "date"),
        Data::Error(e) => (format!("{e:?}"), "error"),
    }
}

fn read_workbook(path: &Path, format: &str, writable: bool) -> Result<SheetBook, String> {
    let mut wb = open_workbook_auto(path).map_err(|e| format!("Cannot open spreadsheet: {e}"))?;
    let names = wb.sheet_names();
    let mut sheets = Vec::with_capacity(names.len());
    let mut truncated = false;

    for name in names {
        let range = wb.worksheet_range(&name).ok();
        let formulas = wb.worksheet_formula(&name).ok();

        let (end_r, end_c) = {
            let mut er = 0usize;
            let mut ec = 0usize;
            if let Some(ref rg) = range {
                if let Some((re, ce)) = rg.end() {
                    er = er.max(re as usize + 1);
                    ec = ec.max(ce as usize + 1);
                }
            }
            if let Some(ref fg) = formulas {
                if let Some((re, ce)) = fg.end() {
                    er = er.max(re as usize + 1);
                    ec = ec.max(ce as usize + 1);
                }
            }
            (er, ec)
        };

        if end_r > MAX_ROWS || end_c > MAX_COLS {
            truncated = true;
        }
        let max_r = end_r.min(MAX_ROWS);
        let max_c = end_c.min(MAX_COLS);

        let mut map: BTreeMap<(usize, usize), SheetCell> = BTreeMap::new();

        if let Some(rg) = range {
            let (base_r, base_c) = rg
                .start()
                .map(|(r, c)| (r as usize, c as usize))
                .unwrap_or((0, 0));
            for (dr, dc, d) in rg.used_cells() {
                let r = base_r + dr;
                let c = base_c + dc;
                if r >= max_r || c >= max_c {
                    continue;
                }
                let (value, kind) = format_data(d);
                if kind == "empty" {
                    continue;
                }
                map.insert(
                    (r, c),
                    SheetCell {
                        r,
                        c,
                        value,
                        formula: None,
                        kind,
                    },
                );
            }
        }

        if let Some(fg) = formulas {
            let (base_r, base_c) = fg
                .start()
                .map(|(r, c)| (r as usize, c as usize))
                .unwrap_or((0, 0));
            for (dr, dc, f) in fg.used_cells() {
                let r = base_r + dr;
                let c = base_c + dc;
                if r >= max_r || c >= max_c || f.is_empty() {
                    continue;
                }
                let entry = map.entry((r, c)).or_insert(SheetCell {
                    r,
                    c,
                    value: String::new(),
                    formula: None,
                    kind: "empty",
                });
                entry.formula = Some(f.clone());
            }
        }

        sheets.push(SheetData {
            name,
            rows: max_r,
            cols: max_c,
            cells: map.into_values().collect(),
        });
    }

    Ok(SheetBook {
        writable,
        format: format.to_string(),
        truncated,
        sheets,
    })
}

// ------------------------------------------------------------------ umya-spreadsheet writer

fn write_xlsx(path: &Path, edits: &[SheetEdit]) -> Result<(), String> {
    let mut wb = umya_spreadsheet::reader::xlsx::read(path)
        .map_err(|e| format!("Cannot read spreadsheet for saving: {e}"))?;

    for edit in edits {
        let sheet = wb
            .sheet_by_name_mut(&edit.sheet)
            .map_err(|_| format!("Sheet not found: {}", edit.sheet))?;
        let col = (edit.c + 1) as u32;
        let row = (edit.r + 1) as u32;
        let cell = sheet.cell_mut((col, row));
        let val = edit.value.as_str();
        if val.is_empty() {
            cell.set_value("");
        } else if let Some(formula) = val.strip_prefix('=') {
            cell.set_formula(formula);
        } else if val.eq_ignore_ascii_case("true") {
            cell.set_value_bool(true);
        } else if val.eq_ignore_ascii_case("false") {
            cell.set_value_bool(false);
        } else if let Some(num) = parse_strict_number(val) {
            cell.set_value_number(num);
        } else {
            cell.set_value_string(val);
        }
    }

    umya_spreadsheet::writer::xlsx::write(&wb, path)
        .map_err(|e| format!("Cannot save spreadsheet: {e}"))
}

fn parse_strict_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    // Preserve leading-zero identifiers like "00123" or "07" as strings.
    let unsigned = t.strip_prefix('-').or_else(|| t.strip_prefix('+')).unwrap_or(t);
    if unsigned.len() > 1 && unsigned.starts_with('0') && unsigned.as_bytes()[1].is_ascii_digit() {
        return None;
    }
    let n = t.parse::<f64>().ok()?;
    if n.is_finite() { Some(n) } else { None }
}

// ------------------------------------------------------------------ RFC 4180 CSV / TSV

fn parse_delimited(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            row.push(std::mem::take(&mut field));
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else if ch == '\n' {
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(ch);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn format_delimited(rows: &[Vec<String>], delim: char) -> String {
    let mut out = String::new();
    for (ri, row) in rows.iter().enumerate() {
        if ri > 0 {
            out.push('\n');
        }
        for (ci, field) in row.iter().enumerate() {
            if ci > 0 {
                out.push(delim);
            }
            let needs_quote = field.contains(delim)
                || field.contains('"')
                || field.contains('\n')
                || field.contains('\r');
            if needs_quote {
                out.push('"');
                for c in field.chars() {
                    if c == '"' {
                        out.push('"');
                    }
                    out.push(c);
                }
                out.push('"');
            } else {
                out.push_str(field);
            }
        }
    }
    if !rows.is_empty() {
        out.push('\n');
    }
    out
}

fn read_delimited(path: &Path, delim: char, format: &str) -> Result<SheetBook, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("Cannot read file: {e}"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let parsed = parse_delimited(text, delim);
    let mut truncated = false;
    let total_rows = parsed.len();
    let total_cols = parsed.iter().map(|r| r.len()).max().unwrap_or(0);
    if total_rows > MAX_ROWS || total_cols > MAX_COLS {
        truncated = true;
    }
    let rows = total_rows.min(MAX_ROWS);
    let cols = total_cols.min(MAX_COLS);
    let mut cells = Vec::new();
    for (r, row) in parsed.into_iter().take(MAX_ROWS).enumerate() {
        for (c, val) in row.into_iter().take(MAX_COLS).enumerate() {
            if val.is_empty() {
                continue;
            }
            let kind = if parse_strict_number(&val).is_some() {
                "number"
            } else if val.eq_ignore_ascii_case("true") || val.eq_ignore_ascii_case("false") {
                "bool"
            } else {
                "string"
            };
            cells.push(SheetCell {
                r,
                c,
                value: val,
                formula: None,
                kind,
            });
        }
    }
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Sheet1".to_string());
    Ok(SheetBook {
        writable: true,
        format: format.to_string(),
        truncated,
        sheets: vec![SheetData {
            name,
            rows,
            cols,
            cells,
        }],
    })
}

fn write_delimited(path: &Path, delim: char, edits: &[SheetEdit]) -> Result<(), String> {
    let existing = fs::read_to_string(path).unwrap_or_default();
    let existing = existing.strip_prefix('\u{feff}').unwrap_or(&existing);
    let mut rows = parse_delimited(existing, delim);
    for edit in edits {
        if rows.len() <= edit.r {
            rows.resize_with(edit.r + 1, Vec::new);
        }
        let row = &mut rows[edit.r];
        if row.len() <= edit.c {
            row.resize(edit.c + 1, String::new());
        }
        row[edit.c] = edit.value.clone();
    }
    // Trim trailing completely empty rows created during editing.
    while rows
        .last()
        .map(|r| r.iter().all(|c| c.is_empty()))
        .unwrap_or(false)
    {
        rows.pop();
    }
    fs::write(path, format_delimited(&rows, delim)).map_err(|e| format!("Cannot save file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("notedeck_sheets_tests");
        let _ = fs::create_dir_all(&dir);
        dir.join(name)
    }

    #[test]
    fn csv_round_trip_with_quotes_and_edits() {
        let p = temp_path("roundtrip.csv");
        fs::write(&p, "Name,Note,Score\n\"Alice, B.\",\"He said \"\"hi\"\"\",42\n").unwrap();

        let book = read_sheet(&p).unwrap();
        assert!(book.writable);
        assert_eq!(book.format, "csv");
        let s = &book.sheets[0];
        assert_eq!(s.cells.iter().find(|c| c.r == 1 && c.c == 0).unwrap().value, "Alice, B.");
        assert_eq!(s.cells.iter().find(|c| c.r == 1 && c.c == 1).unwrap().value, "He said \"hi\"");
        assert_eq!(s.cells.iter().find(|c| c.r == 1 && c.c == 2).unwrap().kind, "number");

        write_sheet(
            &p,
            &[
                SheetEdit { sheet: s.name.clone(), r: 1, c: 2, value: "99".into() },
                SheetEdit { sheet: s.name.clone(), r: 2, c: 0, value: "Bob".into() },
            ],
        )
        .unwrap();

        let updated = read_sheet(&p).unwrap();
        let us = &updated.sheets[0];
        assert_eq!(us.cells.iter().find(|c| c.r == 1 && c.c == 2).unwrap().value, "99");
        assert_eq!(us.cells.iter().find(|c| c.r == 2 && c.c == 0).unwrap().value, "Bob");
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn xlsx_round_trip_preserves_formulas_and_edits() {
        let p = temp_path("roundtrip.xlsx");
        let mut wb = umya_spreadsheet::new_file();
        let sheet = wb.sheet_mut(0).unwrap();
        sheet.set_name("Budget");
        sheet.cell_mut((1, 1)).set_value_string("Item");
        sheet.cell_mut((2, 1)).set_value_string("Cost");
        sheet.cell_mut((1, 2)).set_value_string("Coffee");
        sheet.cell_mut((2, 2)).set_value_number(5.5);
        sheet.cell_mut((1, 3)).set_value_string("Total");
        sheet.cell_mut((2, 3)).set_formula("SUM(B2:B2)");
        umya_spreadsheet::writer::xlsx::write(&wb, &p).unwrap();

        let book = read_sheet(&p).unwrap();
        assert!(book.writable);
        assert_eq!(book.sheets[0].name, "Budget");
        assert_eq!(
            book.sheets[0]
                .cells
                .iter()
                .find(|c| c.r == 2 && c.c == 1)
                .unwrap()
                .formula
                .as_deref(),
            Some("SUM(B2:B2)")
        );

        write_sheet(
            &p,
            &[SheetEdit {
                sheet: "Budget".into(),
                r: 1,
                c: 1,
                value: "12.25".into(),
            }],
        )
        .unwrap();

        let updated = read_sheet(&p).unwrap();
        let cells = &updated.sheets[0].cells;
        assert_eq!(cells.iter().find(|c| c.r == 1 && c.c == 1).unwrap().value, "12.25");
        assert_eq!(
            cells.iter().find(|c| c.r == 2 && c.c == 1).unwrap().formula.as_deref(),
            Some("SUM(B2:B2)")
        );
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn strict_number_preserves_leading_zeros() {
        assert_eq!(parse_strict_number("42.5"), Some(42.5));
        assert_eq!(parse_strict_number("0"), Some(0.0));
        assert_eq!(parse_strict_number("0.5"), Some(0.5));
        assert_eq!(parse_strict_number("00123"), None);
        assert_eq!(parse_strict_number("NaN"), None);
    }
}
