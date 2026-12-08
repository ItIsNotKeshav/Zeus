//! The composer's spell check on screen: a wavy line under each misspelled
//! word, and the word a right-click lands on, for the composer's menu.
//!
//! The word being typed is not marked until the caret leaves it, as in other
//! editors, so a half-typed word does not flash red at every keystroke.

use std::hash::{Hash, Hasher};

use egui::{Galley, Pos2, Stroke, Ui, pos2};

use crate::spelling::{self, Spelling, Word};
use crate::theme::{self, Palette};

/// The word a right-click opened the composer's menu on.
#[derive(Clone, Debug)]
pub struct Target {
    pub word: Word,
    /// Whether the dictionary rejects it; then the menu offers `suggestions`,
    /// Add to dictionary and Ignore.
    pub misspelled: bool,
    pub suggestions: Vec<String>,
    /// Whether it was added to the dictionary, so the menu can take it out.
    pub added: bool,
}

/// What the view keeps between frames for one text field.
#[derive(Clone, Default)]
struct Memory {
    /// The key the marks were found under: the text, the language, the
    /// added words and [`spelling::generation`].
    key: u64,
    marks: Vec<Word>,
    /// The text and caret right after the last keystroke. While both are
    /// unchanged, the word ending at the caret is still being typed.
    typed: Option<(u64, usize)>,
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The misspelled words of `text`, in the field `id`, leaving out the one
/// being typed at `caret`. `changed` says the text changed this frame.
pub fn marks(
    ui: &Ui,
    id: egui::Id,
    language: Spelling,
    added: &[String],
    text: &str,
    caret: Option<usize>,
    changed: bool,
) -> Vec<Word> {
    if language == Spelling::Off {
        return Vec::new();
    }
    let ctx = ui.ctx();
    let memory_id = id.with("spelling");
    let mut memory: Memory = ctx
        .data_mut(|data| data.get_temp(memory_id))
        .unwrap_or_default();
    let text_hash = hash(text);
    let key = hash((text_hash, language, added, spelling::generation()));
    if memory.key != key || memory.key == 0 {
        memory.marks = spelling::misspelled(ctx, language, added, text);
        memory.key = key;
    }
    if changed {
        memory.typed = caret.map(|caret| (text_hash, caret));
    } else if memory.typed != caret.map(|caret| (text_hash, caret)) {
        memory.typed = None;
    }
    let typing = memory.typed.map(|(_, caret)| caret);
    let marks = memory
        .marks
        .iter()
        .filter(|word| Some(word.chars.end) != typing)
        .cloned()
        .collect();
    ctx.data_mut(|data| data.insert_temp(memory_id, memory));
    marks
}

/// Draws a wavy line in the palette's danger colour under each of `marks`,
/// in `galley` laid out at `origin`. Each line fades in over
/// [`theme::MOTION_QUICK`] the first frame its word is marked.
pub fn paint(
    ui: &Ui,
    id: egui::Id,
    palette: &Palette,
    galley: &Galley,
    origin: Pos2,
    marks: &[Word],
) {
    let ctx = ui.ctx();
    let shown_id = id.with("spelling-shown");
    let fades: Vec<egui::Id> = marks
        .iter()
        .map(|word| id.with(("spelling-mark", &word.text, word.chars.start)))
        .collect();
    // Words no longer marked start their fade anew if they come back.
    let before: Vec<egui::Id> = ctx
        .data_mut(|data| data.get_temp(shown_id))
        .unwrap_or_default();
    for gone in before.iter().filter(|fade| !fades.contains(fade)) {
        theme::forget_motion(ctx, *gone);
    }
    let painter = ui.painter();
    for (word, fade) in marks.iter().zip(&fades) {
        let opacity = theme::appear(ctx, *fade, theme::MOTION_QUICK);
        let colour = palette.danger.gamma_multiply(0.9 * opacity);
        for (_, row) in crate::bidi::char_bounds_by_row(galley, word.chars.start, word.chars.end) {
            let row = row.translate(origin.to_vec2());
            squiggle(painter, row.left(), row.right(), row.bottom() - 1.5, colour);
        }
    }
    ctx.data_mut(|data| data.insert_temp(shown_id, fades));
}

/// A wave from `left` to `right` around `y`: 1 point either side, a
/// period of 4 points.
fn squiggle(painter: &egui::Painter, left: f32, right: f32, y: f32, colour: egui::Color32) {
    const HALF_PERIOD: f32 = 2.0;
    const AMPLITUDE: f32 = 1.0;
    if right - left < HALF_PERIOD {
        return;
    }
    let mut points = Vec::new();
    let mut x = left;
    let mut up = true;
    while x <= right {
        points.push(pos2(x, if up { y - AMPLITUDE } else { y + AMPLITUDE }));
        x += HALF_PERIOD;
        up = !up;
    }
    painter.add(egui::Shape::line(points, Stroke::new(1.0, colour)));
}

/// The word under `pointer` in `galley` laid out at `origin`, with what its
/// menu offers. `None` off any word worth checking.
pub fn target_at(
    ui: &Ui,
    language: Spelling,
    added: &[String],
    text: &str,
    galley: &Galley,
    origin: Pos2,
    pointer: Pos2,
) -> Option<Target> {
    if language == Spelling::Off || !galley.rect.translate(origin.to_vec2()).contains(pointer) {
        return None;
    }
    let offset = galley.cursor_from_pos(pointer - origin).index.0;
    let words = spelling::words(text);
    let word = spelling::word_at(&words, offset)?.clone();
    let ctx = ui.ctx();
    let added_here = added
        .iter()
        .any(|known| known.to_lowercase() == word.text.to_lowercase());
    let misspelled = !added_here && spelling::is_misspelled(ctx, language, added, &word.text);
    let suggestions = if misspelled {
        spelling::suggestions(ctx, language, &word.text)
    } else {
        Vec::new()
    };
    Some(Target {
        word,
        misspelled,
        suggestions,
        added: added_here,
    })
}
