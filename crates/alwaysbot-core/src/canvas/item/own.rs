//! Lists AlwaysBot keeps for items: what the user logged with a tap, and
//! the cards of their own kanban boards. Each is a CSV file in `lists/` in
//! AlwaysBot's folder, which any spreadsheet opens and the user may change
//! by hand.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Local};
use serde_json::{json, Value};

use super::data;
use crate::canvas::cut;

/// The folder of the lists.
pub const FOLDER: &str = "lists";
/// The largest list, in bytes.
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_CELL: usize = 500;
/// The columns of a log and of a kanban board.
pub const LOG: &[&str] = &["id", "when", "what", "amount"];
pub const CARDS: &[&str] = &["id", "card", "lane", "added"];
/// Said when a change comes for a row that is not there.
const GONE: &str = "That entry is gone.";

/// One change at a time.
static BUSY: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq)]
struct Table {
    by: char,
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
}

/// Whether `list` can be the name of a list, which is also its file's.
pub fn valid(list: &str) -> bool {
    let reserved = ["con", "prn", "aux", "nul"].contains(&list)
        || (list.len() == 4 && (list.starts_with("com") || list.starts_with("lpt")));
    (1..=40).contains(&list.len())
        && list
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && list.bytes().any(|b| b != b'-')
        && !reserved
}

/// A list's name made from any words.
pub fn named(words: &str) -> String {
    let mut name = String::new();
    for c in words.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(34);
    let name = name.trim_matches('-');
    match valid(name) {
        true => name.to_string(),
        false => format!("list{}{name}", if name.is_empty() { "" } else { "-" }),
    }
}

pub fn path(home: &Path, list: &str) -> PathBuf {
    home.join(FOLDER).join(list).with_extension("csv")
}

fn failed(e: &std::io::Error) -> String {
    format!("The list could not be saved: {e}")
}

impl Table {
    /// The list, empty when there is no file yet. One that cannot be read
    /// is an error, so that nothing is written over it.
    fn load(home: &Path, list: &str) -> Result<Option<Table>, String> {
        if !valid(list) {
            return Err("That list has no proper name.".to_string());
        }
        let bytes = match std::fs::read(path(home, list)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("The list {list} could not be read: {e}")),
        };
        Ok(Table::read(&crate::canvas::text_of(&bytes)))
    }

    fn read(text: &str) -> Option<Table> {
        let text = text.trim_start_matches('\u{feff}');
        let head = text.lines().next()?;
        // A spreadsheet may have saved it with others.
        let by = [',', ';', '\t']
            .into_iter()
            .max_by_key(|by| (head.matches(*by).count(), *by == ','))?;
        let mut rows = data::split(text, by).into_iter();
        let columns: Vec<String> = rows.next()?.iter().map(|n| n.trim().to_string()).collect();
        if columns.iter().all(String::is_empty) {
            return None;
        }
        let width = columns.len();
        let mut table = Table {
            by,
            columns,
            rows: rows
                .filter(|row| row.iter().any(|cell| !cell.trim().is_empty()))
                .map(|mut row| {
                    row.resize(width, String::new());
                    row
                })
                .collect(),
        };
        table.number();
        Some(table)
    }

    fn column(&mut self, name: &str) -> usize {
        let there = self
            .columns
            .iter()
            .position(|column| column.eq_ignore_ascii_case(name));
        there.unwrap_or_else(|| {
            self.columns.push(name.to_string());
            self.rows.iter_mut().for_each(|row| row.push(String::new()));
            self.columns.len() - 1
        })
    }

    /// Gives every row a number of its own: ones typed by hand may have
    /// none, or one that is there already.
    fn number(&mut self) {
        let at = self.column("id");
        let mut used = std::collections::BTreeSet::new();
        let mut next = self.next(at);
        for row in &mut self.rows {
            let id = row[at].trim().to_string();
            if id.is_empty() || used.contains(&id) {
                row[at] = next.to_string();
                next += 1;
            } else {
                row[at].clone_from(&id);
            }
            used.insert(row[at].clone());
        }
    }

    fn next(&self, at: usize) -> u64 {
        let ids = self
            .rows
            .iter()
            .filter_map(|row| row[at].trim().parse().ok());
        ids.max().map_or(1, |n: u64| n.saturating_add(1))
    }

    fn row(&mut self, id: &str) -> Result<usize, String> {
        let at = self.column("id");
        let row = self.rows.iter().position(|row| row[at] == id);
        row.ok_or_else(|| GONE.to_string())
    }

    fn text(&self) -> String {
        let cell = |cell: &String| {
            let special = [self.by, '"', '\n', '\r'];
            match cell.contains(special) || cell.trim() != cell {
                true => format!("\"{}\"", cell.replace('"', "\"\"")),
                false => cell.clone(),
            }
        };
        let mut text = String::new();
        for row in std::iter::once(&self.columns).chain(&self.rows) {
            let cells: Vec<String> = row.iter().map(cell).collect();
            text.push_str(&cells.join(&self.by.to_string()));
            text.push('\n');
        }
        text
    }

    fn save(&self, home: &Path, list: &str) -> Result<(), String> {
        let text = self.text();
        if text.len() > MAX_BYTES {
            return Err("This list is full.".to_string());
        }
        crate::private::create_folder(&home.join(FOLDER)).map_err(|e| failed(&e))?;
        let path = path(home, list);
        let partial = path.with_extension("partial");
        crate::private::write(&partial, text).map_err(|e| failed(&e))?;
        std::fs::rename(&partial, &path).map_err(|e| failed(&e))
    }
}

