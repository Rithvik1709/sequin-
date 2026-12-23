use crate::value::{ResponseValue, Value};
use serde_json::{Map, Number};
use std::cmp::Ordering;

const FIRST_DAY: i64 = -719_162;
const LAST_DAY: i64 = 2_932_896;
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
];

pub fn order(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Int(a), Value::Int(b)) | (Value::Date(a), Value::Date(b)) => a.cmp(b),
        (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
        (Value::Text(a), Value::Text(b)) => a.cmp(b),
        _ => Ordering::Equal,
    }
}

pub fn day_of(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

pub fn parts_of(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

pub fn date(days: i64) -> Option<Value> {
    (FIRST_DAY..=LAST_DAY)
        .contains(&days)
        .then_some(Value::Date(days))
}

pub fn date_text(days: i64) -> String {
    let (year, month, day) = parts_of(days);
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn parse_date(text: &str) -> Result<Value, String> {
    let wrong = || format!("`{text}` is not a date such as 2026-12-23");
    let digits = text.trim();
    let shaped = digits.len() == 10
        && digits.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if !shaped {
        return Err(wrong());
    }
    let number = |range: std::ops::Range<usize>| digits[range].parse::<i64>().unwrap_or(0);
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let days = day_of(year, month, day);
    if !(1..=12).contains(&month) || parts_of(days) != (year, month, day) {
        return Err(wrong());
    }
    date(days).ok_or_else(wrong)
}

pub fn weekday(days: i64) -> &'static str {
    WEEKDAYS[days.rem_euclid(7) as usize]
}

pub fn format_date(days: i64, shape: &str) -> String {
    let (year, month, day) = parts_of(days);
    let month_name = MONTHS[(month - 1) as usize];
    let choices = [
        ("YYYY", format!("{year:04}")),
        ("MMMM", month_name.to_owned()),
        ("dddd", weekday(days).to_owned()),
        ("MMM", month_name[..3].to_owned()),
        ("ddd", weekday(days)[..3].to_owned()),
        ("MM", format!("{month:02}")),
        ("DD", format!("{day:02}")),
        ("M", month.to_string()),
        ("D", day.to_string()),
    ];
    let mut out = String::new();
    let mut rest = shape;
    while let Some(next) = rest.chars().next() {
        match choices.iter().find(|(token, _)| rest.starts_with(token)) {
            Some((token, text)) => {
                out.push_str(text);
                rest = &rest[token.len()..];
            }
            None => {
                out.push(next);
                rest = &rest[next.len_utf8()..];
            }
        }
    }
    out
}

pub fn read_csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut closed = false;
    let mut line = 1;
    let mut opened = 1;
    let mut chars = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .chars()
        .peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            line += 1;
        }
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => {
                    quoted = false;
                    closed = true;
                }
                c => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() && !closed => {
                quoted = true;
                opened = line;
            }
            ',' => {
                row.push(std::mem::take(&mut cell));
                closed = false;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                if !row.is_empty() || !cell.is_empty() || closed {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                closed = false;
            }
            _ if closed => return Err(format!("line {line} has text after a closing quote")),
            c => cell.push(c),
        }
    }
    if quoted {
        return Err(format!("the quote opened on line {opened} is never closed"));
    }
    if !row.is_empty() || !cell.is_empty() || closed {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

pub fn write_csv(rows: &[Value]) -> String {
    let mut out = String::new();
    for row in rows {
        let Value::List(cells) = row else { continue };
        let alone = cells.len() == 1;
        for (index, cell) in cells.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let text = cell.to_string();
            if text.contains([',', '"', '\n', '\r']) || (alone && text.is_empty()) {
                out.push_str(&format!("\"{}\"", text.replace('"', "\"\"")));
            } else {
                out.push_str(&text);
            }
        }
        out.push('\n');
    }
    out
}

pub fn to_json(value: &Value) -> serde_json::Value {
    use serde_json::Value as Json;
    match value {
        Value::Unit | Value::Function(_) | Value::Secret(_) | Value::Response(_) => Json::Null,
        Value::Bool(value) => Json::Bool(*value),
        Value::Int(value) => Json::Number((*value).into()),
        Value::Float(value) => Number::from_f64(*value).map_or(Json::Null, Json::Number),
        Value::Text(text) => Json::String(text.to_string()),
        Value::Date(days) => Json::String(date_text(*days)),
        Value::Json(json) => json.as_ref().clone(),
        Value::List(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Map(entries) => Json::Object(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), to_json(value)))
                .collect(),
        ),
        Value::Record(record) => Json::Object(
            record
                .fields
                .iter()
                .map(|(name, value)| (name.clone(), to_json(value)))
                .collect(),
        ),
        Value::Variant(variant) => match (variant.variant.as_str(), &variant.payload) {
            ("None", None) if variant.enum_name.is_none() => Json::Null,
            ("Some", Some(value)) if variant.enum_name.is_none() => to_json(value),
            (name, None) => Json::String(name.to_owned()),
            (name, Some(value)) => {
                let mut object = Map::new();
                object.insert(name.to_owned(), to_json(value));
                Json::Object(object)
            }
        },
    }
}

pub fn header(response: &ResponseValue, name: &str) -> Option<Value> {
    response
        .headers
        .iter()
        .find(|(found, _)| found.eq_ignore_ascii_case(name))
        .map(|(_, value)| Value::text(value.as_str()))
}
