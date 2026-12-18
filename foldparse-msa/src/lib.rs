// SPDX-License-Identifier: BSD-3-Clause
#![cfg_attr(not(test), no_std)]

//! # foldparse-msa
//!
//! A minimal, `no_std`, zero-dependency **FASTA / MSA reader** with integer token
//! encoding — the *sequence* leg of foldParse. Every structure-prediction and
//! design pipeline begins from a sequence (and, for the MSA stack, many of them), so
//! this crate reads that input safely and turns it into the integer-encoded form the
//! downstream tensors consume. It stops there: encoding a sequence or an MSA into
//! token indices is the featurization endpoint foldParse targets; the pair
//! representation and everything above it are out of scope.
//!
//! Headers are returned **borrowed** from the input; sequences are owned (they span
//! wrapped lines). Malformed input is a [`SeqError`], never a panic. MSA inputs are read
//! by [`parse_a3m`] (FASTA with lowercase insertion columns, reduced to match states) and
//! [`parse_stockholm`] (one alignment: multi-block, `#`-markup-skipping, `//`-terminated);
//! with [`alignment_width`] to check rectangularity and [`MSA_ALPHABET`] to give the gap
//! its own token.
//!
//! The formats, as these readers take them:
//!
//! - **A3M**: the HH-suite documentation, "Multiple sequence alignment formats"
//!   (<https://github.com/soedinglab/hh-suite/wiki#multiple-sequence-alignment-formats>).
//!   Match and delete columns are upper case and `-`; insert-state residues are lower
//!   case; A3M is A2M with every `.` omitted. **The highest-risk parse rule: a FASTA
//!   core that uppercases-on-read silently destroys a3m column registration** — so
//!   [`parse_fasta`] preserves case.
//! - **Stockholm**: "Stockholm format" (<https://sonnhammer.sbc.su.se/Stockholm.html>), the
//!   format of the Pfam and Rfam alignments. A `# STOCKHOLM 1.0` header, `#=GF`/`#=GS`/
//!   `#=GR`/`#=GC` markup, sequence lines `name aligned-sequence`, and a `//` line that
//!   ends the alignment.
//!
//! ```
//! use foldparse_msa::{parse_fasta, encode, PROTEIN_ALPHABET};
//!
//! let records = parse_fasta(">seq1 desc\nACDE\nFGHI\n>seq2\nKLMN\n").unwrap();
//! assert_eq!(records.len(), 2);
//! assert_eq!(records[0].header, "seq1 desc");
//! assert_eq!(records[0].sequence, b"ACDEFGHI"); // wrapped lines concatenated
//!
//! // token indices; residues outside the alphabet map to `unknown`.
//! let tokens = encode(&records[0].sequence, PROTEIN_ALPHABET, 20);
//! assert_eq!(tokens, [0, 1, 2, 3, 4, 5, 6, 7]); // A=0, C=1, D=2, E=3, F=4, ...
//! ```

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// A parsed FASTA record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record<'a> {
    /// The description line following `>` (leading/trailing whitespace trimmed),
    /// borrowed from the input.
    pub header: &'a str,
    /// The residue bytes, concatenated across wrapped lines with whitespace removed;
    /// case is preserved as written.
    pub sequence: Vec<u8>,
}

/// An error reading a FASTA stream. Never panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SeqError {
    /// Residue data appeared before the first `>` header.
    DataBeforeHeader,
    /// The input contained no records.
    Empty,
    /// An alignment's rows are not all the same width (it is not rectangular).
    RaggedAlignment,
    /// A Stockholm input held a second alignment: a non-blank line after the `//` that
    /// ends the first. [`parse_stockholm`] reads one alignment; split a multi-family
    /// file at its `//` lines and read each part.
    MultipleAlignments,
}

impl core::fmt::Display for SeqError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::DataBeforeHeader => {
                f.write_str("residue data appeared before the first `>` header")
            }
            Self::Empty => f.write_str("input contained no records"),
            Self::RaggedAlignment => f.write_str("alignment rows are not all the same width"),
            Self::MultipleAlignments => {
                f.write_str("input holds more than one Stockholm alignment (data after `//`)")
            }
        }
    }
}

