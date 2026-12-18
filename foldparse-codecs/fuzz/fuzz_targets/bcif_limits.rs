// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz of the BinaryCIF reader's `Limits`: one file read under two limit
//! settings, the second at least the first in every field. The input is 24 bytes,
//! two for each field of each setting (`foldparse_codecs_fuzz::limit`), then the
//! file. No setting makes a read panic, and a limit only refuses: unless the tighter
//! read stopped at a limit, the looser read returns the same columns, atoms, models,
//! assembly or error. The models and the assembly are then read under a limit of
//! exactly as many models or atoms, and refused under one less.
//!
//! The fields that bound memory are drawn at or under what a fuzz run affords: the
//! defaults for the two ratios and the operator sequences, less for the decode
//! budget's floor and the assembly.
#![no_main]

use core::num::NonZeroUsize;
use foldparse_binarycif::{
    BinarycifError, DataBlock, File, Limits, MAX_DECODED_BYTES_PER_INPUT_BYTE, MAX_MODELS,
    MAX_ROWS_PER_INPUT_BYTE, Model, ModelError, ModelSelector, Result, assembly, atom_array,
    atom_array_models, decode_to_owned,
};
use foldparse_codecs_fuzz::{
    limit, limit_bytes, limits_agree, ordered, outcome, same_atoms, same_file, same_model,
    same_models,
};
use libfuzzer_sys::fuzz_target;

/// The decode budget's floor the settings stay under.
const MAX_DECODED: usize = 64 << 20;
/// The assembly size the settings stay under.
const MAX_ATOMS: usize = 1 << 18;
/// `MAX_OPER_SEQUENCES`, the default of `max_oper_sequences`.
const MAX_OPERS: usize = 1 << 20;

/// A setting from its bytes, in the order of the fields of `Limits`.
fn fields(bytes: [[u8; 2]; 6]) -> [usize; 6] {
    let [decoded, per_byte, rows, models, atoms, opers] = bytes;
    [
        limit(decoded, MAX_DECODED, MAX_DECODED),
        limit(
            per_byte,
            MAX_DECODED_BYTES_PER_INPUT_BYTE,
            MAX_DECODED_BYTES_PER_INPUT_BYTE,
        ),
        limit(rows, MAX_ROWS_PER_INPUT_BYTE, MAX_ROWS_PER_INPUT_BYTE),
        limit(models, MAX_MODELS, usize::MAX),
        limit(atoms, MAX_ATOMS, MAX_ATOMS),
        limit(opers, MAX_OPERS, MAX_OPERS),
    ]
}

fn limits(fields: [usize; 6]) -> Limits {
    let [decoded, per_byte, rows, models, atoms, opers] = fields;
    let mut limits = Limits::default();
    limits.max_decoded_bytes = decoded;
    limits.max_decoded_bytes_per_input_byte = per_byte;
    limits.max_rows_per_input_byte = rows;
    limits.max_models = models;
    limits.max_assembly_atoms = atoms;
    limits.max_oper_sequences = opers;
    limits
}

/// Whether `error` is a refusal by a field of `Limits`.
fn is_limit(error: &BinarycifError) -> bool {
    matches!(
        error,
        BinarycifError::DecodedSizeTooLarge { .. }
            | BinarycifError::RowsPerByteTooHigh { .. }
            | BinarycifError::TooManyModels { .. }
            | BinarycifError::Model(ModelError::AssemblyTooLarge { .. })
    )
}

/// The length of every column's cells in `block`, or the first error.
fn cells(block: DataBlock<'_>) -> Result<Vec<usize>> {
    let mut lengths = Vec::new();
    for category in block.categories() {
        for column in category.columns() {
            lengths.push(column.decode_cells()?.len());
        }
    }
    Ok(lengths)
}

fn models_of(block: DataBlock<'_>) -> Result<Vec<Model>> {
    block
        .category_by_name("_atom_site")
        .and_then(atom_array_models)
}

fn assembly_of(block: DataBlock<'_>) -> Result<Model> {
    assembly(block, "1", ModelSelector::Nth(NonZeroUsize::MIN))
}

