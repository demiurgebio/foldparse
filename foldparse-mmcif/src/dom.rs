// SPDX-License-Identifier: BSD-3-Clause
//! The mmCIF structural parser: the [`crate::Lexer`] token stream into
//! a borrowed **text DOM** — data blocks → categories → columns. It mirrors
//! `foldparse-binarycif`'s `File → DataBlock → Category → Column` navigation so the
//! `_atom_site`→`AtomArray` bridge reads it the same way the binary
//! path reads a decoded column.
//!
//! Values are the raw lexer [`Value`]s — **no type interpretation** at parse time;
//! `.`/`?` are kept as [`Value::Inapplicable`]/[`Value::Unknown`]. Save-frames are
//! rejected (out of scope). Parsing streams `next_token`
//! (never the eager `tokenize` vector) and holds one token of lookahead.
//!
//! **Duplicates are errors.** A block code used twice in a file
//! ([`MmcifError::DuplicateBlock`]), a data name given twice in a block
//! ([`MmcifError::DuplicateTag`]), and a category given as two `loop_`s or as a
//! `loop_` and key-value pairs ([`MmcifError::DuplicateCategory`]) are rejected, so
//! no lookup ever has to choose between two answers. Key-value pairs of one category
//! may still be interleaved with other items (CIF 1.1 §7 lets items be reordered).
//! Block codes and data names are compared ignoring ASCII case (§26), and the
//! `*_by_name` lookups match the same way; values keep their case.

use crate::error::{MmcifError, Result};
use crate::lexer::{Lexer, Token, Value};
use crate::limits::Limits;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::cmp::Ordering;

/// A name compared ignoring ASCII case: CIF block codes and data names are
/// case-insensitive (CIF 1.1 §26). The lexer admits only ASCII, so ASCII folding
/// is the whole rule. Borrows the input; no allocation.
#[derive(Clone, Copy, Debug)]
struct Caseless<'a>(&'a str);

impl Ord for Caseless<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .bytes()
            .map(|b| b.to_ascii_lowercase())
            .cmp(other.0.bytes().map(|b| b.to_ascii_lowercase()))
    }
}

impl PartialOrd for Caseless<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Caseless<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(other.0)
    }
}

impl Eq for Caseless<'_> {}

/// Tag→position side tables for the block currently being parsed.
///
/// Two maps make both the category and the column lookup in [`add_pair`] O(log k),
/// so a block with *k* distinct tags does not cost Θ(k²) string comparisons. Bounded by the input length, so they add no allocation risk.
///
/// Reset per data block, and updated by **every** site that pushes to
/// `block.categories`, so a duplicate is found whichever form came first.
#[derive(Default)]
struct PairIndex<'a> {
    /// Category name → (its index in `block.categories`, whether it came from a
    /// `loop_`).
    cats: BTreeMap<Caseless<'a>, (usize, bool)>,
    /// The (category, item) names given as key-value pairs.
    cols: BTreeSet<(Caseless<'a>, Caseless<'a>)>,
}

/// A parsed CIF document: a sequence of data blocks. Every value borrows the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document<'a> {
    blocks: Vec<DataBlock<'a>>,
}

/// A data block (`data_<code>`): its header code and its categories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataBlock<'a> {
    header: &'a str,
    categories: Vec<Category<'a>>,
}

/// A category (e.g. `atom_site`): named columns, all of the same length (the row
/// count). Built from either a run of `_category.item value` pairs (one row) or a
/// `loop_` (many rows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category<'a> {
    name: &'a str,
    columns: Vec<Column<'a>>,
}

/// A column — one `_category.item` — its item name (the part after the `.`) and its
/// per-row raw values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column<'a> {
    item: &'a str,
    values: Vec<Value<'a>>,
}

impl<'a> Document<'a> {
    /// All data blocks in file order.
    #[must_use]
    pub fn data_blocks(&self) -> &[DataBlock<'a>] {
        &self.blocks
    }

    /// The first data block (the common single-block case).
    #[must_use]
    pub fn first_data_block(&self) -> Option<&DataBlock<'a>> {
        self.blocks.first()
    }

    /// The data block at `index`.
    #[must_use]
    pub fn data_block(&self, index: usize) -> Option<&DataBlock<'a>> {
        self.blocks.get(index)
    }
}

impl<'a> DataBlock<'a> {
    /// The block header code (the `<code>` of `data_<code>`).
    #[must_use]
    pub fn header(&self) -> &'a str {
        self.header
    }

    /// The block's categories in file order.
    #[must_use]
    pub fn categories(&self) -> &[Category<'a>] {
        &self.categories
    }

    /// The category named `name` (e.g. `atom_site`), matched ignoring ASCII case.
    /// [`parse`] rejects a category given twice, so there is at most one.
    #[must_use]
    pub fn category_by_name(&self, name: &str) -> Option<&Category<'a>> {
        self.categories
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
}