impl core::error::Error for SeqError {}

/// The 20 standard amino acids in canonical single-letter order; a token index is a
/// residue's 0-based position here.
pub const PROTEIN_ALPHABET: &[u8] = b"ACDEFGHIKLMNPQRSTVWY";

/// The 20 amino acids plus the gap `-` (token 20) — the alphabet for encoding an
/// aligned MSA, where a gap is a distinct token rather than an unknown residue.
pub const MSA_ALPHABET: &[u8] = b"ACDEFGHIKLMNPQRSTVWY-";

/// Parse a FASTA stream into records. Headers borrow from `input`; sequences are owned.
/// Blank lines and intra-line whitespace are ignored; `\r\n` line endings are
/// handled (via [`str::lines`]).
///
/// # Errors
/// [`SeqError::DataBeforeHeader`] if residue data precedes the first `>`;
/// [`SeqError::Empty`] if the input contains no records.
pub fn parse_fasta(input: &str) -> Result<Vec<Record<'_>>, SeqError> {
    let mut records: Vec<Record<'_>> = Vec::new();
    for line in input.lines() {
        if let Some(header) = line.strip_prefix('>') {
            records.push(Record {
                header: header.trim(),
                sequence: Vec::new(),
            });
        } else {
            let residues = line.bytes().filter(|b| !b.is_ascii_whitespace());
            match records.last_mut() {
                Some(record) => record.sequence.extend(residues),
                // A line before any header is only an error if it carries real data;
                // leading blank lines are tolerated.
                None if line.bytes().any(|b| !b.is_ascii_whitespace()) => {
                    return Err(SeqError::DataBeforeHeader);
                }
                None => {}
            }
        }
    }
    if records.is_empty() {
        return Err(SeqError::Empty);
    }
    Ok(records)
}

/// Encode a residue sequence into token indices: each byte maps to its 0-based position
/// in `alphabet`, or to `unknown` for any byte the alphabet does not contain (gaps,
/// `X`, non-standard residues). The result has the same length as `sequence`.
#[must_use]
pub fn encode(sequence: &[u8], alphabet: &[u8], unknown: u8) -> Vec<u8> {
    sequence
        .iter()
        .map(
            |&residue| match alphabet.iter().position(|&a| a == residue) {
                Some(index) => u8::try_from(index).unwrap_or(unknown),
                None => unknown,
            },
        )
        .collect()
}

/// Extract the **match-state columns** of an a3m sequence: keep uppercase residues and
/// gap characters (`-`), and drop lowercase insertion residues (and `.` insertion gaps).
/// The result is the aligned form; every sequence in a valid a3m yields the same length
/// (the query's match-column count).
#[must_use]
pub fn a3m_match_columns(sequence: &[u8]) -> Vec<u8> {
    sequence
        .iter()
        .copied()
        .filter(|&b| b.is_ascii_uppercase() || b == b'-')
        .collect()
}

/// Parse an a3m MSA (FASTA with lowercase insertion columns) into aligned records: each
/// record's sequence is reduced to its match-state columns ([`a3m_match_columns`]), so the
/// rows form a rectangular alignment. Headers borrow from `input`.
///
/// # Errors
/// As [`parse_fasta`] — [`SeqError::DataBeforeHeader`] or [`SeqError::Empty`].
pub fn parse_a3m(input: &str) -> Result<Vec<Record<'_>>, SeqError> {
    let mut records = parse_fasta(input)?;
    for record in &mut records {
        record.sequence = a3m_match_columns(&record.sequence);
    }
    Ok(records)
}

