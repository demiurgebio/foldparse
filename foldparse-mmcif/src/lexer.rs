// SPDX-License-Identifier: BSD-3-Clause
//! The CIF 1.1 tokenizer: a line-aware state machine over raw bytes that yields
//! [`Token`]s borrowing slices of the input. It enforces the character-set and
//! length limits (L1/L2/L3/L5) and the quoting rules (Q1–Q8); it does **not** interpret value types or build
//! structure — that is the structural parser.
//!
//! All byte access is bounds-checked (`.get`) and all offset arithmetic is
//! saturating — the input is attacker-controlled, so the lint floor forbids
//! indexing and unchecked `+`.

use crate::error::{MmcifError, Result};
use crate::limits::Limits;
use alloc::vec::Vec;

/// Default maximum line length (bytes, excluding the terminator) — a DoS ceiling, **not** the
/// CIF 1.1 §L1 spec limit of 2048. The deposited wwPDB archive routinely exceeds that
/// (one-line polymer sequences and long `loop_` rows reach ~20 KB), so the
/// cap is sized generously to the archive while still bounding a pathological line.
pub const MAX_LINE_LEN: usize = 1 << 20;
/// Default maximum data-name (tag) length including the leading `_` — a DoS bound above the
/// mmCIF dictionary's longest item name (87 chars, the `pdbx_serial_crystallography_*`
/// categories), **not** the CIF 1.1 §L2 limit of 75 (deposited PDBx names exceed it).
pub const MAX_NAME_LEN: usize = 128;
/// Default maximum data-block / save-frame code length — a DoS bound (raised from the CIF 1.1
/// §L3 limit of 75 alongside `MAX_NAME_LEN`).
pub const MAX_CODE_LEN: usize = 128;

