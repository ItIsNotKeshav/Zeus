//! A small, fast highlighter for the code in Markdown documents, and for the
//! Markdown source itself. It knows the shape of the common languages
//! (comments, strings, numbers, keywords, types, calls), not their grammar:
//! enough to read code at a glance, the way a chat reader needs it.

use std::ops::Range;

/// What a stretch of code is, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Type,
    Function,
    String,
    Number,
    Comment,
    /// Markup: a tag, a heading's marks, a list's bullet.
    Markup,
    /// A Markdown heading's line, or bold text.
    Heading,
    Inserted,
    Deleted,
}

struct Lang {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static [&'static str],
    /// Words drawn as numbers: true, false, null and the like.
    literals: &'static [&'static str],
    /// Whether a capitalised word is a type.
    capital_types: bool,
    /// Whether `$name` is a variable worth marking (shells, PHP).
    dollar_vars: bool,
}

const C_LIKE_LITERALS: &[&str] = &[
    "true",
    "false",
    "null",
    "nullptr",
    "undefined",
    "NULL",
    "nil",
];

const RUST: Lang = Lang {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"'],
    keywords: &[
        "as",
        "async",
        "await",
        "break",
        "const",
        "continue",
        "crate",
        "dyn",
        "else",
        "enum",
        "extern",
        "fn",
        "for",
        "if",
        "impl",
        "in",
        "let",
        "loop",
        "match",
        "mod",
        "move",
        "mut",
        "pub",
        "ref",
        "return",
        "self",
        "Self",
        "static",
        "struct",
        "super",
        "trait",
        "type",
        "unsafe",
        "use",
        "where",
        "while",
        "yield",
        "macro_rules",
    ],
    literals: &["true", "false", "None", "Some", "Ok", "Err"],
    capital_types: true,
    dollar_vars: false,
};

const C_FAMILY: Lang = Lang {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '\''],
    keywords: &[
        "auto",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "constexpr",
        "continue",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "explicit",
        "extern",
        "final",
        "finally",
        "for",
        "friend",
        "goto",
        "if",
        "inline",
        "interface",
        "namespace",
        "new",
        "operator",
        "override",
        "package",
        "private",
        "protected",
        "public",
        "register",
        "return",
        "sizeof",
        "static",
        "struct",
        "switch",
        "template",
        "this",
        "throw",
        "throws",
        "try",
        "typedef",
        "typename",
        "union",
        "using",
        "virtual",
        "volatile",
        "while",
        "import",
        "extends",
        "implements",
        "abstract",
        "synchronized",
        "instanceof",
        "var",
        "val",
        "fun",
        "func",
        "go",
        "defer",
        "chan",
        "select",
        "range",
        "map",
        "type",
        "let",
        "guard",
        "init",
        "self",
        "super",
        "struct",
        "protocol",
        "extension",
        "internal",
        "open",
        "lazy",
        "weak",
        "async",
        "await",
        "is",
        "as",
        "in",
        "out",
        "when",
        "object",
        "companion",
        "data",
        "sealed",
        "override",
        "readonly",
        "event",
        "delegate",
        "foreach",
        "lock",
        "checked",
        "fixed",
        "yield",
        "void",
        "int",
        "char",
        "float",
        "double",
        "long",
        "short",
        "signed",
        "unsigned",
        "bool",
        "boolean",
        "byte",
        "string",
    ],
    literals: C_LIKE_LITERALS,
    capital_types: true,
    dollar_vars: false,
};

const JAVASCRIPT: Lang = Lang {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '\'', '`'],
    keywords: &[
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "default",
        "delete",
        "do",
        "else",
        "export",
        "extends",
        "finally",
        "for",
        "from",
        "function",
        "if",
        "import",
        "in",
        "instanceof",
        "let",
        "new",
        "of",
        "return",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
        "interface",
        "type",
        "enum",
        "implements",
        "private",
        "public",
        "protected",
        "readonly",
        "declare",
        "namespace",
        "abstract",
        "as",
        "keyof",
        "satisfies",
    ],
    literals: &["true", "false", "null", "undefined", "NaN", "Infinity"],
    capital_types: true,
    dollar_vars: false,
};