impl<'a> Category<'a> {
    /// The category name (e.g. `atom_site`, without the leading `_`).
    #[must_use]
    pub fn name(&self) -> &'a str {
        self.name
    }

    /// The category's columns in file order.
    #[must_use]
    pub fn columns(&self) -> &[Column<'a>] {
        &self.columns
    }

    /// The column for `item` (e.g. `Cartn_x`), matched ignoring ASCII case. [`parse`]
    /// rejects a data name given twice, so there is at most one.
    #[must_use]
    pub fn column_by_name(&self, item: &str) -> Option<&Column<'a>> {
        self.columns
            .iter()
            .find(|c| c.item.eq_ignore_ascii_case(item))
    }

    /// The row count — the length of every column (`0` if the category is empty).
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.columns.first().map_or(0, |c| c.values.len())
    }
}

impl<'a> Column<'a> {
    /// The item name (the part of the tag after `_category.`).
    #[must_use]
    pub fn item(&self) -> &'a str {
        self.item
    }

    /// The per-row raw values.
    #[must_use]
    pub fn values(&self) -> &[Value<'a>] {
        &self.values
    }
}

/// Split a `_category.item` tag (the lexer strips the leading `_`) into
/// `(category, item)`; a tag with no `.` is all category.
fn split_tag(tag: &str) -> (&str, &str) {
    match tag.split_once('.') {
        Some((category, item)) => (category, item),
        None => (tag, ""),
    }
}

/// Parse mmCIF text into a [`Document`], with the default [`Limits`].
///
/// # Errors
/// As [`parse_with_limits`].
pub fn parse(input: &str) -> Result<Document<'_>> {
    parse_with_limits(input, Limits::default())
}

/// Parse mmCIF text into a [`Document`], under the line, name and code limits of
/// `limits`.
///
/// # Errors
/// Any lexer [`MmcifError`], plus a structural error: a tag/`loop_` before a `data_`
/// block ([`MmcifError::DataOutsideBlock`]), a bare value ([`MmcifError::ValueWithoutTag`]),
/// a tag without a value ([`MmcifError::MissingValue`]), an empty loop
/// ([`MmcifError::EmptyLoop`]), a loop value-count mismatch
/// ([`MmcifError::LoopValueCountMismatch`]), a `save_` frame
/// ([`MmcifError::SaveFramesUnsupported`]), or a duplicate block, category or data
/// name ([`MmcifError::DuplicateBlock`], [`MmcifError::DuplicateCategory`],
/// [`MmcifError::DuplicateTag`]).
pub fn parse_with_limits(input: &str, limits: Limits) -> Result<Document<'_>> {
    Parser::new(input, limits).run()
}

