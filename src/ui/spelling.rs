//! The composer's spell check on screen: a wavy line under each misspelled
//! word, and the word a right-click lands on, for the composer's menu.
//!
//! The word being typed is not marked until the caret leaves it, as in other
//! editors, so a half-typed word does not flash red at every keystroke.

use std::hash::{Hash, Hasher};
use std::time::Duration;

use egui::{Galley, Pos2, Stroke, Ui, pos2};

use super::widgets::{self, FrostedPopup};
use crate::model::Action;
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
/// being typed at `caret`, and the misspelling ending at the caret, if any.
/// `changed` says the text changed this frame.
pub fn marks(
    ui: &Ui,
    id: egui::Id,
    language: Spelling,
    added: &[String],
    text: &str,
    caret: Option<usize>,
    changed: bool,
) -> (Vec<Word>, Option<Word>) {
    if language == Spelling::Off {
        return (Vec::new(), None);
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
    let at_caret = word_ending_at(&memory.marks, caret).cloned();
    ctx.data_mut(|data| data.insert_temp(memory_id, memory));
    (marks, at_caret)
}

fn word_ending_at(words: &[Word], caret: Option<usize>) -> Option<&Word> {
    let caret = caret?;
    words.iter().find(|word| word.chars.end == caret)
}

const SUGGESTION_PAUSE: Duration = Duration::from_millis(300);

#[derive(Clone)]
struct AutomaticMenu {
    word: Word,
    language: Spelling,
    ready_at: f64,
    suggestions: Option<Vec<String>>,
    dismissed: bool,
}

fn automatic_menu_id() -> egui::Id {
    egui::Id::new("composer-text").with("automatic-spelling")
}

pub fn automatic_menu_open(ctx: &egui::Context) -> bool {
    let id = automatic_menu_id();
    ctx.read_response(id).is_some()
        && ctx.data_mut(|data| {
            data.get_temp::<AutomaticMenu>(id)
                .is_some_and(|menu| !menu.dismissed)
        })
}

/// Offers replacements when the caret rests at the end of a misspelling.
pub fn automatic_menu(
    ui: &Ui,
    response: &egui::Response,
    palette: &Palette,
    language: Spelling,
    candidate: Option<(Word, egui::Rect)>,
) -> Option<Action> {
    let ctx = &response.ctx;
    let id = automatic_menu_id();
    let pointer_in_menu = ctx.read_response(id).is_some_and(|menu| {
        ctx.pointer_interact_pos()
            .is_some_and(|pointer| menu.rect.contains(pointer))
    });
    let focused = ctx.input(|input| input.focused);
    let eligible = focused && (response.has_focus() || pointer_in_menu);
    let Some((word, bounds)) = candidate.filter(|_| eligible) else {
        ctx.data_mut(|data| data.remove::<AutomaticMenu>(id));
        theme::forget_motion(ctx, id.with("appear"));
        return None;
    };

    let now = ctx.input(|input| input.time);
    let mut menu = ctx
        .data_mut(|data| data.get_temp::<AutomaticMenu>(id))
        .filter(|menu| menu.word == word && menu.language == language)
        .unwrap_or_else(|| AutomaticMenu {
            word,
            language,
            ready_at: now + SUGGESTION_PAUSE.as_secs_f64(),
            suggestions: None,
            dismissed: false,
        });

    let mut action = None;
    if response.secondary_clicked() {
        menu.dismissed = true;
    }
    if !menu.dismissed {
        if now < menu.ready_at {
            ctx.request_repaint_after(Duration::from_secs_f64(menu.ready_at - now));
        } else {
            let word = &menu.word;
            let suggestions = menu
                .suggestions
                .get_or_insert_with(|| spelling::suggestions(ctx, language, &word.text));
            if !suggestions.is_empty() {
                let labels: Vec<&str> = suggestions.iter().map(String::as_str).collect();
                let mut open = true;
                egui::Popup::from_response(response)
                    .id(id)
                    .at_position(bounds.left_top())
                    .align(egui::RectAlign::TOP_START)
                    .gap(6.0)
                    .width(widgets::menu_width(ui, &labels, false))
                    .open_bool(&mut open)
                    .show_lifted(ctx, palette, |ui| {
                        for suggestion in suggestions {
                            if widgets::menu_item(ui, palette, None, suggestion) {
                                action = Some(Action::ReplaceComposerWord {
                                    start: word.chars.start,
                                    end: word.chars.end,
                                    word: word.text.clone(),
                                    with: suggestion.clone(),
                                });
                                ui.close();
                            }
                        }
                        let top = ui.min_rect().expand(3.0);
                        ui.painter().line_segment(
                            [
                                top.left_top() + egui::vec2(8.0, 0.0),
                                top.right_top() - egui::vec2(8.0, 0.0),
                            ],
                            Stroke::new(1.0, palette.text.gamma_multiply(0.10)),
                        );
                    });
                menu.dismissed = !open;
            }
        }
    }
    if menu.dismissed {
        theme::forget_motion(ctx, id.with("appear"));
    }
    ctx.data_mut(|data| data.insert_temp(id, menu));
    action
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_suggestions_target_only_a_word_ending_at_the_caret() {
        let words = spelling::words("🙂 definately tomorow");
        let first = &words[0];
        assert_eq!(first.text, "definately");
        assert_eq!(word_ending_at(&words, Some(first.chars.end)), Some(first));
        assert_eq!(word_ending_at(&words, Some(first.chars.end - 1)), None);
        assert_eq!(word_ending_at(&words, Some(first.chars.end + 1)), None);
        assert_eq!(word_ending_at(&words, None), None);
    }
}