const PYTHON: Lang = Lang {
    line_comments: &["#"],
    block_comment: None,
    quotes: &['"', '\''],
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
        "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
        "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
        "yield", "match", "case", "self",
    ],
    literals: &["True", "False", "None"],
    capital_types: true,
    dollar_vars: false,
};

const RUBY: Lang = Lang {
    line_comments: &["#"],
    block_comment: None,
    quotes: &['"', '\''],
    keywords: &[
        "alias",
        "and",
        "begin",
        "break",
        "case",
        "class",
        "def",
        "defined?",
        "do",
        "else",
        "elsif",
        "end",
        "ensure",
        "for",
        "if",
        "in",
        "module",
        "next",
        "not",
        "or",
        "redo",
        "rescue",
        "retry",
        "return",
        "self",
        "super",
        "then",
        "undef",
        "unless",
        "until",
        "when",
        "while",
        "yield",
        "require",
        "attr_accessor",
        "attr_reader",
        "private",
    ],
    literals: &["true", "false", "nil"],
    capital_types: true,
    dollar_vars: false,
};

const SHELL: Lang = Lang {
    line_comments: &["#"],
    block_comment: None,
    quotes: &['"', '\''],
    keywords: &[
        "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
        "in", "function", "return", "local", "export", "readonly", "set", "unset", "shift", "exit",
        "source", "alias", "echo", "cd", "sudo", "let", "declare",
    ],
    literals: &["true", "false"],
    capital_types: false,
    dollar_vars: true,
};

const POWERSHELL: Lang = Lang {
    line_comments: &["#"],
    block_comment: Some(("<#", "#>")),
    quotes: &['"', '\''],
    keywords: &[
        "begin", "break", "catch", "class", "continue", "do", "else", "elseif", "end", "exit",
        "filter", "finally", "for", "foreach", "function", "if", "in", "param", "process",
        "return", "switch", "throw", "trap", "try", "until", "while",
    ],
    literals: &["$true", "$false", "$null"],
    capital_types: false,
    dollar_vars: true,
};

const DATA: Lang = Lang {
    line_comments: &["#", "//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '\''],
    keywords: &[],
    literals: &["true", "false", "null", "yes", "no", "on", "off", "~"],
    capital_types: false,
    dollar_vars: false,
};

const SQL: Lang = Lang {
    line_comments: &["--"],
    block_comment: Some(("/*", "*/")),
    quotes: &['\'', '"'],
    keywords: &[
        "select",
        "from",
        "where",
        "and",
        "or",
        "not",
        "insert",
        "into",
        "values",
        "update",
        "set",
        "delete",
        "create",
        "table",
        "index",
        "view",
        "drop",
        "alter",
        "add",
        "join",
        "left",
        "right",
        "inner",
        "outer",
        "on",
        "as",
        "group",
        "by",
        "order",
        "having",
        "limit",
        "offset",
        "distinct",
        "union",
        "all",
        "primary",
        "key",
        "foreign",
        "references",
        "default",
        "in",
        "is",
        "like",
        "between",
        "case",
        "when",
        "then",
        "else",
        "end",
        "exists",
        "with",
        "returning",
        "integer",
        "text",
        "varchar",
        "boolean",
        "begin",
        "commit",
        "rollback",
        "transaction",
        "pragma",
        "asc",
        "desc",
    ],
    literals: &["null", "true", "false"],
    capital_types: false,
    dollar_vars: false,
};

const LUA: Lang = Lang {
    line_comments: &["--"],
    block_comment: Some(("--[[", "]]")),
    quotes: &['"', '\''],
    keywords: &[
        "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in",
        "local", "not", "or", "repeat", "return", "then", "until", "while",
    ],
    literals: &["true", "false", "nil"],
    capital_types: false,
    dollar_vars: false,
};

const PHP: Lang = Lang {
    line_comments: &["//", "#"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '\''],
    keywords: &[
        "abstract",
        "array",
        "as",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "echo",
        "else",
        "elseif",
        "extends",
        "final",
        "finally",
        "fn",
        "for",
        "foreach",
        "function",
        "if",
        "implements",
        "interface",
        "match",
        "namespace",
        "new",
        "private",
        "protected",
        "public",
        "return",
        "static",
        "switch",
        "throw",
        "trait",
        "try",
        "use",
        "while",
        "yield",
    ],
    literals: &["true", "false", "null"],
    capital_types: true,
    dollar_vars: true,
};

const CSS: Lang = Lang {
    line_comments: &[],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '\''],
    keywords: &[
        "@media",
        "@import",
        "@keyframes",
        "@font-face",
        "!important",
        "@supports",
    ],
    literals: &[],
    capital_types: false,
    dollar_vars: true,
};

