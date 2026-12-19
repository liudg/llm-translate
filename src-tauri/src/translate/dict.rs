//! Bundled English-Chinese dictionary: ECDICT trimmed by scripts/build-dict.py.
//!
//! A single English word or short phrase is looked up here instead of being
//! sent to the model, which only ever gives one sense. The file is sorted by
//! key; only line offsets stay in memory and each probe reads one line.

use std::fs::File;
use std::os::windows::fs::FileExt;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::Serialize;

/// Longest input treated as a word or phrase.
const MAX_LEN: usize = 40;
const MAX_WORDS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sense {
    /// Part of speech ("n.", "vt.") or field ("[计]"); empty when the source has none.
    pub tag: String,
    /// Meanings joined with "；".
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictEntry {
    /// Headword shown, the base word when `note` redirects an inflected form.
    pub word: String,
    /// IPA without slashes; may be empty.
    pub phonetic: String,
    /// "went 是 go 的过去式" for an inflected form.
    pub note: Option<String>,
    pub senses: Vec<Sense>,
}

/// One line of the file.
struct Raw {
    word: String,
    phonetic: String,
    lemma: String,
    senses: Vec<Sense>,
}

struct Index {
    file: File,
    /// Start of every line, plus the file length.
    offsets: Vec<u32>,
}

pub struct Dict {
    path: PathBuf,
    index: OnceLock<Option<Index>>,
}

/// The lookup key for `text`, or `None` unless it is one English word or a
/// phrase of up to three: surrounding punctuation dropped, lowercase.
pub fn word_key(text: &str) -> Option<String> {
    let t = text.trim_matches(|c: char| {
        c.is_whitespace() || c.is_ascii_punctuation() || "\u{201c}\u{201d}\u{2018}\u{2019}\u{ff0c}\u{3002}\u{ff01}\u{ff1f}\u{ff1b}\u{ff1a}\u{3001}\u{2026}\u{ff08}\u{ff09}".contains(c)
    });
    if t.is_empty() || t.len() > MAX_LEN {
        return None;
    }
    let mut words = Vec::new();
    for w in t.split_whitespace() {
        if !w.chars().all(|c| c.is_ascii_alphabetic() || matches!(c, '\'' | '\u{2019}' | '-')) {
            return None;
        }
        words.push(w.replace('\u{2019}', "'").to_ascii_lowercase());
    }
    (words.len() <= MAX_WORDS).then(|| words.join(" "))
}

fn form_name(f: char) -> Option<&'static str> {
    Some(match f {
        'p' => "过去式",
        'd' => "过去分词",
        'i' => "现在分词",
        '3' => "第三人称单数",
        'r' => "比较级",
        't' => "最高级",
        's' => "复数",
        _ => return None,
    })
}

fn parse_senses(s: &str) -> Vec<Sense> {
    s.split('\x1f')
        .filter_map(|sense| {
            let (tag, text) = sense.split_once('\x1e')?;
            Some(Sense { tag: tag.to_string(), text: text.to_string() })
        })
        .collect()
}

fn parse_line(line: &str) -> Option<(&str, Raw)> {
    let mut f = line.split('\t');
    let key = f.next()?;
    let raw = Raw {
        word: f.next()?.to_string(),
        phonetic: f.next()?.to_string(),
        lemma: f.next()?.to_string(),
        senses: parse_senses(f.next().unwrap_or("")),
    };
    Some((key, raw))
}

