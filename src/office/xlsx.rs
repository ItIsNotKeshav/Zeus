//! A workbook's visible sheets as grids.
//!
//! A cell is eight bytes: its column, its kind and style, and an index into
//! the workbook's shared strings, the sheet's own strings, or its numbers.
//! Numbers keep their value and are put in the cell's format only when the
//! cell is drawn, so a sheet of a million numbers costs its numbers and no
//! text until it is scrolled.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use quick_xml::events::{BytesStart, Event};

use super::{Out, Zip, part, relationships, xml};
use crate::markdown::{Block, Document, Inline, Style};

/// The most cells read from a workbook; a larger one is cut with a note.
pub const MAX_CELLS: usize = 2_000_000;
/// Columns past this are not shown.
pub const MAX_COLUMNS: usize = 512;
/// A column's width at zoom 1 per character, and its padding.
const CHAR_WIDTH: f32 = 7.0;
const CELL_PADDING: f32 = 14.0;

/// Strings in one buffer, each ending where `ends` says.
#[derive(Default)]
pub struct Strings {
    text: String,
    ends: Vec<u32>,
}

impl Strings {
    fn push(&mut self, text: &str) -> u32 {
        self.text.push_str(text);
        self.ends.push(self.text.len() as u32);
        (self.ends.len() - 1) as u32
    }

    fn get(&self, index: u32) -> &str {
        let index = index as usize;
        let Some(&end) = self.ends.get(index) else {
            return "";
        };
        let start = if index == 0 { 0 } else { self.ends[index - 1] };
        self.text.get(start as usize..end as usize).unwrap_or("")
    }

    fn shrink(&mut self) {
        self.text.shrink_to_fit();
        self.ends.shrink_to_fit();
    }
}

/// A number format, from the first section of a format code.
#[derive(Clone, Debug, PartialEq)]
enum Format {
    General,
    Text,
    Number {
        decimals: u8,
        thousands: bool,
        percent: bool,
        /// Thousands the value is divided by, a trailing comma each.
        scale: u8,
        prefix: String,
        suffix: String,
    },
    /// `0.00E+00`: digits before the point (the exponent goes in steps of
    /// them), after it, and in the exponent, and whether it shows a `+`.
    Scientific {
        whole: u8,
        decimals: u8,
        exponent: u8,
        plus: bool,
    },
    /// `# ?/?`: whether whole numbers stand apart, and the denominator, fixed
    /// or the largest one tried.
    Fraction {
        mixed: bool,
        denominator: u32,
        fixed: bool,
    },
    /// `[h]:mm`: time that does not start again each day, counted in hours,
    /// minutes or seconds (`h`, `m`, `s`) of at least `width` digits.
    Elapsed {
        unit: char,
        width: u8,
        minutes: bool,
        seconds: bool,
    },
    Date {
        date: bool,
        time: bool,
        seconds: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Shared = 0,
    Own = 1,
    Number = 2,
    Bool = 3,
}

/// One cell: its column, kind and style, and where its value is.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub column: u16,
    tag: u16,
    value: u32,
}

impl Cell {
    fn new(column: u16, kind: Kind, style: u16, value: u32) -> Self {
        Self {
            column,
            tag: ((kind as u16) << 14) | style.min(0x3fff),
            value,
        }
    }

    fn kind(self) -> Kind {
        match self.tag >> 14 {
            0 => Kind::Shared,
            1 => Kind::Own,
            2 => Kind::Number,
            _ => Kind::Bool,
        }
    }

    fn style(self) -> usize {
        usize::from(self.tag & 0x3fff)
    }
}

/// What every sheet of a workbook shares.
struct Book {
    shared: Strings,
    formats: Vec<Format>,
    date1904: bool,
}

/// One sheet, its cells row by row.
pub struct Sheet {
    pub name: String,
    /// Each column's width at zoom 1.
    pub columns: Vec<f32>,
    /// Each shown row's number in the sheet, from 1.
    numbers: Vec<u32>,
    /// Where each row's cells start in `cells`, and one past the last.
    starts: Vec<u32>,
    cells: Vec<Cell>,
    values: Vec<f64>,
    own: Strings,
    book: Arc<Book>,
    /// Whether rows or columns were left out to keep within the caps.
    pub cut: bool,
}

impl PartialEq for Sheet {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for Sheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sheet")
            .field("name", &self.name)
            .field("rows", &self.numbers.len())
            .field("cells", &self.cells.len())
            .finish()
    }
}

impl Sheet {
    pub fn rows(&self) -> usize {
        self.numbers.len()
    }

    /// The sheet's number for shown row `row`.
    pub fn number(&self, row: usize) -> u32 {
        self.numbers.get(row).copied().unwrap_or(0)
    }