enum Kind {
    Code(&'static Lang),
    Markup,
    Diff,
    Plain,
}

fn kind_of(lang: &str) -> Kind {
    match lang.to_ascii_lowercase().as_str() {
        "rust" | "rs" => Kind::Code(&RUST),
        "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "cxx" | "objc" | "objective-c" | "java"
        | "kotlin" | "kt" | "kts" | "swift" | "go" | "golang" | "cs" | "csharp" | "c#" | "dart"
        | "scala" | "groovy" | "gradle" | "zig" | "glsl" | "hlsl" | "wgsl" | "proto" => {
            Kind::Code(&C_FAMILY)
        }
        "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" | "mjs" | "cjs" | "json5"
        | "vue" | "svelte" => Kind::Code(&JAVASCRIPT),
        "py" | "python" | "python3" | "py3" | "gdscript" | "starlark" | "bzl" => {
            Kind::Code(&PYTHON)
        }
        "rb" | "ruby" | "crystal" | "elixir" | "ex" | "exs" => Kind::Code(&RUBY),
        "sh" | "bash" | "zsh" | "shell" | "console" | "fish" | "shellsession" | "dockerfile"
        | "docker" | "makefile" | "make" | "nix" => Kind::Code(&SHELL),
        "ps" | "ps1" | "powershell" | "pwsh" | "bat" | "cmd" => Kind::Code(&POWERSHELL),
        "json" | "jsonc" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "properties"
        | "env" | "dotenv" | "hcl" | "tf" | "terraform" => Kind::Code(&DATA),
        "sql" | "sqlite" | "postgres" | "postgresql" | "mysql" | "plsql" => Kind::Code(&SQL),
        "lua" | "luau" => Kind::Code(&LUA),
        "php" => Kind::Code(&PHP),
        "css" | "scss" | "sass" | "less" => Kind::Code(&CSS),
        "html" | "xml" | "svg" | "xhtml" | "plist" | "xaml" | "vue-html" => Kind::Markup,
        "diff" | "patch" => Kind::Diff,
        _ => Kind::Plain,
    }
}

/// The spans of `code` in language `lang` worth a colour, in order. Code in
/// a language it does not know comes back plain, as GitHub shows it.
pub fn highlight(lang: &str, code: &str) -> Vec<(Range<usize>, Token)> {
    match kind_of(lang) {
        Kind::Code(lang) => code_spans(lang, code),
        Kind::Markup => markup_spans(code),
        Kind::Diff => diff_spans(code),
        Kind::Plain => Vec::new(),
    }
}

fn code_spans(lang: &Lang, code: &str) -> Vec<(Range<usize>, Token)> {
    let bytes = code.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    let case_blind = std::ptr::eq(lang, &SQL);
    while i < bytes.len() {
        let rest = &code[i..];
        if let Some((open, close)) = lang.block_comment
            && rest.starts_with(open)
        {
            let end = rest[open.len()..]
                .find(close)
                .map_or(code.len(), |at| i + open.len() + at + close.len());
            spans.push((i..end, Token::Comment));
            i = end;
            continue;
        }
        if lang.line_comments.iter().any(|mark| rest.starts_with(mark))
            // A `#` amid a word (a colour, `C#`) starts no comment.
            && !(rest.starts_with('#') && i > 0 && is_word_byte(bytes[i - 1]))
        {
            let end = rest.find('\n').map_or(code.len(), |at| i + at);
            spans.push((i..end, Token::Comment));
            i = end;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        if lang.quotes.contains(&c) {
            // Python's and others' triple quotes run across lines.
            let triple: String = std::iter::repeat_n(c, 3).collect();
            let end = if rest.starts_with(&triple) {
                rest[3..]
                    .find(&triple)
                    .map_or(code.len(), |at| i + 3 + at + 3)
            } else {
                string_end(code, i, c)
            };
            spans.push((i..end, Token::String));
            i = end;
            continue;
        }
        if c.is_ascii_digit() && (i == 0 || !is_word_byte(bytes[i - 1])) {
            let mut end = i + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'.' || bytes[end] == b'_')
            {
                // `1..2` is two numbers and a range.
                if bytes[end] == b'.' && bytes.get(end + 1) == Some(&b'.') {
                    break;
                }
                end += 1;
            }
            spans.push((i..end, Token::Number));
            i = end;
            continue;
        }
        let starts_word = c.is_alphabetic()
            || c == '_'
            || (lang.dollar_vars && c == '$')
            || (std::ptr::eq(lang, &CSS) && (c == '@' || c == '!'));
        if starts_word {
            let mut end = i + c.len_utf8();
            while end < bytes.len()
                && (is_word_byte(bytes[end]) || (std::ptr::eq(lang, &RUBY) && bytes[end] == b'?'))
            {
                end += 1;
            }
            let word = &code[i..end];
            let lower;
            let probe = if case_blind {
                lower = word.to_ascii_lowercase();
                lower.as_str()
            } else {
                word
            };
            let token = if lang.keywords.contains(&probe) {
                Some(Token::Keyword)
            } else if lang.literals.contains(&probe) {
                Some(Token::Number)
            } else if c == '$' {
                Some(Token::Type)
            } else if bytes.get(end) == Some(&b'!') && std::ptr::eq(lang, &RUST)
                || next_non_space(code, end) == Some('(')
            {
                Some(Token::Function)
            } else if lang.capital_types && c.is_uppercase() {
                Some(Token::Type)
            } else if std::ptr::eq(lang, &DATA) && next_non_space(code, end) == Some(':')
                || std::ptr::eq(lang, &DATA) && next_non_space(code, end) == Some('=')
            {
                Some(Token::Keyword)
            } else {
                None
            };
            if let Some(token) = token {
                spans.push((i..end, token));
            }
            i = end;
            continue;
        }
        i += c.len_utf8();
    }
    spans
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn next_non_space(code: &str, from: usize) -> Option<char> {
    code[from..].chars().find(|c| *c != ' ' && *c != '\t')
}

/// Where a string opened by `quote` at `start` ends: after its closing
/// quote, or at the line's end if it has none (a single quote may be an
/// apostrophe or a Rust lifetime).
fn string_end(code: &str, start: usize, quote: char) -> usize {
    let mut escaped = false;
    for (offset, c) in code[start + quote.len_utf8()..].char_indices() {
        let at = start + quote.len_utf8() + offset;
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
        } else if c == quote {
            return at + c.len_utf8();
        } else if c == '\n' && quote != '`' {
            return if quote == '\'' {
                start + quote.len_utf8()
            } else {
                at
            };
        }
    }
    if quote == '\'' {
        start + quote.len_utf8()
    } else {
        code.len()
    }
}

/// HTML and XML: tags, attribute names, their values and comments.
fn markup_spans(code: &str) -> Vec<(Range<usize>, Token)> {
    let mut spans = Vec::new();
    let mut i = 0;
    while let Some(found) = code[i..].find('<') {
        let start = i + found;
        if code[start..].starts_with("<!--") {
            let end = code[start..]
                .find("-->")
                .map_or(code.len(), |at| start + at + 3);
            spans.push((start..end, Token::Comment));
            i = end;
            continue;
        }
        let end = code[start..]
            .find('>')
            .map_or(code.len(), |at| start + at + 1);
        let tag = &code[start..end];
        let name_start = start + tag.find(|c: char| c.is_alphanumeric()).unwrap_or(1);
        let name_end = code[name_start..end]
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .map_or(end, |at| name_start + at);
        spans.push((start..name_start, Token::Markup));
        spans.push((name_start..name_end, Token::Keyword));
        let mut j = name_end;
        while j < end {
            let rest = &code[j..end];
            let c = rest.chars().next().unwrap_or(' ');
            if c == '"' || c == '\'' {
                let close = rest[1..].find(c).map_or(end, |at| j + 1 + at + 1);
                spans.push((j..close, Token::String));
                j = close;
            } else if c.is_alphabetic() {
                let word_end = rest
                    .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == ':' || c == '_'))
                    .map_or(end, |at| j + at);
                spans.push((j..word_end, Token::Type));
                j = word_end;
            } else {
                j += c.len_utf8();
            }
        }
        if end > name_end && code[..end].ends_with('>') {
            spans.push((end - 1..end, Token::Markup));
        }
        i = end;
    }
    spans.retain(|(range, _)| range.start < range.end);
    spans
}

