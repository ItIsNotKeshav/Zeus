//! Find in document for the Markdown reader and the Word, Excel and
//! PowerPoint readers that share it, as the PDF viewer finds: case and
//! accents aside, runs of spaces as one.
//!
//! Opening the search folds the document's text once, on a thread of its
//! own, into one string with every piece (a paragraph, a table cell, a
//! sheet's cell) apart from the next, and keeps where each piece starts.
//! Each query is then one substring scan of that string, so a sheet of a
//! hundred thousand rows is searched as the query is typed without holding
//! a frame up. Only the hits on screen are found again in their own text,
//! to light them. The folded text goes when the search closes.

use std::ops::Range;
use std::sync::Arc;

use super::{Block, Document, Inline};

/// The most matches counted; a query that matches more reads as that many
/// and more.
pub const MAX_HITS: usize = 100_000;

/// What never appears in folded text, between pieces, so no match spans
/// two.
const SEPARATOR: char = '\0';

/// Folds `text` for matching onto `out`: lowercase, accents taken off, and
/// any run of whitespace as one space. With `map`, records for each byte
/// pushed the byte in `text` of the character it came from.
pub fn fold(text: &str, out: &mut String, mut map: Option<&mut Vec<u32>>) {
    let mut space = false;
    let mut buffer = [0u8; 4];
    for (at, c) in text.char_indices() {
        if c.is_whitespace() || c == SEPARATOR {
            if !space {
                out.push(' ');
                if let Some(map) = map.as_deref_mut() {
                    map.push(at as u32);
                }
            }
            space = true;
            continue;
        }
        space = false;
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else {
            out.push_str(&crate::util::search_key(c.encode_utf8(&mut buffer)));
        }
        if let Some(map) = map.as_deref_mut() {
            map.resize(out.len(), at as u32);
        }
    }
}

/// A query folded as the text is, its ends trimmed.
pub fn query(text: &str) -> String {
    crate::pdf::fold_query(text).into_iter().collect()
}

/// Where the folded `query` matches in `text`, as byte ranges of `text`,
/// in order and apart: what [`Index::search`] counts in the same piece.
pub fn find(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut folded = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len());
    fold(text, &mut folded, Some(&mut map));
    memchr::memmem::find_iter(folded.as_bytes(), query.as_bytes())
        .map(|start| {
            let last = map[start + query.len() - 1] as usize;
            let end = last + text[last..].chars().next().map_or(0, char::len_utf8);
            map[start] as usize..end
        })
        .collect()
}

/// Which piece of the document a match is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A run of text, named by where it lives while the document is open.
    Text(usize),
    /// A sheet's cell, by its place among the sheet's cells.
    Cell(u32),
}

/// A match: its top-level block, the piece it is in and which of that
/// piece's matches it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub block: usize,
    pub part: Part,
    pub nth: usize,
}

/// The name a run of text is found by while it is drawn.
pub fn key(inline: &Inline) -> usize {
    std::ptr::from_ref(inline) as usize
}

/// The name a code block's text is found by while it is drawn.
pub fn code_key(text: &str) -> usize {
    text.as_ptr() as usize
}

/// A piece of the document to fold, taken on the interface thread.
pub enum Piece {
    Text {
        block: usize,
        key: usize,
        text: String,
    },
    Sheet {
        block: usize,
        sheet: Arc<crate::office::Sheet>,
    },
}

/// The document's searchable pieces in the order they are drawn: what the
/// search's thread folds. A sheet's cells are read there.
pub fn pieces(document: &Document) -> Vec<Piece> {
    let mut out = Vec::new();
    for (block, item) in document.blocks.iter().enumerate() {
        collect(block, item, &mut out);
    }
    out
}