impl Index {
    fn load(path: &PathBuf) -> std::io::Result<Self> {
        let data = std::fs::read(path)?;
        let mut offsets = Vec::with_capacity(300_000);
        offsets.push(0u32);
        offsets.extend(data.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i as u32 + 1));
        if *offsets.last().unwrap() as usize != data.len() {
            offsets.push(data.len() as u32);
        }
        Ok(Self { file: File::open(path)?, offsets })
    }

    fn lines(&self) -> usize {
        self.offsets.len() - 1
    }

    fn line(&self, i: usize) -> Option<String> {
        let (start, end) = (self.offsets[i] as u64, self.offsets[i + 1] as u64);
        let mut buf = vec![0u8; (end - start) as usize];
        let mut done = 0;
        while done < buf.len() {
            let n = self.file.seek_read(&mut buf[done..], start + done as u64).ok()?;
            if n == 0 {
                return None;
            }
            done += n;
        }
        let s = String::from_utf8(buf).ok()?;
        Some(s.trim_end_matches(['\n', '\r']).to_string())
    }

    fn find(&self, key: &str) -> Option<Raw> {
        let (mut lo, mut hi) = (0, self.lines());
        while lo < hi {
            let mid = (lo + hi) / 2;
            let line = self.line(mid)?;
            let (k, raw) = parse_line(&line)?;
            match k.cmp(key) {
                std::cmp::Ordering::Equal => return Some(raw),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }
}

impl Dict {
    pub fn new(path: PathBuf) -> Self {
        Self { path, index: OnceLock::new() }
    }

    fn index(&self) -> Option<&Index> {
        self.index
            .get_or_init(|| match Index::load(&self.path) {
                Ok(ix) => {
                    tracing::info!("dictionary loaded: {} entries", ix.lines());
                    Some(ix)
                }
                Err(e) => {
                    tracing::warn!("dictionary unavailable ({}): {e}", self.path.display());
                    None
                }
            })
            .as_ref()
    }

    /// Dictionary entry for `text` if it is a known English word or phrase.
    /// Blocking: the first call reads the whole file to index it.
    pub fn lookup(&self, text: &str) -> Option<DictEntry> {
        let key = word_key(text)?;
        let ix = self.index()?;
        let raw = ix.find(&key)?;
        let Some((base, forms)) = raw.lemma.split_once(':') else {
            if raw.senses.is_empty() {
                return None;
            }
            return Some(DictEntry { word: raw.word, phonetic: raw.phonetic, note: None, senses: raw.senses });
        };
        let names: Vec<&str> = forms.chars().filter_map(form_name).collect();
        let note = (!names.is_empty()).then(|| format!("{} 是 {base} 的{}", raw.word, names.join("、")));
        if !raw.senses.is_empty() {
            return Some(DictEntry { word: raw.word, phonetic: raw.phonetic, note, senses: raw.senses });
        }
        let b = ix.find(base).filter(|b| !b.senses.is_empty())?;
        Some(DictEntry { word: b.word, phonetic: b.phonetic, note, senses: b.senses })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(word_key("bank").as_deref(), Some("bank"));
        assert_eq!(word_key("  Bank, ").as_deref(), Some("bank"));
        assert_eq!(word_key("\"take  off\"").as_deref(), Some("take off"));
        assert_eq!(word_key("don\u{2019}t").as_deref(), Some("don't"));
        assert_eq!(word_key("well-known").as_deref(), Some("well-known"));
        assert_eq!(word_key("one two three four"), None);
        assert_eq!(word_key("Hello, world"), None);
        assert_eq!(word_key("银行"), None);
        assert_eq!(word_key("v1.2"), None);
        assert_eq!(word_key("\u{201c}bank\u{201d}\u{3002}").as_deref(), Some("bank"));
        assert_eq!(word_key("'bank'").as_deref(), Some("bank"));
        assert_eq!(word_key("123"), None);
        assert_eq!(word_key(""), None);
    }

    fn sample() -> (tempdir::Dir, Dict) {
        let lines = [
            "bank\tbank\tbæŋk\t\tn.\x1e银行；岸\x1f[计]\x1e库",
            "better\tbetter\tˈbetə\tgood:r\tadj.\x1e较好的",
            "go\tgo\tgəʊ\t\tv.\x1e去；走",
            "gone\tgone\t\tgo:d\t",
            "orphan\torphan\t\tnothere:s\t",
            "take off\ttake off\t\t\t\x1e起飞；脱下",
            "went\twent\t\tgo:p\t",
        ];
        let dir = tempdir::Dir::new();
        let path = dir.0.join("d.tsv");
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        (dir, Dict::new(path))
    }

    mod tempdir {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let p = std::env::temp_dir().join(format!("dict-test-{}", uuid::Uuid::new_v4()));
                std::fs::create_dir_all(&p).unwrap();
                Self(p)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn lookups() {
        let (_dir, d) = sample();
        let e = d.lookup("Bank.").unwrap();
        assert_eq!(e.word, "bank");
        assert_eq!(e.phonetic, "bæŋk");
        assert_eq!(e.note, None);
        assert_eq!(e.senses, vec![
            Sense { tag: "n.".into(), text: "银行；岸".into() },
            Sense { tag: "[计]".into(), text: "库".into() },
        ]);

        // A pure inflected form shows its base word.
        let e = d.lookup("went").unwrap();
        assert_eq!(e.word, "go");
        assert_eq!(e.note.as_deref(), Some("went 是 go 的过去式"));
        assert_eq!(e.senses[0].text, "去；走");

        // An inflected form with senses of its own keeps them.
        let e = d.lookup("better").unwrap();
        assert_eq!(e.word, "better");
        assert_eq!(e.note.as_deref(), Some("better 是 good 的比较级"));

        assert_eq!(d.lookup("take off").unwrap().senses[0].tag, "");
        assert!(d.lookup("orphan").is_none());
        assert!(d.lookup("zzz").is_none());
        assert!(d.lookup("aaa").is_none());
        assert!(d.lookup("bank account now please").is_none());
    }

    #[test]
    fn missing_file() {
        let d = Dict::new(PathBuf::from("does-not-exist.tsv"));
        assert!(d.lookup("bank").is_none());
    }

    /// Against the real generated file, when present (scripts/fetch-dict.ps1).
    #[test]
    fn bundled() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/dict/ecdict.tsv");
        if !path.exists() {
            return;
        }
        let d = Dict::new(path);
        for w in ["bank", "Run", "take off", "look up", "mice", "went", "deployed", "colour", "I"] {
            let e = d.lookup(w).unwrap_or_else(|| panic!("{w} missing"));
            assert!(!e.senses.is_empty(), "{w}");
        }
        assert_eq!(d.lookup("mice").unwrap().word, "mouse");
        assert!(d.lookup("qwzxv").is_none());
    }
}