fn diff_spans(code: &str) -> Vec<(Range<usize>, Token)> {
    let mut spans = Vec::new();
    let mut start = 0;
    for line in code.split_inclusive('\n') {
        let end = start + line.trim_end_matches('\n').len();
        let token = if line.starts_with("+++") || line.starts_with("---") {
            Some(Token::Heading)
        } else if line.starts_with('+') {
            Some(Token::Inserted)
        } else if line.starts_with('-') {
            Some(Token::Deleted)
        } else if line.starts_with("@@") {
            Some(Token::Keyword)
        } else if line.starts_with("diff ") || line.starts_with("index ") {
            Some(Token::Comment)
        } else {
            None
        };
        if let Some(token) = token {
            spans.push((start..end, token));
        }
        start += line.len();
    }
    spans
}

/// Lines of a source as byte ranges, each with its coloured spans.
pub type Lines = Vec<(Range<usize>, Vec<(Range<usize>, Token)>)>;

/// The source of a Markdown document as lines, each with its colours, for
/// the reader's source view: headings, list marks, quotes, fences and the
/// code in them, inline code, links, emphasis and HTML.
pub fn markdown_lines(source: &str) -> Lines {
    let mut lines = Vec::new();
    let mut fence: Option<(String, String)> = None;
    let mut start = 0;
    for raw in source.split_inclusive('\n') {
        let line = raw.trim_end_matches('\n');
        let range = start..start + line.len();
        let mut spans = Vec::new();
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let fence_mark = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if let Some((mark, lang)) = &fence {
            if fence_mark.is_some_and(|found| found == mark)
                && trimmed
                    .trim_end()
                    .chars()
                    .all(|c| c == mark.chars().next().unwrap_or('`'))
            {
                spans.push((0..line.len(), Token::Comment));
                fence = None;
            } else {
                // The code inside, in its own language.
                let lang = lang.clone();
                spans = highlight(&lang, line);
            }
        } else if let Some(mark) = fence_mark {
            let lang = trimmed[3..]
                .trim()
                .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
                .next()
                .unwrap_or("")
                .to_owned();
            spans.push((0..line.len(), Token::Comment));
            fence = Some((mark.to_owned(), lang));
        } else if trimmed.starts_with('#')
            && trimmed.trim_start_matches('#').starts_with([' ', '\t'])
            || trimmed.chars().all(|c| c == '#') && !trimmed.is_empty()
        {
            let marks = trimmed.chars().take_while(|c| *c == '#').count();
            spans.push((indent..indent + marks, Token::Markup));
            spans.push((indent + marks..line.len(), Token::Heading));
        } else if is_rule(trimmed) {
            spans.push((0..line.len(), Token::Markup));
        } else {
            let mut from = indent;
            // Quote marks, then a list's bullet or number, then a task box.
            let mut rest = trimmed;
            while let Some(after) = rest.strip_prefix('>') {
                spans.push((from..from + 1, Token::Comment));
                from += 1;
                let spaces = after.len() - after.trim_start().len();
                from += spaces;
                rest = after.trim_start();
            }
            let bullet =
                if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
                    1
                } else {
                    let digits = rest.chars().take_while(char::is_ascii_digit).count();
                    if digits > 0
                        && digits < 10
                        && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") "))
                    {
                        digits + 1
                    } else {
                        0
                    }
                };
            if bullet > 0 {
                spans.push((from..from + bullet, Token::Markup));
                from += bullet + 1;
                rest = &line[from.min(line.len())..];
                if rest.starts_with("[ ]") || rest.starts_with("[x]") || rest.starts_with("[X]") {
                    spans.push((from..from + 3, Token::Number));
                    from += 3;
                }
            }
            if trimmed.starts_with('|') || trimmed.ends_with('|') {
                for (at, c) in line.char_indices() {
                    if c == '|' {
                        spans.push((at..at + 1, Token::Markup));
                    }
                }
            }
            inline_spans(line, from.min(line.len()), &mut spans);
            spans.sort_by_key(|(range, _)| range.start);
        }
        lines.push((range, spans));
        start += raw.len();
    }
    if source.ends_with('\n') || source.is_empty() {
        lines.push((source.len()..source.len(), Vec::new()));
    }
    lines
}