/// A lexical token, borrowing from the input. Block/frame codes and tag names are
/// returned without their `data_`/`save_`/`_` prefix.
///
/// `#[non_exhaustive]`: a reserved word the lexer refuses today may become a token,
/// and a match outside this crate needs a wildcard arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Token<'a> {
    /// `data_<code>` block header.
    Data(&'a str),
    /// `loop_` header.
    Loop,
    /// `save_<code>` frame header, or the bare `save_` terminator (empty code).
    Save(&'a str),
    /// A data name `_<name>` (returned without the leading `_`).
    Tag(&'a str),
    /// A data value.
    Value(Value<'a>),
}

/// A CIF value token. Quoted/text content is returned with its delimiters stripped
/// and **no** escape processing (CIF has none); case is byte-preserved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value<'a> {
    /// `.` — inapplicable / not specified.
    Inapplicable,
    /// `?` — unknown.
    Unknown,
    /// An unquoted whitespace-delimited string.
    Bare(&'a str),
    /// The inner content of a `'…'` or `"…"` single-line quoted string.
    Quoted(&'a str),
    /// The inner content of a column-1 `;…;` multi-line text field (interior
    /// leading whitespace retained; the closing `<eol>` excluded).
    Text(&'a str),
}

/// The CIF 1.1 tokenizer over a validated `&str`. Taking `&str` (the caller
/// validates UTF-8 once) lets token slices be O(1) `str::get` boundary checks
/// instead of a `from_utf8` re-scan per token.
pub struct Lexer<'a> {
    input: &'a str,
    /// Current byte offset.
    pos: usize,
    /// Offset of the start of the current line (for column-1 detection).
    bol: usize,
    /// Current 1-based line number (for diagnostics).
    line: usize,
    /// The line, name and code limits in force.
    limits: Limits,
}

/// Whitespace that separates tokens (space, tab, CR, LF).
fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

/// The magic code a CIF 2.0 file opens with.
const CIF2_MAGIC: &str = "#\\#CIF_2.0";

/// Whether `input` opens with the CIF 2.0 magic code (after an optional byte-order
/// mark), followed by whitespace or the end. CIF 2.0 is a different grammar: its
/// lists and tables would lex here as plain values, so such a file is refused.
fn declares_cif2(input: &str) -> bool {
    input
        .strip_prefix('\u{feff}')
        .unwrap_or(input)
        .strip_prefix(CIF2_MAGIC)
        .is_some_and(|rest| rest.bytes().next().is_none_or(is_ws))
}

/// A byte permitted by the CIF 1.1 character set (L5): tab, CR, LF, or printable
/// ASCII `0x20..=0x7E`. Notably excludes VT (`0x0B`) and FF (`0x0C`).
fn is_allowed(b: u8) -> bool {
    matches!(b, 0x09 | 0x0A | 0x0D | 0x20..=0x7E)
}

impl<'a> Lexer<'a> {
    /// Create a tokenizer over `input`, with the default [`Limits`].
    #[must_use]
    pub fn new(input: &'a str) -> Self {
        Self {
            input,
            pos: 0,
            bol: 0,
            line: 1,
            limits: Limits::default(),
        }
    }

    /// This tokenizer with the line, name and code limits of `limits`.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Tokenize the whole input into a vector, with the default [`Limits`]
    /// (convenience over [`Self::next_token`]).
    ///
    /// # Errors
    /// Any [`MmcifError`] from a limit/quoting/character-set violation.
    pub fn tokenize(input: &'a str) -> Result<Vec<Token<'a>>> {
        let mut lex = Self::new(input);
        let mut out = Vec::new();
        while let Some(tok) = lex.next_token()? {
            out.push(tok);
        }
        Ok(out)
    }

    /// The current 1-based line number — for parser-level diagnostics.
    #[must_use]
    pub fn line(&self) -> usize {
        self.line
    }

    fn at(&self, i: usize) -> Option<u8> {
        self.input.as_bytes().get(i).copied()
    }

    fn cur(&self) -> Option<u8> {
        self.at(self.pos)
    }

    fn at_col1(&self) -> bool {
        self.pos == self.bol
    }

    fn bump(&mut self) {
        self.pos = self.pos.saturating_add(1);
    }

    /// Borrow `input[start..end]` as `&str`; `""` on the impossible out-of-range /
    /// non-char-boundary case. The input is already a validated `&str`, so this is
    /// an O(1) `str::get` boundary check — NOT a per-token `from_utf8` re-scan
    /// (every consumed byte is char-set-validated ASCII, hence a char boundary).
    fn slice(&self, start: usize, end: usize) -> &'a str {
        self.input.get(start..end).unwrap_or("")
    }

    fn invalid(&self, byte: u8) -> MmcifError {
        MmcifError::InvalidChar {
            byte,
            line: self.line,
        }
    }

    /// Error if the current line already holds `max_line_len` bytes before this
    /// (non-terminator) byte. Call before consuming a content byte.
    fn guard_line(&self) -> Result<()> {
        if self.pos.saturating_sub(self.bol) >= self.limits.max_line_len {
            return Err(MmcifError::LineTooLong {
                line: self.line,
                max: self.limits.max_line_len,
            });
        }
        Ok(())
    }

    /// Error if a block or frame code is longer than `max_code_len`.
    fn guard_code(&self, code: &str) -> Result<()> {
        if code.len() > self.limits.max_code_len {
            return Err(MmcifError::CodeTooLong {
                line: self.line,
                len: code.len(),
                max: self.limits.max_code_len,
            });
        }
        Ok(())
    }

    /// Consume an end-of-line (LF, CR, or CRLF), advancing the line counter and
    /// line-start offset. A no-op if the cursor is not on an EOL byte.
    fn eat_eol(&mut self) {
        match self.cur() {
            Some(b'\r') => {
                self.bump();
                if self.cur() == Some(b'\n') {
                    self.bump();
                }
            }
            Some(b'\n') => self.bump(),
            _ => return,
        }
        self.line = self.line.saturating_add(1);
        self.bol = self.pos;
    }

    /// Skip inter-token whitespace, end-of-lines, and `#` comments.
    fn skip_blank(&mut self) -> Result<()> {
        loop {
            match self.cur() {
                Some(b' ' | b'\t') => {
                    self.guard_line()?;
                    self.bump();
                }
                Some(b'\r' | b'\n') => self.eat_eol(),
                Some(b'#') => {
                    // Comment to end of line.
                    while let Some(c) = self.cur() {
                        if c == b'\r' || c == b'\n' {
                            break;
                        }
                        if !is_allowed(c) {
                            return Err(self.invalid(c));
                        }
                        self.guard_line()?;
                        self.bump();
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    /// Yield the next token, or `None` at end of input.
    ///
    /// # Errors
    /// Any [`MmcifError`] from a limit/quoting/character-set violation.
    pub fn next_token(&mut self) -> Result<Option<Token<'a>>> {
        if self.pos == 0 && declares_cif2(self.input) {
            return Err(MmcifError::Cif2Unsupported { line: 1 });
        }
        self.skip_blank()?;
        match self.cur() {
            None => Ok(None),
            Some(b';') if self.at_col1() => self.text_field().map(Some),
            Some(b'\'') => self.quoted(b'\'').map(Some),
            Some(b'"') => self.quoted(b'"').map(Some),
            Some(b'_') => self.tag().map(Some),
            Some(_) => self.bareword().map(Some),
        }
    }

    /// A whitespace-delimited bareword, then classified into a keyword / tag-less
    /// value. (Tags and quoted/text values are handled by their own readers.)
    fn bareword(&mut self) -> Result<Token<'a>> {
        let start = self.pos;
        while let Some(c) = self.cur() {
            if is_ws(c) {
                break;
            }
            if !is_allowed(c) {
                return Err(self.invalid(c));
            }
            self.guard_line()?;
            self.bump();
        }
        self.classify(self.slice(start, self.pos))
    }

    /// Classify a bareword: `.`/`?` values, the `loop_`/`data_`/`save_` keywords,
    /// the rejected `stop_`/`global_` reserved words and `$` leading char, else a
    /// bare value. A leading `[` or `]`, which CIF 1.1 reserves, is a bare value;
    /// [`declares_cif2`] keeps a CIF 2.0 list out.
    fn classify(&self, raw: &'a str) -> Result<Token<'a>> {
        if raw == "." {
            return Ok(Token::Value(Value::Inapplicable));
        }
        if raw == "?" {
            return Ok(Token::Value(Value::Unknown));
        }
        if raw.eq_ignore_ascii_case("loop_") {
            return Ok(Token::Loop);
        }
        if raw.eq_ignore_ascii_case("stop_") || raw.eq_ignore_ascii_case("global_") {
            return Err(MmcifError::UnsupportedReserved { line: self.line });
        }
        if let Some(head) = raw.get(..5) {
            if head.eq_ignore_ascii_case("data_") {
                // A bare `data_` (empty code) is accepted here as `Data("")`. CIF
                // 1.1 wants >= 1 code char; enforcing that non-empty rule is left to
                // the structural layer (the lexer only tokenizes).
                // Behavior pinned by `data_empty_code_is_accepted`.
                let code = raw.get(5..).unwrap_or("");
                self.guard_code(code)?;
                return Ok(Token::Data(code));
            }
            if head.eq_ignore_ascii_case("save_") {
                let code = raw.get(5..).unwrap_or("");
                self.guard_code(code)?;
                return Ok(Token::Save(code));
            }
        }
        if raw.as_bytes().first() == Some(&b'$') {
            return Err(MmcifError::UnsupportedReserved { line: self.line });
        }
        Ok(Token::Value(Value::Bare(raw)))
    }

    /// A data name `_<name>` (returned without the leading `_`).
    fn tag(&mut self) -> Result<Token<'a>> {
        let start = self.pos;
        while let Some(c) = self.cur() {
            if is_ws(c) {
                break;
            }
            if !is_allowed(c) {
                return Err(self.invalid(c));
            }
            self.guard_line()?;
            self.bump();
        }
        let full = self.slice(start, self.pos);
        if full.len() > self.limits.max_name_len {
            return Err(MmcifError::NameTooLong {
                line: self.line,
                len: full.len(),
                max: self.limits.max_name_len,
            });
        }
        Ok(Token::Tag(full.get(1..).unwrap_or("")))
    }

    /// A `'…'` / `"…"` single-line quoted string. The closing delimiter must be
    /// followed by whitespace/EOL/EOF (Q2); a delimiter not so followed is a
    /// literal interior character (Q3). No line spanning.
    fn quoted(&mut self, delim: u8) -> Result<Token<'a>> {
        let open_line = self.line;
        self.bump(); // opening delimiter
        let start = self.pos;
        loop {
            match self.cur() {
                None => return Err(MmcifError::UnterminatedQuote { line: open_line }),
                Some(b'\r' | b'\n') => {
                    return Err(MmcifError::UnterminatedQuote { line: open_line });
                }
                Some(c) if c == delim => {
                    if self.at(self.pos.saturating_add(1)).is_none_or(is_ws) {
                        let inner = self.slice(start, self.pos);
                        self.bump(); // closing delimiter
                        return Ok(Token::Value(Value::Quoted(inner)));
                    }
                    // Literal delimiter inside the string.
                    self.guard_line()?;
                    self.bump();
                }
                Some(c) => {
                    if !is_allowed(c) {
                        return Err(self.invalid(c));
                    }
                    self.guard_line()?;
                    self.bump();
                }
            }
        }
    }

    /// A column-1 `;` multi-line text field. Opens at the current `;` (column 1),
    /// closes at the next column-1 `;`. Content runs from just after the opening
    /// `;` to just before the `<eol>` preceding the closing `;` (Q4).
    ///
    /// The content is returned as a **raw borrowed slice** (zero-copy): interior
    /// CR / CRLF line endings are preserved verbatim, not normalized to `\n`.
    /// Normalization would require an owned allocation and belongs to the
    /// structural layer, not the lexer. Pinned by `text_field_*` tests.
    fn text_field(&mut self) -> Result<Token<'a>> {
        let open_line = self.line;
        self.bump(); // opening ';'
        let start = self.pos;
        loop {
            match self.cur() {
                None => return Err(MmcifError::UnterminatedTextField { line: open_line }),
                Some(b'\r' | b'\n') => {
                    let eol_start = self.pos;
                    self.eat_eol();
                    if self.cur() == Some(b';') {
                        let inner = self.slice(start, eol_start);
                        self.bump(); // closing ';'
                        return Ok(Token::Value(Value::Text(inner)));
                    }
                }
                Some(c) => {
                    if !is_allowed(c) {
                        return Err(self.invalid(c));
                    }
                    self.guard_line()?;
                    self.bump();
                }
            }
        }
    }
}
