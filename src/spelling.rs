//! Spell check for the composer: which words of a draft are misspelled, and
//! what to write instead.
//!
//! The dictionaries are SCOWL's English Hunspell ones (`assets/spelling`,
//! see THIRD-PARTY-NOTICES.md), read by `spellbook`, all on this machine:
//! nothing typed leaves it. Only the language in use is held in memory. It is
//! read on a thread of its own the first time it is wanted, which takes about
//! 30 ms, so the composer marks nothing until it is ready rather than wait.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// Which dictionary checks the composer, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spelling {
    Off,
    /// American English.
    EnglishUs,
    /// British English, with -ise endings.
    EnglishUk,
}

impl Spelling {
    pub const ALL: [Self; 3] = [Self::Off, Self::EnglishUs, Self::EnglishUk];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::EnglishUs => "English (US)",
            Self::EnglishUk => "English (UK)",
        }
    }

    /// What a person who never chose gets: American English where the system
    /// language says the United States (or names no region), and British
    /// English for every other English region, such as India or Australia.
    pub fn detect() -> Self {
        if cfg!(test) {
            return Self::EnglishUs;
        }
        fastframe_i18n::detect(|tag| {
            (tag.language == "en").then_some(match tag.region.as_deref() {
                None | Some("us" | "ph" | "pr" | "um" | "vi" | "as" | "gu") => Self::EnglishUs,
                Some(_) => Self::EnglishUk,
            })
        })
        .unwrap_or(Self::EnglishUs)
    }

    /// The stored choice, or [`Spelling::detect`] when there is none.
    pub fn resolve(choice: Option<Self>) -> Self {
        choice.unwrap_or_else(Self::detect)
    }

    fn files(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Off => None,
            Self::EnglishUs => Some((
                include_str!("../assets/spelling/en_US.aff"),
                include_str!("../assets/spelling/en_US.dic"),
            )),
            Self::EnglishUk => Some((
                include_str!("../assets/spelling/en_GB.aff"),
                include_str!("../assets/spelling/en_GB.dic"),
            )),
        }
    }
}

/// The dictionary in memory, or being read.
struct Loaded {
    language: Spelling,
    dictionary: Option<Arc<spellbook::Dictionary>>,
}

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// Counts what changes the answer for the same text and settings: a
/// dictionary read, a word ignored. Part of the key a view caches marks by.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// A count that goes up whenever the same text can get another answer: a
/// dictionary read, a word ignored. Views cache their marks under it.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Words ignored with Ignore, until Zeus quits.
static IGNORED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// The dictionary for `language` if it is ready. The first call starts
/// reading it on a thread of its own, and asks `ctx` for a frame once it is
/// read; another language drops the one held before.
fn dictionary(ctx: &egui::Context, language: Spelling) -> Option<Arc<spellbook::Dictionary>> {
    let (aff, dic) = language.files()?;
    let mut loaded = LOADED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(loaded) = loaded.as_ref()
        && loaded.language == language
    {
        return loaded.dictionary.clone();
    }
    *loaded = Some(Loaded {
        language,
        dictionary: None,
    });
    let ctx = ctx.clone();
    let started = std::thread::Builder::new()
        .name("spelling".into())
        .spawn(move || {
            let dictionary = match spellbook::Dictionary::new(aff, dic) {
                Ok(dictionary) => Arc::new(dictionary),
                Err(error) => {
                    log::warn!("spelling: could not read the dictionary: {error}");
                    return;
                }
            };
            let mut loaded = LOADED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(loaded) = loaded.as_mut()
                && loaded.language == language
            {
                loaded.dictionary = Some(dictionary);
                GENERATION.fetch_add(1, Ordering::Relaxed);
            }
            drop(loaded);
            ctx.request_repaint();
        });
    if let Err(error) = started {
        log::warn!("spelling: could not start reading the dictionary: {error}");
    }
    None
}

