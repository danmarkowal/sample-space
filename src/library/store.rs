//! The library on disk: one entry per file with everything the analysis found, so that nothing is
//! ever analysed twice, plus what the user did with each sample.

use std::collections::HashMap;
use std::path::Path;

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::analysis::{ANALYSIS_VERSION, Descriptors};
use crate::classify::taxonomy::Kind;
use crate::index::layout::Point;

const ENTRIES: TableDefinition<&str, &[u8]> = TableDefinition::new("entries");
const MARKS: TableDefinition<&str, &[u8]> = TableDefinition::new("marks");
const PLACES: TableDefinition<&str, &[u8]> = TableDefinition::new("places");
const SETTINGS: TableDefinition<&str, &str> = TableDefinition::new("settings");

/// Enough to notice that a file changed without reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    /// Seconds since 1970.
    pub modified: i64,
    /// The version of the analysis.
    pub version: u32,
}

impl Stamp {
    pub fn of(metadata: &std::fs::Metadata) -> Self {
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_secs() as i64);
        Stamp { size: metadata.len(), modified, version: ANALYSIS_VERSION }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Measured {
    pub descriptors: Descriptors,
    #[serde(with = "crate::halved")]
    pub features: Vec<f32>,
    pub wave: Vec<u8>,
    pub fingerprint: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub stamp: Stamp,
    /// `None` for files that can't be read, so they aren't tried again every time.
    pub measured: Option<Measured>,
}

/// What the user did with a sample. Kept apart from the entries, so it survives a new analysis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    pub favourite: bool,
    pub plays: u32,
    /// The type the user gave it.
    pub kind: Option<Kind>,
}

pub struct Store {
    database: Database,
}