/// Parse one Stockholm alignment into records (`name`, aligned sequence). Multi-block
/// alignments are concatenated by name in first-appearance order; `#`-markup lines are
/// skipped; intra-sequence whitespace is removed. Names borrow from `input`.
///
/// The first line starting with `//` ends the alignment. Only blank or whitespace-only
/// lines may follow it: a multi-family file
/// (a second alignment after the first `//`) is an error, never cut to its first family.
/// An input with no `//` is read to its end.
///
/// # Errors
/// [`SeqError::Empty`] if the input holds no sequence lines;
/// [`SeqError::MultipleAlignments`] if a non-blank line follows the first `//`.
pub fn parse_stockholm(input: &str) -> Result<Vec<Record<'_>>, SeqError> {
    let mut records: Vec<Record<'_>> = Vec::new();
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    let mut lines = input.lines();
    for line in lines.by_ref() {
        if line.starts_with("//") {
            if lines.any(|rest| !rest.trim_ascii().is_empty()) {
                return Err(SeqError::MultipleAlignments);
            }
            break;
        }
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue; // header (`# STOCKHOLM`), `#=GC/GF/GS/GR` markup, and blanks
        }
        let Some((name, rest)) = line.split_once(char::is_whitespace) else {
            continue; // a bare token with no alignment data
        };
        let residues = rest.bytes().filter(|b| !b.is_ascii_whitespace());
        if let Some(&i) = index.get(name) {
            if let Some(record) = records.get_mut(i) {
                record.sequence.extend(residues);
            }
        } else {
            index.insert(name, records.len());
            let mut sequence = Vec::new();
            sequence.extend(residues);
            records.push(Record {
                header: name,
                sequence,
            });
        }
    }
    if records.is_empty() {
        return Err(SeqError::Empty);
    }
    Ok(records)
}

