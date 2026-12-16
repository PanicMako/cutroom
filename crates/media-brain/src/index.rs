use super::{
    Bin, Library, Line, Media, Transcriber, hash, kind,
    library::{analyze, sidecar, token},
};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};

const SCHEMA: &str = "analysis-4";
const DIMS: usize = 384;
#[derive(Clone, Debug)]
pub struct Options {
    pub model: String,
    pub language: Option<String>,
    pub workers: usize,
    pub semantic: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            model: crate::Speech::default().model().into(),
            language: None,
            workers: std::thread::available_parallelism()
                .map(|n| n.get() / 3)
                .unwrap_or(1)
                .clamp(1, 4),
            semantic: false,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub name: String,
    pub done: usize,
    pub total: usize,
    pub cached: bool,
}
pub struct Index {
    db: Connection,
    root: PathBuf,
}

fn connect(path: &Path) -> Result<Connection> {
    static VEC: OnceLock<bool> = OnceLock::new();
    let loaded =
        VEC.get_or_init(|| {
            // SAFETY: sqlite-vec exports the SQLite C extension entry point with
            // sqlite3_auto_extension's ABI. The binding erases its arguments.
            unsafe {
                let entry = std::mem::transmute::<
                    *const (),
                    rusqlite::auto_extension::RawAutoExtension,
                >(sqlite_vec::sqlite3_vec_init as *const ());
                rusqlite::auto_extension::register_auto_extension(entry).is_ok()
            }
        });
    ensure!(
        *loaded,
        "Vector search could not start. Repair the installation."
    );
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(30))?;
    Ok(db)
}

/// Older projects treated vowel marks as word boundaries, so e.g. a search
/// for का also found की. Rebuild the tokenizer atomically, keeping word times
/// and the rest of the index intact. No decoding or inference is needed.
fn migrate_words(db: &mut Connection) -> Result<()> {
    let version =
        |conn: &Connection| conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0));
    if version(db)? > 0 {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if version(&tx)? == 0 {
        let existing = tx.table_exists(None, "words")?;
        if existing {
            tx.execute_batch("ALTER TABLE words RENAME TO words_legacy;")?;
        }
        tx.execute_batch(
            "CREATE VIRTUAL TABLE words USING fts5(
                text, media_id UNINDEXED, start UNINDEXED, end UNINDEXED,
                tokenize='unicode61 remove_diacritics 2 categories ''L* N* Co Mn Mc Me''');",
        )?;
        if existing {
            tx.execute_batch(
                "INSERT INTO words (rowid, text, media_id, start, end)
                 SELECT rowid, text, media_id, start, end FROM words_legacy;
                 DROP TABLE words_legacy;",
            )?;
        }
        tx.pragma_update(None, "user_version", 1)?;
    }
    tx.commit()?;
    Ok(())
}