/// Words people write in chats that the dictionaries leave out.
const CHAT_WORDS: &[&str] = &[
    "ok", "okk", "lol", "lmao", "lmfao", "rofl", "omg", "btw", "idk", "imo", "imho", "tbh", "brb",
    "thx", "ty", "pls", "plz", "np", "haha", "hehe", "hmm", "ya", "yup", "yep", "wanna", "gotta",
    "kinda", "sorta", "dunno", "lemme", "gimme", "ugh", "aww", "yay", "emoji", "emojis",
    "whatsapp", "selfie", "selfies", "gif", "gifs", "meme", "memes", "app", "apps", "bday",
    "convo", "pic", "pics", "vid", "vids", "info", "msg", "msgs", "fyi", "asap", "irl", "nvm",
    "ikr", "smh", "wbu", "hbu", "gn", "gm", "tmrw", "tmr", "rn", "u", "ur", "zeus",
];

/// Whether `word`, already lowercase, is written that way on purpose: a word
/// ignored or added to the dictionary, a chat word, or stretched for effect
/// ("sooo", "hahaha").
fn accepted(word: &str, personal: &[String]) -> bool {
    if CHAT_WORDS.contains(&word) || personal.iter().any(|known| known.to_lowercase() == word) {
        return true;
    }
    let ignored = IGNORED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if ignored
        .as_ref()
        .is_some_and(|ignored| ignored.contains(word))
    {
        return true;
    }
    let mut run = (None, 0);
    for letter in word.chars() {
        run = if run.0 == Some(letter) {
            (run.0, run.1 + 1)
        } else {
            (Some(letter), 1)
        };
        if run.1 >= 3 {
            return true;
        }
    }
    word.starts_with("haha") || word.starts_with("hehe")
}

/// Ignores `word` wherever it appears, until Zeus quits.
pub fn ignore(word: &str) {
    IGNORED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(HashSet::new)
        .insert(word.replace('’', "'").to_lowercase());
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// A word of a draft, as a range of character offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub chars: Range<usize>,
    pub text: String,
}

/// Whether `letter` belongs to a word that the English dictionaries can
/// judge: Latin letters, accented ones included.
fn latin(letter: char) -> bool {
    letter.is_ascii_alphabetic()
        || (letter.is_alphabetic() && ('\u{c0}'..='\u{24f}').contains(&letter))
}

fn apostrophe(letter: char) -> bool {
    matches!(letter, '\'' | '’')
}

/// The words of `text` worth checking, with their character offsets. Left
/// out: links, addresses, @mentions and #tags, anything in `monospace`,
/// words with digits, a letter on its own, names written with capitals
/// inside them ("WhatsApp", "NASA"), and words in other scripts, which an
/// English dictionary cannot judge.
pub fn words(text: &str) -> Vec<Word> {
    let chars: Vec<char> = text.chars().collect();
    let mut words = Vec::new();
    let mut monospace = false;
    let mut at = 0;
    while at < chars.len() {
        if chars[at].is_whitespace() {
            at += 1;
            continue;
        }
        // One run of text between spaces.
        let start = at;
        while at < chars.len() && !chars[at].is_whitespace() {
            at += 1;
        }
        let chunk: String = chars[start..at].iter().collect();
        let backticks = chunk.matches('`').count();
        let skip = monospace
            || backticks > 0
            || chunk.contains("://")
            || chunk.starts_with("www.")
            || chunk.contains('@')
            || chunk.starts_with('#')
            || chunk.starts_with('/')
            || chunk.contains('\\')
            || (chunk.contains('.') && chunk.trim_end_matches(['.', ',', '!', '?']).contains('.'));
        if backticks % 2 == 1 {
            monospace = !monospace;
        }
        if skip {
            continue;
        }
        let mut index = start;
        while index < at {
            if !chars[index].is_alphanumeric() {
                index += 1;
                continue;
            }
            let from = index;
            while index < at
                && (chars[index].is_alphanumeric()
                    || (apostrophe(chars[index])
                        && index + 1 < at
                        && chars[index + 1].is_alphanumeric()
                        && index > from))
            {
                index += 1;
            }
            let word: String = chars[from..index].iter().collect();
            let letters = || word.chars().filter(|letter| !apostrophe(*letter));
            let checkable = letters().count() > 1
                && letters().all(latin)
                && !letters().skip(1).any(char::is_uppercase);
            if checkable {
                words.push(Word {
                    chars: from..index,
                    text: word,
                });
            }
        }
    }
    words
}