/// What `read` makes of the first data block of `file` under `limits`.
fn reread<T>(
    file: &[u8],
    limits: Limits,
    read: impl FnOnce(DataBlock<'_>) -> Result<T>,
) -> Result<T> {
    let file = File::from_bytes(file)?.with_limits(limits);
    read(file.first_data_block()?)
}

fuzz_target!(|data: &[u8]| {
    let Some((first, data)) = limit_bytes::<6>(data) else {
        return;
    };
    let Some((second, data)) = limit_bytes::<6>(data) else {
        return;
    };
    let (tight, loose) = ordered(fields(first), fields(second));
    let (Ok(tight_file), Ok(loose_file)) = (File::from_bytes(data), File::from_bytes(data)) else {
        return;
    };
    let tight_file = tight_file.with_limits(limits(tight));
    let loose_file = loose_file.with_limits(limits(loose));

    let (a, b) = (decode_to_owned(&tight_file), decode_to_owned(&loose_file));
    assert!(
        limits_agree(&a, &b, is_limit, same_file),
        "decode_to_owned under {tight:?} and {loose:?}: {} and {}",
        outcome(&a),
        outcome(&b)
    );
    drop((a, b));

    let (Ok(tight_block), Ok(loose_block)) =
        (tight_file.first_data_block(), loose_file.first_data_block())
    else {
        return;
    };
    let (a, b) = (cells(tight_block), cells(loose_block));
    assert!(
        limits_agree(&a, &b, is_limit, |x, y| x == y),
        "decode_cells under {tight:?} and {loose:?}: {} and {}",
        outcome(&a),
        outcome(&b)
    );

    let (a, b) = (
        tight_block
            .category_by_name("_atom_site")
            .and_then(atom_array),
        loose_block
            .category_by_name("_atom_site")
            .and_then(atom_array),
    );
    assert!(
        limits_agree(&a, &b, is_limit, same_atoms),
        "atom_array under {tight:?} and {loose:?}: {} and {}",
        outcome(&a),
        outcome(&b)
    );
    drop((a, b));

    let (a, b) = (models_of(tight_block), models_of(loose_block));
    assert!(
        limits_agree(&a, &b, is_limit, |x, y| same_models(x, y)),
        "atom_array_models under {tight:?} and {loose:?}: {} and {}",
        outcome(&a),
        outcome(&b)
    );
    // The models that were read are read under a limit of as many, and refused
    // under one less.
    if let Ok(models) = &b {
        let count = models.len();
        let mut exact = limits(loose);
        exact.max_models = count;
        let read = reread(data, exact, models_of);
        assert!(
            read.as_ref().is_ok_and(|read| same_models(read, models)),
            "{count} models under max_models {count}: {}",
            outcome(&read)
        );
        if count > 1 {
            let under = count.saturating_sub(1);
            exact.max_models = under;
            let read = reread(data, exact, models_of);
            assert!(
                matches!(read, Err(BinarycifError::TooManyModels { max, .. }) if max == under),
                "{count} models under max_models {under}: {}",
                outcome(&read)
            );
        }
    }
    drop((a, b));

    let (a, b) = (assembly_of(tight_block), assembly_of(loose_block));
    assert!(
        limits_agree(&a, &b, is_limit, same_model),
        "assembly under {tight:?} and {loose:?}: {} and {}",
        outcome(&a),
        outcome(&b)
    );
    // And so the atoms of the assembly.
    if let Ok(model) = &b {
        let atoms = &model.atoms;
        let count = atoms.len();
        let mut exact = limits(loose);
        exact.max_assembly_atoms = count;
        let read = reread(data, exact, assembly_of);
        assert!(
            read.as_ref().is_ok_and(|read| same_model(read, model)),
            "{count} atoms under max_assembly_atoms {count}: {}",
            outcome(&read)
        );
        if count > 0 {
            let under = count.saturating_sub(1);
            exact.max_assembly_atoms = under;
            let read = reread(data, exact, assembly_of);
            assert!(
                matches!(
                    read,
                    Err(BinarycifError::Model(ModelError::AssemblyTooLarge { cap, .. })) if cap == under
                ),
                "{count} atoms under max_assembly_atoms {under}: {}",
                outcome(&read)
            );
        }
    }
});