    pub fn row(&self, row: usize) -> &[Cell] {
        let (Some(&start), Some(&end)) = (self.starts.get(row), self.starts.get(row + 1)) else {
            return &[];
        };
        self.cells.get(start as usize..end as usize).unwrap_or(&[])
    }

    /// Every cell, row by row.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Where shown row `row`'s cells start among [`Self::cells`].
    pub fn row_start(&self, row: usize) -> usize {
        self.starts
            .get(row)
            .map_or(self.cells.len(), |start| *start as usize)
    }

    /// The shown row the cell at `index` among [`Self::cells`] is in.
    pub fn row_of(&self, index: usize) -> usize {
        self.starts
            .partition_point(|start| *start as usize <= index)
            .saturating_sub(1)
    }

    /// A cell's text as the sheet shows it, and whether it is a number
    /// (drawn to the right).
    pub fn display(&self, cell: Cell) -> (Cow<'_, str>, bool) {
        match cell.kind() {
            Kind::Shared => (Cow::Borrowed(self.book.shared.get(cell.value)), false),
            Kind::Own => (Cow::Borrowed(self.own.get(cell.value)), false),
            Kind::Bool => (
                Cow::Borrowed(if cell.value == 0 { "FALSE" } else { "TRUE" }),
                false,
            ),
            Kind::Number => {
                let value = self.values.get(cell.value as usize).copied().unwrap_or(0.0);
                let format = self
                    .book
                    .formats
                    .get(cell.style())
                    .unwrap_or(&Format::General);
                (
                    Cow::Owned(format_value(value, format, self.book.date1904)),
                    true,
                )
            }
        }
    }

    /// The cells' text for Copy, tab separated, row by row.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for row in 0..self.rows() {
            let mut column = 0;
            for &cell in self.row(row) {
                while column < cell.column {
                    out.push('\t');
                    column += 1;
                }
                out.push_str(&self.display(cell).0);
            }
            out.push('\n');
        }
        out
    }
}