fn is_rule(line: &str) -> bool {
    let line = line.trim_end();
    let mut chars = line.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next() else {
        return false;
    };
    matches!(first, '-' | '*' | '_')
        && line.chars().filter(|c| *c == first).count() >= 3
        && line.chars().all(|c| c == first || c.is_whitespace())
}

/// Inline code, links, emphasis and HTML tags in a Markdown line, from byte
/// `from`.
fn inline_spans(line: &str, from: usize, spans: &mut Vec<(Range<usize>, Token)>) {
    let bytes = line.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => {
                let ticks = line[i..].bytes().take_while(|b| *b == b'`').count();
                let mark = &line[i..i + ticks];
                let end = line[i + ticks..]
                    .find(mark)
                    .map_or(line.len(), |at| i + ticks + at + ticks);
                spans.push((i..end, Token::String));
                i = end;
            }
            b'!' | b'[' => {
                let open = if bytes[i] == b'!' { i + 1 } else { i };
                if bytes.get(open) != Some(&b'[') {
                    i += 1;
                    continue;
                }
                let Some(close) = line[open..].find("](").map(|at| open + at) else {
                    i += 1;
                    continue;
                };
                let Some(end) = line[close..].find(')').map(|at| close + at + 1) else {
                    i += 1;
                    continue;
                };
                spans.push((i..open + 1, Token::Markup));
                spans.push((open + 1..close, Token::Function));
                spans.push((close..close + 2, Token::Markup));
                spans.push((close + 2..end - 1, Token::Type));
                spans.push((end - 1..end, Token::Markup));
                i = end;
            }
            b'*' | b'_' | b'~' => {
                let c = bytes[i];
                let run = line[i..].bytes().take_while(|b| *b == c).count();
                // A word's own underscore (snake_case) is not emphasis.
                if c == b'_' && i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
                    i += run;
                    continue;
                }
                let mark = &line[i..i + run];
                if let Some(at) = line[i + run..].find(mark)
                    && at > 0
                {
                    let end = i + run + at + run;
                    let token = if c == b'~' {
                        Token::Comment
                    } else if run >= 2 {
                        Token::Heading
                    } else {
                        Token::Keyword
                    };
                    spans.push((i..end, token));
                    i = end;
                } else {
                    i += run;
                }
            }
            b'<' => {
                let end = line[i..].find('>').map(|at| i + at + 1);
                match end {
                    Some(end)
                        if line[i + 1..end - 1]
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!') =>
                    {
                        spans.push((i..end, Token::Markup));
                        i = end;
                    }
                    _ => i += 1,
                }
            }
            _ => i += line[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens<'a>(code: &'a str, spans: &[(Range<usize>, Token)]) -> Vec<(&'a str, Token)> {
        spans
            .iter()
            .map(|(range, token)| (&code[range.clone()], *token))
            .collect()
    }

    #[test]
    fn rust_has_its_keywords_strings_and_comments() {
        let code = "fn main() { let s = \"hi\"; // greet\n}";
        let found = tokens(code, &highlight("rust", code));
        assert!(found.contains(&("fn", Token::Keyword)));
        assert!(found.contains(&("main", Token::Function)));
        assert!(found.contains(&("\"hi\"", Token::String)));
        assert!(found.contains(&("// greet", Token::Comment)));
    }

    #[test]
    fn an_unknown_language_stays_plain() {
        assert!(highlight("klingon", "qapla'").is_empty());
    }

    #[test]
    fn markdown_source_marks_headings_and_fences() {
        let source = "# Title\n\n```rust\nlet x = 1;\n```\n- [x] done\n";
        let lines = markdown_lines(source);
        assert_eq!(lines[0].1[1].1, Token::Heading);
        assert_eq!(lines[2].1[0].1, Token::Comment);
        assert!(lines[3].1.iter().any(|(_, token)| *token == Token::Keyword));
        assert!(lines[5].1.iter().any(|(_, token)| *token == Token::Number));
    }
}