fn collect(block: usize, item: &Block, out: &mut Vec<Piece>) {
    let text = |inline: &Inline, out: &mut Vec<Piece>| {
        if !inline.text.is_empty() {
            out.push(Piece::Text {
                block,
                key: key(inline),
                text: inline.text.clone(),
            });
        }
    };
    match item {
        Block::Heading { text: inline, .. } | Block::Paragraph(inline) => text(inline, out),
        Block::Code { text: code, .. } | Block::Math(code) => out.push(Piece::Text {
            block,
            key: code_key(code),
            text: code.clone(),
        }),
        Block::Quote { blocks, .. } | Block::Indent(blocks) | Block::Footnote { blocks, .. } => {
            for inner in blocks {
                collect(block, inner, out);
            }
        }
        Block::List { items, .. } => {
            for inner in items.iter().flat_map(|item| &item.blocks) {
                collect(block, inner, out);
            }
        }
        Block::Table { head, rows, .. } => {
            for cell in head.iter().chain(rows.iter().flatten()) {
                text(cell, out);
            }
        }
        Block::Sheet(sheet) => out.push(Piece::Sheet {
            block,
            sheet: Arc::clone(sheet),
        }),
        Block::Rule | Block::Images(_) => {}
    }
}

/// A document's text folded for search.
pub struct Index {
    text: String,
    /// Where each piece starts in `text`, and its end.
    starts: Vec<u32>,
    groups: Vec<Group>,
}

/// Pieces in a row from one top-level block: runs of text by name, or one
/// sheet's cells in order.
struct Group {
    first: u32,
    block: usize,
    /// Empty for a sheet.
    keys: Vec<usize>,
}

impl std::fmt::Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Index")
            .field("bytes", &self.text.len())
            .field("pieces", &self.starts.len().saturating_sub(1))
            .finish()
    }
}

/// A match in the index: the piece, and which of its matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub piece: u32,
    pub nth: u32,
}

impl Index {
    pub fn build(pieces: Vec<Piece>) -> Self {
        let mut index = Self {
            text: String::new(),
            starts: Vec::new(),
            groups: Vec::new(),
        };
        for piece in pieces {
            match piece {
                Piece::Text { block, key, text } => {
                    let first = index.pieces() as u32;
                    match index.groups.last_mut() {
                        Some(group) if group.block == block && !group.keys.is_empty() => {
                            group.keys.push(key);
                        }
                        _ => index.groups.push(Group {
                            first,
                            block,
                            keys: vec![key],
                        }),
                    }
                    index.add(&text);
                }
                Piece::Sheet { block, sheet } => {
                    index.groups.push(Group {
                        first: index.pieces() as u32,
                        block,
                        keys: Vec::new(),
                    });
                    for cell in sheet.cells() {
                        index.add(&sheet.display(*cell).0);
                    }
                }
            }
        }
        index.starts.push(index.text.len() as u32);
        index.text.shrink_to_fit();
        index.starts.shrink_to_fit();
        index
    }

    fn add(&mut self, text: &str) {
        self.starts.push(self.text.len() as u32);
        fold(text, &mut self.text, None);
        self.text.push(SEPARATOR);
    }

    /// Pieces added so far, while it is built.
    fn pieces(&self) -> usize {
        self.starts.len()
    }

    /// Every match of the folded `query`, in document order, at most
    /// [`MAX_HITS`]; and whether there were more.
    pub fn search(&self, query: &str) -> (Vec<Hit>, bool) {
        let mut hits = Vec::new();
        if query.is_empty() {
            return (hits, false);
        }
        let pieces = self.starts.len().saturating_sub(1);
        let mut piece = 0;
        let mut last = usize::MAX;
        let mut nth = 0;
        for at in memchr::memmem::find_iter(self.text.as_bytes(), query.as_bytes()) {
            while piece + 1 < pieces && self.starts[piece + 1] as usize <= at {
                piece += 1;
            }
            if piece == last {
                nth += 1;
            } else {
                nth = 0;
                last = piece;
            }
            if hits.len() == MAX_HITS {
                return (hits, true);
            }
            hits.push(Hit {
                piece: piece as u32,
                nth,
            });
        }
        (hits, false)
    }