/// The misspelled words of `text`: none until the dictionary is read, and
/// none while `language` is [`Spelling::Off`]. `personal` is the words added
/// to the dictionary.
pub fn misspelled(
    ctx: &egui::Context,
    language: Spelling,
    personal: &[String],
    text: &str,
) -> Vec<Word> {
    let Some(dictionary) = dictionary(ctx, language) else {
        return Vec::new();
    };
    words(text)
        .into_iter()
        .filter(|word| !correct(&dictionary, personal, &word.text))
        .collect()
}

fn correct(dictionary: &spellbook::Dictionary, personal: &[String], word: &str) -> bool {
    let word = word.replace('’', "'");
    dictionary.check(&word) || accepted(&word.to_lowercase(), personal)
}

/// Whether `word` is misspelled, for the menu a right-click opens on it.
pub fn is_misspelled(
    ctx: &egui::Context,
    language: Spelling,
    personal: &[String],
    word: &str,
) -> bool {
    dictionary(ctx, language).is_some_and(|dictionary| !correct(&dictionary, personal, word))
}

/// Up to four words to write instead of `word`, best first: Hunspell's
/// suggestions, nearest by typing distance, ties in Hunspell's order, so
/// "definately" offers "definitely" before "effeminately". Splits into two
/// words ("t eh") are left out. Takes up to about 50 ms, so it runs only
/// when a menu asks.
pub fn suggestions(ctx: &egui::Context, language: Spelling, word: &str) -> Vec<String> {
    let Some(dictionary) = dictionary(ctx, language) else {
        return Vec::new();
    };
    let curly = word.contains('’');
    let mut found = Vec::new();
    dictionary.suggest(&word.replace('’', "'"), &mut found);
    let mut seen = HashSet::new();
    let typed = word.to_lowercase();
    found.retain(|suggestion| !suggestion.contains(' '));
    found.sort_by_key(|suggestion| distance(&typed, &suggestion.to_lowercase()));
    found
        .into_iter()
        .map(|suggestion| {
            if curly {
                suggestion.replace('\'', "’")
            } else {
                suggestion
            }
        })
        .filter(|suggestion| seen.insert(suggestion.clone()))
        .take(4)
        .collect()
}

/// Edits between `a` and `b`: letters added, dropped, changed, or two
/// neighbours swapped (optimal string alignment distance).
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

/// The word of `words` at character `offset`, its end included, so a click
/// on the right half of a word's last letter still finds it.
pub fn word_at(words: &[Word], offset: usize) -> Option<&Word> {
    words
        .iter()
        .find(|word| word.chars.start <= offset && offset <= word.chars.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<String> {
        words(text).into_iter().map(|word| word.text).collect()
    }

    #[test]
    fn words_leave_out_links_mentions_code_and_names() {
        assert_eq!(
            texts(
                "Teh *quick*, don't see https://exmple.com or @1234 #tagg `codde` in WhatsApp NASA a 4ever"
            ),
            ["Teh", "quick", "don't", "see", "or", "in"]
        );
        assert_eq!(texts("```let mut xs``` donee"), ["donee"]);
        assert_eq!(texts("नमस्ते hello"), ["hello"]);
    }

    #[test]
    fn word_offsets_are_characters() {
        let found = words("😊 helo");
        assert_eq!(found[0].chars, 2..6);
    }

    #[test]
    fn stretched_and_chat_words_are_accepted() {
        assert!(accepted("sooo", &[]));
        assert!(accepted("hahahah", &[]));
        assert!(accepted("lol", &[]));
        assert!(accepted("keshav", &["Keshav".into()]));
        assert!(!accepted("teh", &[]));
    }

    #[test]
    fn distance_counts_edits_and_swaps() {
        assert_eq!(distance("definately", "definitely"), 1);
        assert_eq!(distance("teh", "the"), 1);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("recieve", "receive"), 1);
    }

    #[test]
    fn both_dictionaries_read() {
        for language in [Spelling::EnglishUs, Spelling::EnglishUk] {
            let (aff, dic) = language.files().unwrap();
            let dictionary = spellbook::Dictionary::new(aff, dic).unwrap();
            assert!(dictionary.check("receive"));
            assert!(!dictionary.check("recieve"));
        }
        let (aff, dic) = Spelling::EnglishUk.files().unwrap();
        assert!(
            spellbook::Dictionary::new(aff, dic)
                .unwrap()
                .check("colour")
        );
    }
}