/// The common column count of an alignment — every record must share a width — for
/// validating that a3m/Stockholm output is rectangular before encoding it to a matrix.
///
/// # Errors
/// [`SeqError::RaggedAlignment`] if the rows differ in width; [`SeqError::Empty`] if
/// there are no records.
pub fn alignment_width(records: &[Record<'_>]) -> Result<usize, SeqError> {
    let mut rows = records.iter();
    let Some(first) = rows.next() else {
        return Err(SeqError::Empty);
    };
    let width = first.sequence.len();
    for record in rows {
        if record.sequence.len() != width {
            return Err(SeqError::RaggedAlignment);
        }
    }
    Ok(width)
}

#[cfg(test)]
mod tests {
    use super::{
        MSA_ALPHABET, PROTEIN_ALPHABET, SeqError, a3m_match_columns, alignment_width, encode,
        parse_a3m, parse_fasta, parse_stockholm,
    };

    #[test]
    fn single_record() {
        let r = parse_fasta(">h1 a description\nACDEFG\n").unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].header, "h1 a description");
        assert_eq!(r[0].sequence, b"ACDEFG");
    }

    #[test]
    fn multi_record_and_wrapping() {
        let r = parse_fasta(">a\nACDE\nFGHI\n>b\nKLMN\n").unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].sequence, b"ACDEFGHI"); // wrapped lines concatenated
        assert_eq!(r[1].header, "b");
        assert_eq!(r[1].sequence, b"KLMN");
    }

    #[test]
    fn crlf_blank_lines_and_intra_line_whitespace() {
        // leading blank lines tolerated; CRLF handled; a stray space inside a seq line dropped
        let r = parse_fasta("\r\n\r\n>a\r\nAC DE\r\n\r\nFG\r\n").unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].sequence, b"ACDEFG");
    }

    #[test]
    fn empty_sequence_record_is_allowed() {
        let r = parse_fasta(">a\n>b\nKLMN\n").unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].sequence, b"");
        assert_eq!(r[1].sequence, b"KLMN");
    }

    #[test]
    fn data_before_header_errors() {
        assert_eq!(
            parse_fasta("ACDE\n>a\nFGHI\n"),
            Err(SeqError::DataBeforeHeader)
        );
    }

    #[test]
    fn empty_input_errors() {
        assert_eq!(parse_fasta(""), Err(SeqError::Empty));
        assert_eq!(parse_fasta("\n\n  \n"), Err(SeqError::Empty)); // whitespace only
    }

    #[test]
    fn encode_maps_residues_and_unknowns() {
        // A=0 .. Y=19; gap '-' and 'X' are outside the 20-AA alphabet -> unknown (20).
        assert_eq!(encode(b"ACY", PROTEIN_ALPHABET, 20), [0, 1, 19]);
        assert_eq!(encode(b"A-XW", PROTEIN_ALPHABET, 20), [0, 20, 20, 18]);
        assert_eq!(encode(b"", PROTEIN_ALPHABET, 20), []);
    }

    #[test]
    fn parse_then_encode() {
        let r = parse_fasta(">p\nMKV\n").unwrap();
        // M=10, K=8, V=17 in ACDEFGHIKLMNPQRSTVWY
        assert_eq!(encode(&r[0].sequence, PROTEIN_ALPHABET, 20), [10, 8, 17]);
    }

    #[test]
    fn a3m_match_columns_drop_insertions() {
        // uppercase residues and gaps kept; lowercase insertions and '.' dropped.
        assert_eq!(a3m_match_columns(b"AC-de.FG"), b"AC-FG");
        assert_eq!(a3m_match_columns(b"abc"), b""); // all insertions
    }

    #[test]
    fn parse_a3m_yields_rectangular_alignment() {
        // query = 5 match columns; the hit carries a 'gg' insertion and a gap.
        let msa = parse_a3m(">query\nACDEF\n>hit\nAggC-EF\n").unwrap();
        assert_eq!(msa.len(), 2);
        assert_eq!(msa[0].sequence, b"ACDEF");
        assert_eq!(msa[1].sequence, b"AC-EF"); // insertion dropped, gap kept
        assert_eq!(alignment_width(&msa).unwrap(), 5);
    }

    #[test]
    fn parse_stockholm_multiblock() {
        let sto = "# STOCKHOLM 1.0\n\
                   seq1 ACDE\n\
                   seq2 FGHI\n\
                   #=GC RF   xxxx\n\
                   \n\
                   seq1 KLMN\n\
                   seq2 PQRS\n\
                   //\n\
                   \n";
        let msa = parse_stockholm(sto).unwrap();
        assert_eq!(msa.len(), 2);
        assert_eq!(msa[0].header, "seq1");
        assert_eq!(msa[0].sequence, b"ACDEKLMN"); // blocks concatenated; markup ignored
        assert_eq!(msa[1].sequence, b"FGHIPQRS");
        assert_eq!(alignment_width(&msa).unwrap(), 8);
    }

    #[test]
    fn parse_stockholm_second_family_is_an_error() {
        let two = "# STOCKHOLM 1.0\nseq1 ACDE\n//\n# STOCKHOLM 1.0\nseqX KLMN\n//\n";
        assert_eq!(parse_stockholm(two), Err(SeqError::MultipleAlignments));
        // Any non-blank line after `//` counts, markup included.
        assert_eq!(
            parse_stockholm("seq1 ACDE\n//\n#=GF ID x\n"),
            Err(SeqError::MultipleAlignments)
        );
        // Blank and whitespace-only lines after `//` do not; nor does a missing `//`.
        assert!(parse_stockholm("seq1 ACDE\n//\n\n  \r\n").is_ok());
        assert!(parse_stockholm("seq1 ACDE\n").is_ok());
        assert_eq!(
            SeqError::MultipleAlignments.to_string(),
            "input holds more than one Stockholm alignment (data after `//`)"
        );
    }

    #[test]
    fn parse_stockholm_blank_and_indented_lines_make_no_nameless_record() {
        let sto = "# STOCKHOLM 1.0\n   \n\t\n  seq1 ACDE\n \n  seq1 KLMN\n//\n";
        let msa = parse_stockholm(sto).unwrap();
        assert_eq!(msa.len(), 1);
        assert_eq!(msa[0].header, "seq1");
        assert_eq!(msa[0].sequence, b"ACDEKLMN");
        assert_eq!(parse_stockholm("  \n\t \n"), Err(SeqError::Empty));
    }

    #[test]
    fn alignment_width_and_ragged() {
        let ok = parse_fasta(">a\nAC-D\n>b\nEFGH\n").unwrap();
        assert_eq!(alignment_width(&ok).unwrap(), 4);
        let ragged = parse_fasta(">a\nACD\n>b\nEFGH\n").unwrap();
        assert_eq!(alignment_width(&ragged), Err(SeqError::RaggedAlignment));
    }

    #[test]
    fn msa_alphabet_encodes_gap() {
        // MSA_ALPHABET places the gap at token 20; a non-alphabet residue -> unknown (21).
        assert_eq!(encode(b"A-XW", MSA_ALPHABET, 21), [0, 20, 21, 18]);
    }
}