/// Changes a list, which starts with `columns` when it is new.
fn change<T>(
    home: &Path,
    list: &str,
    columns: &[&str],
    work: impl FnOnce(&mut Table) -> Result<T, String>,
) -> Result<T, String> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let mut table = Table::load(home, list)?.unwrap_or_else(|| Table {
        by: ',',
        columns: columns.iter().map(|c| (*c).to_string()).collect(),
        rows: Vec::new(),
    });
    let done = work(&mut table)?;
    table.save(home, list)?;
    Ok(done)
}

/// The rows as records. One with a `when` also has its `day`.
pub fn read(home: &Path, list: &str) -> Result<Value, String> {
    let Some(table) = Table::load(home, list)? else {
        return Ok(json!([]));
    };
    let records = table.rows.iter().map(|row| {
        let mut record = data::Record::new();
        for (name, cell) in table.columns.iter().zip(row) {
            let cell = cell.trim();
            let value = match data::number_in(cell).filter(|_| name == "amount") {
                Some(n) => json!(n),
                None => json!(cell),
            };
            record.insert(name.clone(), value);
        }
        let day = record.get("when").and_then(data::moment);
        if let Some((at, _)) = day {
            let day = at.format("%Y-%m-%d").to_string();
            record.entry("day").or_insert(json!(day));
        }
        Value::Object(record)
    });
    Ok(Value::Array(records.collect()))
}

/// Adds a row at the end.
pub fn add(
    home: &Path,
    list: &str,
    columns: &[&str],
    values: &[(&str, &str)],
) -> Result<(), String> {
    change(home, list, columns, |table| {
        let id = table.column("id");
        let next = table.next(id).to_string();
        let mut row = vec![String::new(); table.columns.len()];
        row[id] = next;
        table.rows.push(row);
        for (name, value) in values {
            let at = table.column(name);
            let value = crate::text::clean_controls(value).replace(['\n', '\r', '\t'], " ");
            if let Some(row) = table.rows.last_mut() {
                row[at] = cut(value.trim(), MAX_CELL);
            }
        }
        Ok(())
    })
}

/// Notes something that happened now.
pub fn log(
    home: &Path,
    list: &str,
    what: &str,
    amount: &str,
    now: DateTime<Local>,
) -> Result<(), String> {
    let when = now.format("%Y-%m-%d %H:%M").to_string();
    let values = [("when", when.as_str()), ("what", what), ("amount", amount)];
    add(home, list, LOG, &values)
}

pub fn remove(home: &Path, list: &str, id: &str) -> Result<(), String> {
    change(home, list, LOG, |table| {
        let row = table.row(id)?;
        table.rows.remove(row);
        Ok(())
    })
}