pub type StoreError = Box<dyn std::error::Error + Send + Sync>;

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let database = Database::create(path)?;
        let transaction = database.begin_write()?;
        transaction.open_table(ENTRIES)?;
        transaction.open_table(MARKS)?;
        transaction.open_table(PLACES)?;
        transaction.open_table(SETTINGS)?;
        transaction.commit()?;
        Ok(Self { database })
    }

    /// Every readable entry. Ones an older or newer version wrote differently are skipped, and
    /// their files get analysed again.
    pub fn entries(&self) -> Result<Vec<(String, Entry)>, StoreError> {
        use rayon::prelude::*;
        let table = self.database.begin_read()?.open_table(ENTRIES)?;
        let mut raw = Vec::new();
        for row in table.iter()? {
            let (path, bytes) = row?;
            raw.push((path.value().to_owned(), bytes.value().to_vec()));
        }
        Ok(raw
            .into_par_iter()
            .filter_map(|(path, bytes)| Some((path, postcard::from_bytes(&bytes).ok()?)))
            .collect())
    }

    /// The entries of these paths, as far as there are any.
    pub fn some_entries<'a>(&self, paths: impl Iterator<Item = &'a str>) -> Result<HashMap<String, Entry>, StoreError> {
        let table = self.database.begin_read()?.open_table(ENTRIES)?;
        let mut entries = HashMap::new();
        for path in paths {
            if let Some(entry) = table.get(path)?.and_then(|bytes| postcard::from_bytes(bytes.value()).ok()) {
                entries.insert(path.to_owned(), entry);
            }
        }
        Ok(entries)
    }

    /// Everything known about the first path of each pair belongs to the second one from now on.
    pub fn move_entries(&self, pairs: &[(String, String)]) -> Result<(), StoreError> {
        let transaction = self.database.begin_write()?;
        for table in [ENTRIES, MARKS, PLACES] {
            let mut table = transaction.open_table(table)?;
            for (from, to) in pairs {
                let value = table.remove(from.as_str())?.map(|bytes| bytes.value().to_vec());
                if let Some(value) = value {
                    table.insert(to.as_str(), value.as_slice())?;
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn put_entries(&self, entries: &[(String, Entry)]) -> Result<(), StoreError> {
        self.put(ENTRIES, entries.iter().map(|(path, entry)| (path.as_str(), entry)))
    }

    pub fn remove_entries(&self, paths: &[String]) -> Result<(), StoreError> {
        let transaction = self.database.begin_write()?;
        {
            let mut entries = transaction.open_table(ENTRIES)?;
            let mut places = transaction.open_table(PLACES)?;
            for path in paths {
                entries.remove(path.as_str())?;
                places.remove(path.as_str())?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn marks(&self) -> Result<HashMap<String, Marks>, StoreError> {
        self.all(MARKS)
    }

    pub fn put_marks(&self, marks: &[(String, Marks)]) -> Result<(), StoreError> {
        self.put(MARKS, marks.iter().map(|(path, marks)| (path.as_str(), marks)))
    }

    /// Where the layout put each sample, and how rare it is.
    pub fn places(&self) -> Result<HashMap<String, (Point, f32)>, StoreError> {
        self.all(PLACES)
    }

    pub fn put_places(&self, places: &[(String, (Point, f32))]) -> Result<(), StoreError> {
        self.put(PLACES, places.iter().map(|(path, place)| (path.as_str(), place)))
    }

    /// Forgets the places when another model worked them out: they don't fit in with this one's.
    pub fn use_model(&self, mark: u64) -> Result<(), StoreError> {
        if self.setting("model") == Some(mark) {
            return Ok(());
        }
        let transaction = self.database.begin_write()?;
        transaction.delete_table(PLACES)?;
        transaction.open_table(PLACES)?;
        transaction.open_table(SETTINGS)?.insert("model", serde_json::to_string(&mark)?.as_str())?;
        transaction.commit()?;
        Ok(())
    }

    pub fn setting<T: for<'a> Deserialize<'a>>(&self, name: &str) -> Option<T> {
        let table = self.database.begin_read().ok()?.open_table(SETTINGS).ok()?;
        let text = table.get(name).ok()??;
        serde_json::from_str(text.value()).ok()
    }

    pub fn put_setting<T: Serialize>(&self, name: &str, value: &T) -> Result<(), StoreError> {
        let text = serde_json::to_string(value)?;
        let transaction = self.database.begin_write()?;
        transaction.open_table(SETTINGS)?.insert(name, text.as_str())?;
        transaction.commit()?;
        Ok(())
    }

    fn all<T: for<'a> Deserialize<'a>>(&self, table: TableDefinition<&str, &[u8]>) -> Result<HashMap<String, T>, StoreError> {
        let table = self.database.begin_read()?.open_table(table)?;
        let mut all = HashMap::new();
        for row in table.iter()? {
            let (path, bytes) = row?;
            if let Ok(value) = postcard::from_bytes(bytes.value()) {
                all.insert(path.value().to_owned(), value);
            }
        }
        Ok(all)
    }

    fn put<'a, T: Serialize + 'a>(
        &self,
        table: TableDefinition<&str, &[u8]>,
        rows: impl Iterator<Item = (&'a str, &'a T)>,
    ) -> Result<(), StoreError> {
        let transaction = self.database.begin_write()?;
        {
            let mut table = transaction.open_table(table)?;
            for (path, value) in rows {
                table.insert(path, postcard::to_stdvec(value)?.as_slice())?;
            }
        }
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_model_starts_with_a_new_map() {
        let folder = std::env::temp_dir().join(format!("sample-space-store-{}", std::process::id()));
        let store = Store::open(&folder.join("library.redb")).unwrap();
        store.use_model(1).unwrap();
        store.put_places(&[("a.wav".to_owned(), ([0.5, 0.25], 0.1))]).unwrap();
        store.put_marks(&[("a.wav".to_owned(), Marks { favourite: true, ..Marks::default() })]).unwrap();
        store.use_model(1).unwrap();
        assert_eq!(store.places().unwrap().len(), 1);
        store.use_model(2).unwrap();
        assert!(store.places().unwrap().is_empty());
        assert!(store.marks().unwrap()["a.wav"].favourite, "what the user did stays");
        drop(store);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn numbers_survive_being_halved() {
        #[derive(Serialize, Deserialize)]
        struct Numbers(#[serde(with = "crate::halved")] Vec<f32>);
        let numbers = vec![0.0, 1.0, -3.7, 1234.5, -1e-5, 80.0];
        let back: Numbers = postcard::from_bytes(&postcard::to_stdvec(&Numbers(numbers.clone())).unwrap()).unwrap();
        assert!(numbers.iter().zip(&back.0).all(|(a, b)| (a - b).abs() <= a.abs() * 0.004), "{:?}", back.0);
    }
}