#[test]
fn legacy_word_index_keeps_timings_and_distinguishes_vowel_signs() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(
        "CREATE VIRTUAL TABLE words USING fts5(text, media_id UNINDEXED, start UNINDEXED, end UNINDEXED, tokenize='unicode61 remove_diacritics 2');
         INSERT INTO words VALUES ('का', 'first', 0.2, 0.6), ('की', 'second', 1.3, 1.9), ('CAFÉ', 'third', 2.2, 2.4);",
    )?;
    let find = |db: &Connection, word: &str| -> Result<Vec<(String, f64, f64)>> {
        let mut query = db.prepare("SELECT media_id, start, end FROM words WHERE words MATCH ?")?;
        Ok(query
            .query_map([format!("\"{word}\"*")], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    };
    assert_eq!(find(&db, "का")?.len(), 2);
    migrate_words(&mut db)?;
    migrate_words(&mut db)?;
    assert_eq!(find(&db, "का")?, vec![("first".into(), 0.2, 0.6)]);
    assert_eq!(find(&db, "की")?, vec![("second".into(), 1.3, 1.9)]);
    assert_eq!(find(&db, "cafe")?, vec![("third".into(), 2.2, 2.4)]);
    Ok(())
}
fn excluded(path: &Path) -> bool {
    let file = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    file.starts_with('.') || file.ends_with(".cutroom")
}
pub fn sources(input: &Path) -> Result<Vec<PathBuf>> {
    ensure!(
        super::can_import(input),
        "Choose a folder of original footage. Add references in the Style Library."
    );
    collect_sources(input, false)
}
/// Only the style analyzer accepts a reference folder as the root.
pub fn reference_sources(input: &Path) -> Result<Vec<PathBuf>> {
    collect_sources(input, true)
}
fn collect_sources(input: &Path, references: bool) -> Result<Vec<PathBuf>> {
    ensure!(input.is_dir(), "Choose a folder containing local footage.");
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(input).into_iter().filter_entry(|e| {
        e.depth() == 0 || (!excluded(e.path()) && (references || !super::reference_path(e.path())))
    }) {
        let entry = entry?;
        let path = entry.path();
        if kind(path).is_some()
            && path.is_file()
            && (references || !entry.path_is_symlink() || super::can_import(path))
        {
            files.push(path.to_owned());
        }
    }
    files.sort();
    Ok(files)
}

fn vector(text: &str, semantic: bool) -> Result<Vec<u8>> {
    // A deterministic, offline n-gram index remains available without a language model.
    let values = if semantic {
        bert(text)?
    } else {
        let mut v = vec![0f32; DIMS];
        for word in text.split_whitespace().map(token).filter(|w| !w.is_empty()) {
            let mut add = |s: &[u8], weight: f32| {
                let hash = s.iter().fold(2166136261_u32, |h, &b| {
                    (h ^ b as u32).wrapping_mul(16777619)
                });
                v[hash as usize % DIMS] += weight;
            };
            add(word.as_bytes(), 1.);
            for gram in word.as_bytes().windows(3) {
                add(gram, 0.22);
            }
        }
        v
    };
    ensure!(
        values.len() == DIMS,
        "This embedding model is incompatible. Rebuild the index."
    );
    Ok(values.iter().flat_map(|v| v.to_le_bytes()).collect())
}
#[cfg(feature = "semantic")]
fn bert(text: &str) -> Result<Vec<f32>> {
    use candle_core::{DType, Device};
    use fastembed::BertTextEmbedding;
    static BERT: Mutex<Option<BertTextEmbedding>> = Mutex::new(None);
    let mut model = BERT
        .lock()
        .map_err(|_| anyhow::anyhow!("Restart the embedding service."))?;
    if model.is_none() {
        *model = Some(BertTextEmbedding::from_hf(
            "BAAI/bge-small-en-v1.5",
            &Device::Cpu,
            DType::F32,
            256,
        )?);
    }
    let mut v = model.as_ref().unwrap().embed(&[text])?;
    v.pop().context("No embedding was returned")
}
#[cfg(not(feature = "semantic"))]
fn bert(_: &str) -> Result<Vec<f32>> {
    anyhow::bail!("Enable the semantic feature to use local BERT search.")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hit {
    pub media_id: String,
    pub at: f64,
    pub text: String,
    pub distance: f64,
}
#[derive(Clone, Debug)]
struct Input {
    path: PathBuf,
    sha: String,
    key: String,
    id: String,
}
impl Index {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root.join("proxies"))?;
        let root = root.canonicalize()?;
        let mut db = connect(&root.join("index.sqlite"))?;
        db.execute_batch(include_str!("index.sql"))?;
        migrate_words(&mut db)?;
        Ok(Self { db, root })
    }
    pub fn scan(
        &mut self,
        input: &Path,
        options: &Options,
        progress: impl Fn(Progress) + Sync,
    ) -> Result<Library> {
        ensure!(
            !super::reference_path(input),
            "Use the Style Library to measure references."
        );
        let input = input.canonicalize()?;
        ensure!(
            input != self.root,
            "Import originals from the media folder. Choose a separate folder for the index."
        );
        let files = sources(&input)?;
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(options.workers.clamp(1, 8))
            .build()?;
        let captions_only = options.model == crate::Speech::Sidecars.model();
        let language = options.language.as_deref();
        ensure!(
            !captions_only || language.is_none(),
            "Choose a speech model to specify a language."
        );
        let transcriber = (!captions_only)
            .then(|| Transcriber::new(&options.model).with_language(language))
            .transpose()?;
        let model_key = if !captions_only && Path::new(&options.model).is_file() {
            hash(Path::new(&options.model))?
        } else {
            options.model.clone()
        };
        let inputs = pool.install(|| {
            files
                .par_iter()
                .map(|path| -> Result<Input> {
                    let sha = hash(path)?;
                    let subtitle = sidecar(path)
                        .map(|p| hash(&p))
                        .transpose()?
                        .unwrap_or_default();
                    let mut key = format!("{SCHEMA}:{sha}:{subtitle}:{model_key}");
                    if let Some(lang) = language {
                        key.push(':');
                        key.push_str(lang);
                    }
                    let id = hex::encode(Sha256::digest(
                        path.strip_prefix(&input)?
                            .to_string_lossy()
                            .replace('\\', "/")
                            .as_bytes(),
                    ))[..20]
                        .to_owned();
                    Ok(Input {
                        path: path.clone(),
                        sha,
                        key,
                        id,
                    })
                })
                .collect::<Result<Vec<_>>>()
        })?;
        // Serialize work on identical source bytes. The first worker publishes
        // a durable cache entry before the next occurrence can reuse its frames.
        let mut groups = BTreeMap::<String, Vec<Input>>::new();
        for file in inputs {
            groups.entry(file.sha.clone()).or_default().push(file);
        }
        let root = &self.root;
        let count = Mutex::new(0);
        let groups = groups.into_values().collect::<Vec<_>>();
        let batches = pool.install(|| {
            groups
                .into_par_iter()
                .map(|group| -> Result<Vec<Media>> {
                    let db = connect(&root.join("index.sqlite"))?;
                    let mut group_media = Vec::new();
                    for file in group {
                        let cached: Option<String> = db
                            .query_row(
                                "SELECT analysis FROM cache WHERE key=?1",
                                [&file.key],
                                |row| row.get(0),
                            )
                            .optional()?;
                        let cached = cached
                            .and_then(|s| serde_json::from_str::<Media>(&s).ok())
                            .filter(|m| {
                                m.frames.iter().all(|f| f.path.is_file())
                                    && m.proxy.as_ref().is_none_or(|p| p.is_file())
                            });
                        let reused = cached.is_some();
                        let m = if let Some(mut old) = cached {
                            old.path = file.path;
                            old.id = file.id;
                            old
                        } else {
                            let m =
                                analyze(&file.path, root, &file.id, file.sha, transcriber.as_ref())
                                    .with_context(|| {
                                        format!(
                                            "Analyzing {}",
                                            file.path
                                                .file_name()
                                                .unwrap_or_default()
                                                .to_string_lossy()
                                        )
                                    })?;
                            db.execute(
                                "INSERT OR REPLACE INTO cache(key,analysis) VALUES(?1,?2)",
                                params![file.key, serde_json::to_string(&m)?],
                            )?;
                            m
                        };
                        let mut done = count.lock().unwrap();
                        *done += 1;
                        progress(Progress {
                            name: m.name().into(),
                            done: *done,
                            total: files.len(),
                            cached: reused,
                        });
                        group_media.push(m);
                    }
                    Ok(group_media)
                })
                .collect::<Result<Vec<_>>>()
        })?;
        let mut library = Library {
            media: batches.into_iter().flatten().collect(),
            lines: vec![],
        };
        library.media.sort_by(|a, b| a.path.cmp(&b.path));
        library.flag_duplicates();
        let script = input.join("script.md");
        if script.is_file() {
            library.set_script(&fs::read_to_string(script)?)
        }
        self.store(&library, options.semantic)?;
        Ok(library)
    }

    pub fn store(&mut self, lib: &Library, semantic: bool) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute_batch("DELETE FROM media; DELETE FROM shots; DELETE FROM segments; DELETE FROM words; DELETE FROM embeddings;
            DELETE FROM flags; DELETE FROM beats; DELETE FROM frames; DELETE FROM descriptions; DELETE FROM script_lines;")?;
        tx.execute(
            "INSERT OR REPLACE INTO settings VALUES ('semantic', ?1)",
            [semantic],
        )?;
        for m in &lib.media {
            let id = &m.id;
            let name = m.name();
            tx.execute(
                "INSERT INTO media VALUES (?,?,?,?,?,?)",
                params![
                    id,
                    m.path.to_string_lossy(),
                    m.sha256,
                    serde_json::to_value(m.bin)?.as_str(),
                    m.probe.duration,
                    serde_json::to_string(m)?
                ],
            )?;
            for s in m.shots() {
                tx.execute(
                    "INSERT INTO shots VALUES(?,?,?)",
                    params![id, s.start, s.end],
                )?;
            }
            for w in &m.words {
                tx.execute(
                    "INSERT INTO words(text,media_id,start,end) VALUES(?,?,?,?)",
                    params![w.text, id, w.start, w.end],
                )?;
            }
            let segment = |start: f64, end: f64, text: String| -> Result<()> {
                tx.execute(
                    "INSERT INTO segments(media_id,start,end,text) VALUES (?,?,?,?)",
                    params![id, start, end, text],
                )?;
                let row = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO embeddings(rowid,embedding) VALUES (?,?)",
                    params![row, vector(&text, semantic)?],
                )?;
                Ok(())
            };
            segment(0., m.probe.duration, format!("{} {}", name, m.description))?;
            for chunk in m.words.chunks(24) {
                segment(
                    chunk[0].start,
                    chunk.last().unwrap().end,
                    chunk
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                )?;
            }
            tx.execute(
                "INSERT INTO descriptions VALUES(?,?)",
                params![id, m.description],
            )?;
            for flag in &m.flags {
                tx.execute("INSERT INTO flags VALUES(?,?)", params![id, flag])?;
            }
            for beat in &m.audio.beats {
                tx.execute("INSERT INTO beats VALUES(?,?)", params![id, beat])?;
            }
            for f in &m.frames {
                tx.execute(
                    "INSERT INTO frames VALUES(?,?,?)",
                    params![id, f.at, f.path.to_string_lossy()],
                )?;
            }
        }
        Self::write_lines(&tx, lib)?;
        tx.commit()?;
        Ok(())
    }
    /// Preserve transcripts and semantic embeddings when only the script changes.
    pub fn replace_script(&mut self, lib: &Library) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM script_lines", [])?;
        Self::write_lines(&tx, lib)?;
        tx.commit()?;
        Ok(())
    }
    fn write_lines(tx: &rusqlite::Transaction<'_>, lib: &Library) -> Result<()> {
        for l in &lib.lines {
            tx.execute(
                "INSERT INTO script_lines VALUES(?,?,?)",
                params![
                    i64::try_from(l.number)?,
                    l.text,
                    serde_json::to_string(&l.matches)?
                ],
            )?;
        }
        Ok(())
    }
    pub fn load(&self) -> Result<Library> {
        let mut lib = Library::default();
        let mut media = self
            .db
            .prepare("SELECT analysis FROM media ORDER BY path")?;
        for row in media.query_map([], |r| r.get::<_, String>(0))? {
            lib.media.push(serde_json::from_str(&row?)?)
        }
        let mut lines = self
            .db
            .prepare("SELECT number,text,coverage FROM script_lines ORDER BY number")?;
        for row in lines.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get::<_, String>(2)?))
        })? {
            let (number, text, data) = row?;
            lib.lines.push(Line {
                number: usize::try_from(number)?,
                text,
                matches: serde_json::from_str(&data)?,
            });
        }
        Ok(lib)
    }

    pub fn search(&self, query: &str, kinds: &[Bin]) -> Result<Vec<Hit>> {
        let parts = query
            .split_whitespace()
            .map(token)
            .filter(|s| !s.is_empty())
            .take(32)
            .collect::<Vec<_>>();
        if parts.is_empty() {
            return Ok(vec![]);
        }
        let q = parts
            .iter()
            .map(|s| format!("\"{s}\"*"))
            .collect::<Vec<_>>()
            .join(" OR ");
        let bins = kinds
            .iter()
            .map(|&k| serde_json::to_value(k).unwrap())
            .collect::<Vec<_>>();
        let accept = |bin: &str| bins.is_empty() || bins.iter().any(|v| v == bin);
        let mut stmt=self.db.prepare("SELECT w.media_id,w.start,w.text,m.kind FROM words w JOIN media m ON m.id=w.media_id WHERE words MATCH ? ORDER BY rank,w.start LIMIT 300")?;
        let mut hits = vec![];
        let mut seen = BTreeSet::new();
        let mut rows = stmt.query([q])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if accept(&row.get::<_, String>(3)?) {
                seen.insert(id.clone());
                hits.push(Hit {
                    media_id: id,
                    at: row.get(1)?,
                    text: row.get(2)?,
                    distance: 0.,
                });
            }
        }
        let semantic = self
            .db
            .query_row("SELECT value FROM settings WHERE key='semantic'", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .as_deref()
            == Some("1");
        let mut nearest=self.db.prepare("SELECT s.media_id,s.start,s.text,e.distance,m.kind FROM embeddings e JOIN segments s ON s.id=e.rowid JOIN media m ON m.id=s.media_id WHERE e.embedding MATCH ? AND k=32 ORDER BY e.distance")?;
        let mut rows = nearest.query([vector(query, semantic)?])?;
        while let Some(row) = rows.next()? {
            let distance: f64 = row.get(3)?;
            let id: String = row.get(0)?;
            if distance < if semantic { 0.55 } else { 0.90 }
                && accept(&row.get::<_, String>(4)?)
                && seen.insert(id.clone())
            {
                hits.push(Hit {
                    media_id: id,
                    at: row.get(1)?,
                    text: row.get(2)?,
                    distance,
                });
            }
        }
        Ok(hits)
    }
}