/// A column's letters: 0 is A, 26 is AA.
pub fn column_name(index: usize) -> String {
    let mut index = index + 1;
    let mut name = Vec::new();
    while index > 0 {
        let rest = (index - 1) % 26;
        name.push(b'A' + rest as u8);
        index = (index - 1) / 26;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// The column of a reference such as `AB12`.
fn column_of(reference: &str) -> Option<usize> {
    let mut column = 0usize;
    let mut letters = 0;
    for byte in reference.bytes() {
        if byte.is_ascii_alphabetic() {
            column = column * 26 + usize::from(byte.to_ascii_uppercase() - b'A' + 1);
            letters += 1;
            if letters > 4 {
                return None;
            }
        } else {
            break;
        }
    }
    (letters > 0).then(|| column - 1)
}

pub(super) fn read(zip: &mut Zip) -> std::io::Result<(Document, String, usize)> {
    let main = "xl/workbook.xml";
    let rels = relationships(zip, main);
    let (sheets, date1904) =
        read_workbook(zip, main, &rels).ok_or_else(|| super::invalid("No workbook in the file"))?;
    let shared = read_shared(zip, &shared_part(&rels));
    let formats = read_formats(zip, &styles_part(&rels));
    let book = Arc::new(Book {
        shared,
        formats,
        date1904,
    });
    let mut out = Out::default();
    let mut budget = MAX_CELLS;
    let count = sheets.len();
    for (name, part_name) in sheets {
        let sheet = read_sheet(zip, &part_name, name, &book, &mut budget);
        let mut heading = Inline::default();
        heading.push(&sheet.name, &Style::default());
        out.heading(2, heading);
        out.push(Block::Sheet(Arc::new(sheet)));
    }
    Ok((out.finish(), String::new(), count))
}

fn shared_part(rels: &HashMap<String, (String, bool)>) -> String {
    rels.values()
        .map(|(target, _)| target)
        .find(|target| target.to_ascii_lowercase().ends_with("sharedstrings.xml"))
        .cloned()
        .unwrap_or_else(|| "xl/sharedStrings.xml".to_owned())
}

fn styles_part(rels: &HashMap<String, (String, bool)>) -> String {
    rels.values()
        .map(|(target, _)| target)
        .find(|target| target.to_ascii_lowercase().ends_with("styles.xml"))
        .cloned()
        .unwrap_or_else(|| "xl/styles.xml".to_owned())
}

/// The visible sheets' names and parts, in tab order, and whether dates
/// count from 1904.
fn read_workbook(
    zip: &mut Zip,
    main: &str,
    rels: &HashMap<String, (String, bool)>,
) -> Option<(Vec<(String, String)>, bool)> {
    let source = part(zip, main)?;
    let mut reader = xml::reader(source);
    let mut buf = Vec::new();
    let mut sheets = Vec::new();
    let mut date1904 = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(element) | Event::Empty(element)) => {
                match element.local_name().as_ref() {
                    b"workbookPr" => {
                        date1904 = xml::attr(&element, b"date1904")
                            .is_some_and(|v| v == "1" || v == "true");
                    }
                    b"sheet" => {
                        let hidden =
                            xml::attr(&element, b"state").is_some_and(|state| state != "visible");
                        let name = xml::attr(&element, b"name").unwrap_or_default();
                        let target = xml::relation(&element, b"id")
                            .and_then(|id| rels.get(&id))
                            .filter(|(_, external)| !*external)
                            .map(|(target, _)| target.clone());
                        if let (false, Some(target)) = (hidden, target) {
                            sheets.push((name, target));
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Some((sheets, date1904))
}

fn read_shared(zip: &mut Zip, name: &str) -> Strings {
    let mut strings = Strings::default();
    let Some(source) = part(zip, name) else {
        return strings;
    };
    let mut reader = xml::reader(source);
    let mut buf = Vec::new();
    let mut current = String::new();
    let mut in_text = false;
    let mut skip = 0usize;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(element)) => {
                if skip > 0 {
                    skip += 1;
                } else {
                    match element.local_name().as_ref() {
                        b"si" => current.clear(),
                        b"t" => in_text = true,
                        // Phonetic readings repeat the text in another script.
                        b"rPh" | b"phoneticPr" => skip = 1,
                        _ => {}
                    }
                }
            }
            Ok(Event::Empty(element)) if skip == 0 && element.local_name().as_ref() == b"si" => {
                strings.push("");
            }
            Ok(Event::End(element)) => {
                if skip > 0 {
                    skip -= 1;
                } else {
                    match element.local_name().as_ref() {
                        b"t" => in_text = false,
                        b"si" => {
                            strings.push(&current);
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::Text(text)) if in_text && skip == 0 => current.push_str(&xml::text(&text)),
            Ok(Event::GeneralRef(reference)) if in_text && skip == 0 => {
                if let Some(text) = xml::reference(&reference) {
                    current.push_str(&text);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    strings.shrink();
    strings
}

/// Each cell style's number format, by style index.
fn read_formats(zip: &mut Zip, name: &str) -> Vec<Format> {
    let Some(source) = part(zip, name) else {
        return Vec::new();
    };
    let mut reader = xml::reader(source);
    let mut buf = Vec::new();
    let mut codes: HashMap<u32, String> = HashMap::new();
    let mut ids: Vec<u32> = Vec::new();
    let mut in_cell_xfs = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(element)) if element.local_name().as_ref() == b"cellXfs" => {
                in_cell_xfs = true;
            }
            Ok(Event::End(element)) if element.local_name().as_ref() == b"cellXfs" => {
                in_cell_xfs = false;
            }
            Ok(Event::Start(element) | Event::Empty(element)) => {
                match element.local_name().as_ref() {
                    b"numFmt" => {
                        if let (Some(id), Some(code)) = (
                            xml::attr(&element, b"numFmtId").and_then(|v| v.parse().ok()),
                            xml::attr(&element, b"formatCode"),
                        ) {
                            codes.insert(id, code);
                        }
                    }
                    b"xf" if in_cell_xfs => {
                        ids.push(
                            xml::attr(&element, b"numFmtId")
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(0),
                        );
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    let mut parsed: HashMap<u32, Format> = HashMap::new();
    ids.into_iter()
        .map(|id| {
            parsed
                .entry(id)
                .or_insert_with(|| match codes.get(&id) {
                    Some(code) => parse_format(code),
                    None => builtin(id),
                })
                .clone()
        })
        .collect()
}

/// The formats every workbook knows by number.
fn builtin(id: u32) -> Format {
    match id {
        1 => parse_format("0"),
        2 => parse_format("0.00"),
        3 | 5 | 6 | 37 | 38 | 41 | 42 => parse_format("#,##0"),
        4 | 7 | 8 | 39 | 40 | 43 | 44 => parse_format("#,##0.00"),
        9 => parse_format("0%"),
        10 => parse_format("0.00%"),
        11 => parse_format("0.00E+00"),
        12 => parse_format("# ?/?"),
        13 => parse_format("# ??/??"),
        14..=17 | 27..=36 | 50..=58 => parse_format("yyyy-mm-dd"),
        46 => parse_format("[h]:mm:ss"),
        48 => parse_format("##0.0E+0"),
        18..=21 | 45 | 47 => parse_format("hh:mm:ss"),
        22 => parse_format("yyyy-mm-dd hh:mm"),
        49 => Format::Text,
        _ => Format::General,
    }
}

fn parse_format(code: &str) -> Format {
    // The first section formats positive numbers and zero; the others
    // (negatives, zero, text) are rare enough to show as the first.
    let mut section = String::new();
    let mut quoted = false;
    let mut chars = code.chars().peekable();
    let mut literal_prefix = String::new();
    let mut literal_suffix = String::new();
    let mut seen_digit = false;
    // Commas since the last digit: between digits they group thousands,
    // after the last one each divides by a thousand.
    let mut commas = 0u8;
    let mut scale = 0u8;
    let mut thousands = false;
    let mut elapsed: Option<(char, u8)> = None;
    let mut exponent_plus: Option<bool> = None;
    let mut mixed = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {
                if seen_digit {
                    literal_suffix.push(c);
                } else {
                    literal_prefix.push(c);
                }
            }
            ';' => break,
            '\\' => {
                if let Some(next) = chars.next() {
                    if seen_digit {
                        literal_suffix.push(next);
                    } else {
                        literal_prefix.push(next);
                    }
                }
            }
            '[' => {
                // A colour, a condition or a currency: `[$€-407]` is €.
                let mut inner = String::new();
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    inner.push(c);
                }
                if let Some(currency) = inner.strip_prefix('$') {
                    let symbol = currency.split('-').next().unwrap_or("");
                    if seen_digit {
                        literal_suffix.push_str(symbol);
                    } else {
                        literal_prefix.push_str(symbol);
                    }
                } else if let Some(unit) = inner.chars().next().map(|c| c.to_ascii_lowercase())
                    && matches!(unit, 'h' | 'm' | 's')
                    && inner.chars().all(|c| c.to_ascii_lowercase() == unit)
                {
                    elapsed = Some((unit, inner.len().min(9) as u8));
                }
            }
            '_' | '*' => {
                // Padding: the next character only sets a width.
                chars.next();
            }
            '0' | '#' | '?' => {
                seen_digit = true;
                thousands |= commas > 0;
                commas = 0;
                section.push(c);
            }
            ',' if seen_digit => commas = commas.saturating_add(1),
            '.' if seen_digit => {
                scale = scale.saturating_add(commas);
                commas = 0;
                section.push(c);
            }
            'e' | 'E' if seen_digit && matches!(chars.peek(), Some('+' | '-')) => {
                exponent_plus = Some(chars.next() == Some('+'));
                section.push('e');
            }
            '/' if seen_digit => {
                // What stands between the whole number and the fraction.
                mixed = !literal_suffix.is_empty();
                literal_suffix.clear();
                section.push(c);
            }
            '$' | '€' | '£' | '¥' | '₹' | '-' | '+' | '(' | ')' | ' ' | ':' | '/' => {
                if c == ':' || c == '/' || !seen_digit && !section.is_empty() {
                    section.push(c);
                } else if seen_digit {
                    literal_suffix.push(c);
                } else {
                    literal_prefix.push(c);
                }
            }
            _ => section.push(c),
        }
    }
    let lower = section.to_ascii_lowercase();
    if lower == "general" || lower.is_empty() && !seen_digit && elapsed.is_none() {
        return Format::General;
    }
    if lower == "@" {
        return Format::Text;
    }
    let has = |c: char| lower.contains(c);
    if let Some((unit, width)) = elapsed {
        return Format::Elapsed {
            unit,
            width,
            minutes: unit == 'h' && has('m'),
            seconds: unit != 's' && has('s'),
        };
    }
    if has('y') || has('d') || has('h') || has('s') || (has('m') && !has('e') && !seen_digit) {
        let time = has('h') || has('s');
        let date = has('y') || has('d') || (has('m') && !time);
        return Format::Date {
            date,
            time,
            seconds: has('s'),
        };
    }
    if seen_digit && let Some((_, below)) = lower.split_once('/') {
        let digits: String = below
            .chars()
            .take_while(|c| c.is_ascii_digit() || matches!(c, '#' | '?'))
            .collect();
        let fixed = digits.parse::<u32>().ok().filter(|n| *n > 0);
        return Format::Fraction {
            mixed,
            denominator: fixed.unwrap_or(10u32.pow(digits.len().clamp(1, 3) as u32) - 1),
            fixed: fixed.is_some(),
        };
    }
    let decimals = lower
        .split_once('.')
        .map(|(_, rest)| {
            rest.chars()
                .take_while(|c| matches!(c, '0' | '#' | '?'))
                .count()
        })
        .unwrap_or(0)
        .min(15) as u8;
    if let Some(plus) = exponent_plus {
        let digits = |text: &str| {
            text.chars()
                .filter(|c| matches!(c, '0' | '#' | '?'))
                .count()
        };
        let (mantissa, exponent) = lower.split_once('e').unwrap_or((&lower, ""));
        let whole = mantissa.split('.').next().unwrap_or("");
        return Format::Scientific {
            whole: digits(whole).clamp(1, 15) as u8,
            decimals,
            exponent: digits(exponent).clamp(1, 3) as u8,
            plus,
        };
    }
    Format::Number {
        decimals,
        thousands,
        percent: has('%'),
        scale: scale.saturating_add(commas),
        prefix: literal_prefix.trim_end().to_owned(),
        suffix: literal_suffix
            .trim_start()
            .trim_end_matches(['(', ')'])
            .to_owned(),
    }
}

/// `value` in `format`, as the sheet shows it.
fn format_value(value: f64, format: &Format, date1904: bool) -> String {
    match format {
        Format::General | Format::Text => general(value),
        Format::Number {
            decimals,
            thousands,
            percent,
            scale,
            prefix,
            suffix,
        } => {
            let shown = if *percent { value * 100.0 } else { value };
            let shown = shown / 1000f64.powi(i32::from(*scale));
            let decimals = usize::from(*decimals);
            let mut digits = format!("{:.decimals$}", shown.abs());
            if *thousands {
                digits = group(&digits);
            }
            let sign = if shown < 0.0 && shown.abs() >= 0.5 * 10f64.powi(-(decimals as i32)) {
                "-"
            } else {
                ""
            };
            format!(
                "{sign}{prefix}{digits}{}{suffix}",
                if *percent { "%" } else { "" }
            )
        }
        Format::Scientific {
            whole,
            decimals,
            exponent,
            plus,
        } => scientific(value, *whole, *decimals, *exponent, *plus),
        Format::Fraction {
            mixed,
            denominator,
            fixed,
        } => fraction(value, *mixed, *denominator, *fixed),
        Format::Elapsed {
            unit,
            width,
            minutes,
            seconds,
        } => elapsed(value, *unit, *width, *minutes, *seconds),
        Format::Date {
            date,
            time,
            seconds,
        } => date_time(value, *date, *time, *seconds, date1904).unwrap_or_else(|| general(value)),
    }
}

/// `value` as `1.23E+05`. With more than one digit before the point the
/// exponent goes in steps of them, as `##0.0E+0` counts in thousands.
fn scientific(value: f64, whole: u8, decimals: u8, exponent: u8, plus: bool) -> String {
    if !value.is_finite() {
        return general(value);
    }
    let step = i32::from(whole);
    let decimals = usize::from(decimals);
    let mut power = if value == 0.0 {
        0
    } else {
        (value.abs().log10().floor() as i32).div_euclid(step) * step
    };
    let digits = |power: i32| format!("{:.decimals$}", value.abs() / 10f64.powi(power));
    let mut mantissa = digits(power);
    // Rounding may carry into another digit: 9.99 is 1.0E+01, not 10.0E+00.
    if mantissa
        .parse::<f64>()
        .is_ok_and(|shown| shown >= 10f64.powi(step))
    {
        power += step;
        mantissa = digits(power);
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let mark = match power {
        ..0 => "-",
        _ if plus => "+",
        _ => "",
    };
    let width = usize::from(exponent);
    format!("{sign}{mantissa}E{mark}{:0width$}", power.unsigned_abs())
}

/// `value` as `1 1/2`: with `fixed`, in parts of `denominator`, otherwise as
/// the nearest fraction with a denominator no larger.
fn fraction(value: f64, mixed: bool, denominator: u32, fixed: bool) -> String {
    let magnitude = value.abs();
    if !magnitude.is_finite() || magnitude >= 1e12 {
        return general(value);
    }
    let base = if mixed { magnitude.trunc() } else { 0.0 };
    let part = magnitude - base;
    let (mut above, mut below) = (0.0, 1);
    let mut closest = f64::INFINITY;
    let first = if fixed { denominator } else { 1 };
    for candidate in first..=denominator {
        let numerator = (part * f64::from(candidate)).round();
        let error = (part - numerator / f64::from(candidate)).abs();
        // Only a clearly nearer one: 2/4 is no better than 1/2.
        if error + 1e-12 < closest {
            closest = error;
            (above, below) = (numerator, candidate);
        }
    }
    let mut base = base as u64;
    let mut above = above as u64;
    if mixed && above == u64::from(below) {
        base += 1;
        above = 0;
    }
    let sign = if value < 0.0 && (base > 0 || above > 0) {
        "-"
    } else {
        ""
    };
    match (base, above) {
        (_, 0) => format!("{sign}{base}"),
        (0, _) => format!("{sign}{above}/{below}"),
        _ => format!("{sign}{base} {above}/{below}"),
    }
}

/// A length of time in days as `[h]:mm` shows it: 1.5 is `36:00`.
fn elapsed(value: f64, unit: char, width: u8, minutes: bool, seconds: bool) -> String {
    let total = (value.abs() * 86_400.0).round();
    if !total.is_finite() || total >= 1e15 {
        return general(value);
    }
    let total = total as u64;
    let count = match unit {
        'h' => total / 3600,
        'm' => total / 60,
        _ => total,
    };
    let width = usize::from(width);
    let sign = if value < 0.0 && total > 0 { "-" } else { "" };
    let mut out = format!("{sign}{count:0width$}");
    if minutes {
        out.push_str(&format!(":{:02}", total / 60 % 60));
    }
    if seconds {
        out.push_str(&format!(":{:02}", total % 60));
    }
    out
}

/// A number the way General shows it: whole numbers whole, others to ten
/// significant digits, very large or small ones in E notation.
fn general(value: f64) -> String {
    if !value.is_finite() {
        return "#NUM!".to_owned();
    }
    if value == value.trunc() && value.abs() < 1e15 {
        return format!("{value:.0}");
    }
    let magnitude = value.abs();
    if magnitude >= 1e11 || magnitude < 1e-9 {
        let text = format!("{value:.5E}");
        let (mantissa, exponent) = text.split_once('E').unwrap_or((&text, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exponent: i32 = exponent.parse().unwrap_or(0);
        return format!(
            "{mantissa}E{}{:02}",
            if exponent < 0 { '-' } else { '+' },
            exponent.abs()
        );
    }
    let integer_digits = if magnitude >= 1.0 {
        magnitude.log10().floor() as i32 + 1
    } else {
        1
    };
    let decimals = (10 - integer_digits).clamp(0, 10) as usize;
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// `1234567.89` as `1,234,567.89`.
fn group(digits: &str) -> String {
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let mut out = String::with_capacity(digits.len() + whole.len() / 3);
    for (index, c) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// A serial date as `2024-03-15`, `14:05` or both.
fn date_time(serial: f64, date: bool, time: bool, seconds: bool, date1904: bool) -> Option<String> {
    if !serial.is_finite() || !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let mut days = serial.floor() as i64;
    let mut seconds_of_day = ((serial - serial.floor()) * 86_400.0).round() as i64;
    if seconds_of_day >= 86_400 {
        seconds_of_day -= 86_400;
        days += 1;
    }
    // Days since 1970-01-01. Excel's 1900 system counts a 29 February 1900
    // that never was, so serials from 61 on are one ahead.
    let epoch_days = if date1904 {
        days - 24_107
    } else if days >= 61 {
        days - 25_569
    } else {
        days - 25_568
    };
    let (year, month, day) = civil(epoch_days);
    let clock = if seconds {
        format!(
            "{:02}:{:02}:{:02}",
            seconds_of_day / 3600,
            seconds_of_day / 60 % 60,
            seconds_of_day % 60
        )
    } else {
        format!(
            "{:02}:{:02}",
            seconds_of_day / 3600,
            seconds_of_day / 60 % 60
        )
    };
    Some(match (date, time) {
        (true, true) => format!("{year:04}-{month:02}-{day:02} {clock}"),
        (false, true) => clock,
        _ => format!("{year:04}-{month:02}-{day:02}"),
    })
}

/// The calendar date of a day count from 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

struct Reading {
    numbers: Vec<u32>,
    starts: Vec<u32>,
    cells: Vec<Cell>,
    values: Vec<f64>,
    own: Strings,
    /// Width in characters each column's widest cell needs, from the first
    /// rows.
    chars: Vec<u16>,
    widths: HashMap<usize, f32>,
    cut: bool,
}

/// Rows whose text sets the columns' widths.
const MEASURED_ROWS: usize = 2_000;

fn read_sheet(
    zip: &mut Zip,
    name: &str,
    title: String,
    book: &Arc<Book>,
    budget: &mut usize,
) -> Sheet {
    let mut reading = Reading {
        numbers: Vec::new(),
        starts: Vec::new(),
        cells: Vec::new(),
        values: Vec::new(),
        own: Strings::default(),
        chars: Vec::new(),
        widths: HashMap::new(),
        cut: false,
    };
    if let Some(source) = part(zip, name) {
        let mut reader = xml::reader(source);
        let mut buf = Vec::new();
        let mut cell: Option<(usize, Option<String>, u16)> = None;
        let mut value = String::new();
        let mut in_value = false;
        let mut row_number = 0u32;
        let mut row_hidden = false;
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(element)) => match element.local_name().as_ref() {
                    b"row" => {
                        (row_number, row_hidden) = start_row(&element, row_number);
                        if !row_hidden {
                            reading.begin_row(row_number);
                        }
                    }
                    b"c" if !row_hidden => {
                        cell = start_cell(&element, &reading);
                        value.clear();
                    }
                    b"v" | b"t" => in_value = cell.is_some(),
                    _ => {}
                },
                Ok(Event::Empty(element)) => match element.local_name().as_ref() {
                    b"row" => {
                        (row_number, _) = start_row(&element, row_number);
                    }
                    b"col" => read_column(&element, &mut reading.widths),
                    _ => {}
                },
                Ok(Event::End(element)) => match element.local_name().as_ref() {
                    b"v" | b"t" => in_value = false,
                    b"c" => {
                        if let Some((column, kind, style)) = cell.take() {
                            if *budget == 0 {
                                reading.cut = true;
                                break;
                            }
                            if reading.add(book, column, kind.as_deref(), style, &value) {
                                *budget -= 1;
                            }
                        }
                    }
                    b"sheetData" => break,
                    _ => {}
                },
                Ok(Event::Text(text)) if in_value => value.push_str(&xml::text(&text)),
                Ok(Event::GeneralRef(reference)) if in_value => {
                    if let Some(text) = xml::reference(&reference) {
                        value.push_str(&text);
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
    }
    reading.finish(title, book)
}

/// A row's number and whether it is hidden.
fn start_row(element: &BytesStart<'_>, previous: u32) -> (u32, bool) {
    let number = xml::attr(element, b"r")
        .and_then(|v| v.parse().ok())
        .unwrap_or(previous + 1);
    let hidden = xml::attr(element, b"hidden").is_some_and(|v| v == "1" || v == "true");
    (number, hidden)
}

/// A cell's column, type and style; `None` past the shown columns.
fn start_cell(element: &BytesStart<'_>, reading: &Reading) -> Option<(usize, Option<String>, u16)> {
    let column = match xml::attr(element, b"r").and_then(|r| column_of(&r)) {
        Some(column) => column,
        // A cell without a reference follows the one before it.
        None => {
            let start = *reading.starts.last()? as usize;
            reading.cells[start..]
                .last()
                .map_or(0, |cell| usize::from(cell.column) + 1)
        }
    };
    if column >= MAX_COLUMNS {
        return None;
    }
    let style = xml::attr(element, b"s")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0u16);
    Some((column, xml::attr(element, b"t"), style))
}

/// A `<col>` entry's width, in characters, for the columns it covers.
fn read_column(element: &BytesStart<'_>, widths: &mut HashMap<usize, f32>) {
    let number = |key| xml::attr(element, key).and_then(|v| v.parse::<usize>().ok());
    let (Some(min), Some(max)) = (number(b"min"), number(b"max")) else {
        return;
    };
    let Some(width) = xml::attr(element, b"width").and_then(|v| v.parse::<f32>().ok()) else {
        return;
    };
    let hidden = xml::attr(element, b"hidden").is_some_and(|v| v == "1" || v == "true");
    for column in min.max(1)..=max.min(MAX_COLUMNS) {
        widths.insert(column - 1, if hidden { 0.0 } else { width });
    }
}

impl Reading {
    fn begin_row(&mut self, number: u32) {
        self.numbers.push(number);
        self.starts.push(self.cells.len() as u32);
    }

    /// Adds one cell; false when it has no value to show.
    fn add(
        &mut self,
        book: &Book,
        column: usize,
        kind: Option<&str>,
        style: u16,
        value: &str,
    ) -> bool {
        if self.starts.is_empty() {
            self.begin_row(1);
        }
        let column16 = column as u16;
        let (kind, index, chars) = match kind {
            Some("s") => {
                let Ok(index) = value.trim().parse::<u32>() else {
                    return false;
                };
                let chars = if self.numbers.len() <= MEASURED_ROWS {
                    book.shared.get(index).chars().take(80).count()
                } else {
                    0
                };
                (Kind::Shared, index, chars)
            }
            Some("b") => (Kind::Bool, u32::from(value.trim() == "1"), 5),
            Some("str" | "inlineStr" | "e" | "d") => {
                if value.is_empty() {
                    return false;
                }
                let chars = value.chars().take(80).count();
                (Kind::Own, self.own.push(value), chars)
            }
            _ => {
                let Ok(number) = value.trim().parse::<f64>() else {
                    if value.is_empty() {
                        return false;
                    }
                    let chars = value.chars().take(80).count();
                    let index = self.own.push(value);
                    self.cells
                        .push(Cell::new(column16, Kind::Own, style, index));
                    self.measure(column, chars);
                    return true;
                };
                self.values.push(number);
                let chars = if self.numbers.len() <= MEASURED_ROWS {
                    let format = book
                        .formats
                        .get(usize::from(style))
                        .unwrap_or(&Format::General);
                    format_value(number, format, book.date1904).chars().count()
                } else {
                    0
                };
                (Kind::Number, (self.values.len() - 1) as u32, chars)
            }
        };
        self.cells.push(Cell::new(column16, kind, style, index));
        self.measure(column, chars);
        true
    }

    fn measure(&mut self, column: usize, chars: usize) {
        if self.chars.len() <= column {
            self.chars.resize(column + 1, 0);
        }
        let longest = chars.min(usize::from(u16::MAX)) as u16;
        let slot = &mut self.chars[column];
        *slot = (*slot).max(longest);
    }

    fn finish(mut self, name: String, book: &Arc<Book>) -> Sheet {
        self.starts.push(self.cells.len() as u32);
        // Columns run to the last one with a value; a width set for a
        // column past it draws nothing.
        let columns = (0..self.chars.len())
            .map(|column| {
                let chars = match self.widths.get(&column) {
                    Some(width) => *width,
                    None => {
                        f32::from(self.chars.get(column).copied().unwrap_or(0)).clamp(4.0, 40.0)
                    }
                };
                if chars <= 0.0 {
                    0.0
                } else {
                    chars.min(60.0) * CHAR_WIDTH + CELL_PADDING
                }
            })
            .collect();
        self.cells.shrink_to_fit();
        self.values.shrink_to_fit();
        self.own.shrink();
        Sheet {
            name,
            columns,
            numbers: self.numbers,
            starts: self.starts,
            cells: self.cells,
            values: self.values,
            own: self.own,
            book: Arc::clone(book),
            cut: self.cut,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_named_like_a_spreadsheet() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
        assert_eq!(column_of("A1"), Some(0));
        assert_eq!(column_of("AB12"), Some(27));
        assert_eq!(column_of("12"), None);
    }

    #[test]
    fn numbers_show_in_their_format() {
        assert_eq!(
            format_value(1234567.891, &parse_format("#,##0.00"), false),
            "1,234,567.89"
        );
        assert_eq!(format_value(0.256, &parse_format("0.0%"), false), "25.6%");
        assert_eq!(format_value(42.0, &parse_format("General"), false), "42");
        assert_eq!(
            format_value(1.0 / 3.0, &Format::General, false),
            "0.333333333"
        );
        assert_eq!(
            format_value(-5.5, &parse_format("\"$\"#,##0.00"), false),
            "-$5.50"
        );
        assert_eq!(
            format_value(1234.5, &parse_format("[$€-407]#,##0.00"), false),
            "€1,234.50"
        );
    }

    #[test]
    fn scaled_scientific_fraction_and_elapsed_formats_keep_their_value() {
        let shown = |value: f64, code: &str| format_value(value, &parse_format(code), false);
        // A comma after the digits divides by a thousand.
        assert_eq!(shown(1_234_567.0, "#,##0,"), "1,235");
        assert_eq!(shown(1_234_567.0, "0.0,,\"M\""), "1.2M");
        assert_eq!(shown(1_234_567.0, "0,.0"), "1234.6");
        assert_eq!(shown(1_234_567.0, "#,##0"), "1,234,567");

        assert_eq!(shown(123_456.0, "0.00E+00"), "1.23E+05");
        assert_eq!(shown(-0.000_123, "0.00E+00"), "-1.23E-04");
        assert_eq!(shown(123_456.0, "0.0E-0"), "1.2E5");
        assert_eq!(shown(9.99, "0.0E+00"), "1.0E+01");
        assert_eq!(shown(0.0, "0.00E+00"), "0.00E+00");
        assert_eq!(shown(123_456.0, "##0.0E+0"), "123.5E+3");

        assert_eq!(shown(1.5, "# ?/?"), "1 1/2");
        assert_eq!(shown(-0.25, "# ?/?"), "-1/4");
        assert_eq!(shown(2.0, "# ?/?"), "2");
        assert_eq!(shown(0.99, "# ?/?"), "1");
        assert_eq!(shown(1.0 / 3.0, "# ??/??"), "1/3");
        assert_eq!(shown(1.5, "?/?"), "3/2");
        assert_eq!(shown(1.5, "# ?/4"), "1 2/4");
        assert_eq!(shown(0.3, "# ?/10"), "3/10");

        assert_eq!(shown(1.5, "[h]:mm"), "36:00");
        assert_eq!(shown(1.5, "[h]:mm:ss;@"), "36:00:00");
        assert_eq!(shown(0.0625, "[mm]:ss"), "90:00");
        assert_eq!(shown(1.0, "[s]"), "86400");
        assert_eq!(shown(1.0, "[h]"), "24");
        assert_eq!(format_value(1.5, &builtin(46), false), "36:00:00");
        assert_eq!(format_value(1.5, &builtin(12), false), "1 1/2");

        // A colour or a locale in brackets is not a length of time.
        assert_eq!(shown(5.0, "[Red]0.0"), "5.0");
        assert_eq!(shown(45366.0, "[$-409]mmm d, yyyy"), "2024-03-15");
    }

    #[test]
    fn dates_count_like_excel() {
        let date = parse_format("yyyy-mm-dd");
        assert_eq!(format_value(45366.0, &date, false), "2024-03-15");
        assert_eq!(format_value(1.0, &date, false), "1900-01-01");
        assert_eq!(format_value(61.0, &date, false), "1900-03-01");
        assert_eq!(format_value(0.0, &date, true), "1904-01-01");
        let time = parse_format("h:mm");
        assert_eq!(format_value(0.5, &time, false), "12:00");
        assert_eq!(
            format_value(45366.75, &builtin(22), false),
            "2024-03-15 18:00"
        );
        assert!(matches!(
            parse_format("m/d/yy"),
            Format::Date {
                date: true,
                time: false,
                ..
            }
        ));
    }
}