/// Sets `column` of a row, and puts it in front of the row `before`, or
/// last.
pub fn place(
    home: &Path,
    list: &str,
    id: &str,
    (column, value): (&str, &str),
    before: Option<&str>,
) -> Result<(), String> {
    change(home, list, CARDS, |table| {
        let at = table.column(column);
        let from = table.row(id)?;
        let mut row = table.rows.remove(from);
        row[at] = cut(value.trim(), MAX_CELL);
        let to = before.and_then(|before| table.row(before).ok());
        table.rows.insert(to.unwrap_or(table.rows.len()), row);
        Ok(())
    })
}

/// Removes rows that mention something, for forgetting. Returns how many
/// there are.
pub fn redact_in(home: &Path, apply: bool, mentioned: impl Fn(&str) -> bool) -> usize {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let mut found = 0;
    let files = std::fs::read_dir(home.join(FOLDER)).into_iter().flatten();
    for path in files.flatten().map(|entry| entry.path()) {
        let list = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if path.extension().is_none_or(|e| e != "csv") {
            continue;
        }
        let Ok(Some(mut table)) = Table::load(home, list) else {
            continue;
        };
        let before = table.rows.len();
        table.rows.retain(|row| !mentioned(&row.join(" ")));
        let gone = before - table.rows.len();
        found += gone;
        if gone > 0 && apply {
            let _ = table.save(home, list);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn noon() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap()
    }

    #[test]
    fn a_log_is_a_file_a_spreadsheet_opens() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert_eq!(read(home, "spending").unwrap(), json!([]));
        log(home, "spending", "Lunch, with \"Sam\"", "12.50", noon()).unwrap();
        log(home, "spending", "Bus\nticket", "3", noon()).unwrap();
        let text = std::fs::read_to_string(path(home, "spending")).unwrap();
        assert_eq!(
            text,
            "id,when,what,amount\n1,2026-12-29 12:00,\"Lunch, with \"\"Sam\"\"\",12.50\n\
             2,2026-12-29 12:00,Bus ticket,3\n"
        );
        let rows = read(home, "spending").unwrap();
        assert_eq!(rows[0]["what"], "Lunch, with \"Sam\"");
        assert_eq!(rows[0]["amount"], 12.5);
        assert_eq!(rows[0]["day"], "2026-12-29");
        remove(home, "spending", "1").unwrap();
        assert_eq!(read(home, "spending").unwrap().as_array().unwrap().len(), 1);
        assert!(remove(home, "spending", "1").is_err());
    }

    #[test]
    fn what_was_typed_by_hand_stays() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        std::fs::create_dir(home.join(FOLDER)).unwrap();
        let by_hand = "\u{feff}Card;Lane;Color\nPaint;To do;red\n\nCall;Doing;\n";
        std::fs::write(path(home, "house"), by_hand).unwrap();
        place(home, "house", "1", ("Lane", "Doing"), None).unwrap();
        let text = std::fs::read_to_string(path(home, "house")).unwrap();
        assert_eq!(
            text,
            "Card;Lane;Color;id\nCall;Doing;;2\nPaint;Doing;red;1\n"
        );
        place(home, "house", "1", ("Lane", "Done"), Some("2")).unwrap();
        let rows = read(home, "house").unwrap();
        assert_eq!(
            (&rows[0]["Card"], &rows[0]["Lane"]),
            (&json!("Paint"), &json!("Done"))
        );
    }

    #[test]
    fn a_name_cannot_leave_the_folder() {
        for name in ["", "../x", "a/b", "A", "con", "com1", "---", "a.b"] {
            assert!(!valid(name), "{name}");
            assert!(add(Path::new("/nowhere"), name, LOG, &[]).is_err());
            assert!(valid(&named(name)), "{name} as {}", named(name));
        }
        assert_eq!(named("My Expenses!"), "my-expenses");
    }

    #[test]
    fn forgetting_takes_only_the_rows_that_mention_it() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        for what in ["Lunch with Sam", "Bus"] {
            log(home, "spending", what, "3", noon()).unwrap();
        }
        let sam = |text: &str| text.contains("Sam");
        assert_eq!(redact_in(home, false, sam), 1);
        assert_eq!(redact_in(home, true, sam), 1);
        assert_eq!(redact_in(home, true, sam), 0);
        assert_eq!(read(home, "spending").unwrap()[0]["what"], "Bus");
    }
}
