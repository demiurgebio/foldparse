// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz of the mmCIF writer: an arbitrary `AtomArray` -> `to_mmcif` ->
//! `parse` -> `atom_array`. The writer refuses the array, or the reader returns it:
//! every column of every atom, numbers bit for bit, with `res_name` and `element`
//! upper-cased as the reader does; and what was read is written as the upper-cased
//! array is, which is the writer's byte-idempotence for an array already in upper
//! case. `write_atom_site` writes what `to_mmcif` returns, and returns the refusal
//! of a sink that refuses any one of its writes.
#![no_main]

use arbitrary::Arbitrary;
use foldparse_codecs_fuzz::{Atoms, BlockName, FailingSink, assert_mmcif_reads};
use foldparse_mmcif::{DataBlock, MmcifWriteError, parse, to_mmcif, write_atom_site};
use libfuzzer_sys::fuzz_target;

#[derive(Arbitrary, Debug)]
struct Input {
    block: BlockName,
    /// Which write the sink refuses, modulo the writes there are.
    fail_at: u16,
    atoms: Atoms,
}

fuzz_target!(|input: Input| {
    let Some(written) = input.atoms.array() else {
        return;
    };
    let block = input.block.0.as_str();
    let result = to_mmcif(&written, block);

    let mut sink = FailingSink::new(usize::MAX);
    let streamed = write_atom_site(&mut sink, &written, block);
    let writes = sink.writes();
    assert_eq!(
        streamed.map(|()| sink.text),
        result,
        "write_atom_site writes what to_mmcif returns"
    );
    if let Some(fail_at) = usize::from(input.fail_at).checked_rem(writes) {
        let mut sink = FailingSink::new(fail_at);
        let streamed = write_atom_site(&mut sink, &written, block);
        assert!(
            sink.failed && matches!(streamed, Err(MmcifWriteError::Sink(_))),
            "write {fail_at} of {writes} refused: {streamed:?}"
        );
    }

    let Ok(text) = result else {
        return;
    };
    let Some(expected) = input.atoms.upper_cased().array() else {
        return;
    };
    assert_mmcif_reads(&text, &expected);
    let header = parse(&text)
        .ok()
        .and_then(|doc| doc.first_data_block().map(DataBlock::header));
    assert_eq!(header, Some(block), "the block name\n{text}");
});
