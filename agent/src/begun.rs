//! What the person has begun to answer on the pages of Needs You and Follow Up and has not sent. It lies beside the mail in a file of its own, so that nothing is lost when the app ends.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Nobody comes back to more than this, or to anything older.
const KEPT: usize = 200;

/// By the number of the mail, with its date: after all mail was fetched anew the number belongs to another one.
pub type Begun = HashMap<u32, (u32, String)>;

fn file(dir: &Path) -> PathBuf {
    dir.join("begun.json")
}

pub fn read(dir: &Path) -> Begun {
    let all: Option<Value> = std::fs::read(file(dir)).ok().and_then(|text| serde_json::from_slice(&text).ok());
    let number = |one: &Value, name: &str| one[name].as_u64().and_then(|n| u32::try_from(n).ok());
    all.iter().filter_map(Value::as_array).flatten().filter_map(|one| Some((number(one, "mail")?, (number(one, "date")?, one["text"].as_str()?.to_string())))).collect()
}

pub fn keep(dir: &Path, all: &Begun) -> std::io::Result<()> {
    let mut all: Vec<_> = all.iter().collect();
    all.sort_by_key(|one| std::cmp::Reverse((one.1.0, *one.0)));
    let all: Value = all.into_iter().take(KEPT).map(|(mail, (date, text))| json!({ "mail": mail, "date": date, "text": text })).collect();
    let new = file(dir).with_extension("new");
    std::fs::write(&new, all.to_string())?;
    std::fs::rename(&new, file(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_begun_is_there_again() {
        let dir = std::env::temp_dir().join(format!("postie-begun-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(read(&dir).is_empty());
        let all: Begun = (0..KEPT as u32 + 3).map(|n| (n, (100 + n, format!("Hi \"{n}\",\n\nyes.")))).collect();
        keep(&dir, &all).unwrap();
        let again = read(&dir);
        assert_eq!((again.len(), again.get(&2), again.get(&3)), (KEPT, None, all.get(&3)), "the oldest go first");
        std::fs::write(file(&dir), "broken").unwrap();
        assert!(read(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