/// The parser: the lexer plus one token of lookahead.
struct Parser<'a> {
    lex: Lexer<'a>,
    peeked: Option<Token<'a>>,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str, limits: Limits) -> Self {
        Self {
            lex: Lexer::new(input).with_limits(limits),
            peeked: None,
        }
    }

    /// Consume the next token.
    fn next(&mut self) -> Result<Option<Token<'a>>> {
        match self.peeked.take() {
            Some(token) => Ok(Some(token)),
            None => self.lex.next_token(),
        }
    }

    /// Look at the next token without consuming it (`Token` is `Copy`).
    fn peek(&mut self) -> Result<Option<Token<'a>>> {
        if self.peeked.is_none() {
            self.peeked = self.lex.next_token()?;
        }
        Ok(self.peeked)
    }

    fn line(&self) -> usize {
        self.lex.line()
    }

    fn run(mut self) -> Result<Document<'a>> {
        let mut blocks: Vec<DataBlock<'a>> = Vec::new();
        let mut current: Option<DataBlock<'a>> = None;
        let mut idx = PairIndex::default();
        let mut headers: BTreeSet<Caseless<'a>> = BTreeSet::new();
        while let Some(token) = self.next()? {
            match token {
                Token::Data(header) => {
                    if !headers.insert(Caseless(header)) {
                        return Err(MmcifError::DuplicateBlock { line: self.line() });
                    }
                    if let Some(block) = current.take() {
                        blocks.push(block);
                    }
                    // Positions are per-block; a stale index would alias the new
                    // block's categories onto the previous block's offsets.
                    idx = PairIndex::default();
                    current = Some(DataBlock {
                        header,
                        categories: Vec::new(),
                    });
                }
                Token::Loop => {
                    let category = self.parse_loop()?;
                    let block = current
                        .as_mut()
                        .ok_or(MmcifError::DataOutsideBlock { line: self.line() })?;
                    // A category already seen, as a loop or as pairs, is a duplicate.
                    // Its columns are not indexed: a later pair naming this category
                    // is rejected by `add_pair` before it would look one up.
                    if idx.cats.contains_key(&Caseless(category.name)) {
                        return Err(MmcifError::DuplicateCategory { line: self.line() });
                    }
                    idx.cats
                        .insert(Caseless(category.name), (block.categories.len(), true));
                    block.categories.push(category);
                }
                Token::Tag(name) => {
                    let Some(Token::Value(value)) = self.next()? else {
                        return Err(MmcifError::MissingValue { line: self.line() });
                    };
                    let line = self.line();
                    let block = current
                        .as_mut()
                        .ok_or(MmcifError::DataOutsideBlock { line })?;
                    add_pair(block, &mut idx, name, value, line)?;
                }
                Token::Value(_) => return Err(MmcifError::ValueWithoutTag { line: self.line() }),
                Token::Save(_) => {
                    return Err(MmcifError::SaveFramesUnsupported { line: self.line() });
                }
            }
        }
        if let Some(block) = current.take() {
            blocks.push(block);
        }
        Ok(Document { blocks })
    }

    /// Parse the tags then the flat value stream after a `loop_` into one category,
    /// distributing the values column-major (row-major on the wire).
    fn parse_loop(&mut self) -> Result<Category<'a>> {
        let mut columns: Vec<Column<'a>> = Vec::new();
        let mut category: Option<&'a str> = None;
        let mut first_has_dot: Option<bool> = None;
        let mut seen: BTreeSet<Caseless<'a>> = BTreeSet::new();
        while let Some(Token::Tag(tag)) = self.peek()? {
            self.peeked = None;
            if !seen.insert(Caseless(tag)) {
                return Err(MmcifError::DuplicateTag { line: self.line() });
            }
            let (cat, item) = split_tag(tag);
            let dotted = tag.contains('.');
            let first = *category.get_or_insert(cat);
            let first_dotted = *first_has_dot.get_or_insert(dotted);
            // A DDL1 tag has no `.` and names no category, so only DDL2 tags are compared.
            if dotted && first_dotted && !first.eq_ignore_ascii_case(cat) {
                return Err(MmcifError::MixedCategoryLoop {
                    line: self.line(),
                    first: first.into(),
                    other: cat.into(),
                });
            }
            columns.push(Column {
                item,
                values: Vec::new(),
            });
        }
        let (name, ncols) = match (category, columns.len()) {
            (Some(name), ncols) if ncols > 0 => (name, ncols),
            _ => return Err(MmcifError::EmptyLoop { line: self.line() }),
        };

        let mut col: usize = 0;
        let mut count: usize = 0;
        while let Some(Token::Value(value)) = self.peek()? {
            self.peeked = None;
            if let Some(column) = columns.get_mut(col) {
                column.values.push(value);
            }
            count = count.saturating_add(1);
            // Advance to the next column, wrapping to 0 at the end of a row.
            col = col.checked_add(1).filter(|&c| c < ncols).unwrap_or(0);
        }
        if count.checked_rem(ncols) != Some(0) {
            return Err(MmcifError::LoopValueCountMismatch { line: self.line() });
        }
        Ok(Category { name, columns })
    }
}

/// Add a `_category.item value` key-value pair to a block's one-row category,
/// finding or creating the category, and creating the column.
///
/// # Errors
/// [`MmcifError::DuplicateCategory`] if the category came from a `loop_`;
/// [`MmcifError::DuplicateTag`] if the data name was already given in this block.
fn add_pair<'a>(
    block: &mut DataBlock<'a>,
    idx: &mut PairIndex<'a>,
    tag: &'a str,
    value: Value<'a>,
    line: usize,
) -> Result<()> {
    let (cat, item) = split_tag(tag);
    let index = match idx.cats.get(&Caseless(cat)) {
        Some(&(_, true)) => return Err(MmcifError::DuplicateCategory { line }),
        Some(&(index, false)) => index,
        None => {
            block.categories.push(Category {
                name: cat,
                columns: Vec::new(),
            });
            let index = block.categories.len().saturating_sub(1);
            idx.cats.insert(Caseless(cat), (index, false));
            index
        }
    };
    if !idx.cols.insert((Caseless(cat), Caseless(item))) {
        return Err(MmcifError::DuplicateTag { line });
    }
    if let Some(category) = block.categories.get_mut(index) {
        category.columns.push(Column {
            item,
            values: alloc::vec![value],
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Caseless;
    use core::cmp::Ordering;

    #[test]
    fn caseless_compares_ignoring_ascii_case_only() {
        assert_eq!(Caseless("Atom_Site"), Caseless("atom_SITE"));
        assert_ne!(Caseless("atom_site"), Caseless("atom_sites"));
        assert_ne!(Caseless("a"), Caseless("b"));
        assert_eq!(
            Caseless("ABC").partial_cmp(&Caseless("abd")),
            Some(Ordering::Less)
        );
        assert_eq!(Caseless("b").cmp(&Caseless("A")), Ordering::Greater);
    }
}