    /// Where `hit` is in the document.
    pub fn target(&self, hit: Hit) -> Option<Target> {
        let at = self
            .groups
            .partition_point(|group| group.first <= hit.piece)
            .checked_sub(1)?;
        let group = &self.groups[at];
        let within = hit.piece - group.first;
        let part = if group.keys.is_empty() {
            Part::Cell(within)
        } else {
            Part::Text(*group.keys.get(within as usize)?)
        };
        Some(Target {
            block: group.block,
            part,
            nth: hit.nth as usize,
        })
    }

    /// The folded text's size, for the record.
    pub fn bytes(&self) -> usize {
        self.text.len() + self.starts.len() * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_sets_case_accents_and_spaces_aside() {
        let mut out = String::new();
        let mut map = Vec::new();
        fold("Café  au\tLAIT", &mut out, Some(&mut map));
        assert_eq!(out, "cafe au lait");
        assert_eq!(map.len(), out.len());
        assert_eq!(map[3], 3, "the e came from the é");
        assert_eq!(map[4], 5, "one space for two");
    }

    #[test]
    fn find_gives_the_original_text_back() {
        let text = "Total: Café total TOTAL";
        let hits = find(text, &query("total"));
        let found: Vec<&str> = hits.iter().map(|range| &text[range.clone()]).collect();
        assert_eq!(found, ["Total", "total", "TOTAL"]);
        let hits = find(text, &query(" cafe "));
        assert_eq!(&text[hits[0].clone()], "Café");
        assert!(find(text, &query("")).is_empty());
    }

    #[test]
    fn the_index_counts_what_find_lights() {
        let pieces = ["one two one", "", "two", "ONE"];
        let index = Index::build(
            pieces
                .iter()
                .enumerate()
                .map(|(number, text)| Piece::Text {
                    block: number / 2,
                    key: 100 + number,
                    text: (*text).to_owned(),
                })
                .collect(),
        );
        let (hits, more) = index.search(&query("one"));
        assert!(!more);
        assert_eq!(
            hits.iter()
                .map(|hit| index.target(*hit).unwrap())
                .collect::<Vec<_>>(),
            [
                Target {
                    block: 0,
                    part: Part::Text(100),
                    nth: 0
                },
                Target {
                    block: 0,
                    part: Part::Text(100),
                    nth: 1
                },
                Target {
                    block: 1,
                    part: Part::Text(103),
                    nth: 0
                },
            ]
        );
        for (number, text) in pieces.iter().enumerate() {
            let counted = hits
                .iter()
                .filter(|hit| index.target(**hit).unwrap().part == Part::Text(100 + number))
                .count();
            assert_eq!(counted, find(text, &query("one")).len());
        }
        // No match runs from one piece into the next.
        assert!(index.search(&query("one two")).0.len() == 1);
        assert!(index.search(&query("two two")).0.is_empty());
    }

    #[test]
    fn a_document_is_searched_in_the_order_it_is_drawn() {
        let document = super::super::parse(
            "# Budget\n\nThe budget is set.\n\n- budget item\n\n| a | b |\n|---|---|\n| budget | x |\n",
        );
        let index = Index::build(pieces(&document));
        let (hits, _) = index.search(&query("budget"));
        let blocks: Vec<usize> = hits
            .iter()
            .map(|hit| index.target(*hit).unwrap().block)
            .collect();
        assert_eq!(blocks, [0, 1, 2, 3]);
    }

    #[test]
    fn too_many_matches_are_counted_as_more() {
        let text = "a ".repeat(MAX_HITS + 5);
        let index = Index::build(vec![Piece::Text {
            block: 0,
            key: 1,
            text,
        }]);
        let (hits, more) = index.search("a");
        assert_eq!(hits.len(), MAX_HITS);
        assert!(more);
    }
}
