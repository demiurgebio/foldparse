// SPDX-License-Identifier: BSD-3-Clause
//! No-panic fuzz of the MessagePack reader — the front line for untrusted bytes.
//! Decode arbitrary input and, on success, walk the whole borrowed `Value` tree
//! through every accessor so lazy paths are forced. The reader caps nesting
//! at 64 arrays and maps, so this recursion cannot itself overflow the stack.
#![no_main]

use foldparse_msgpack::{Value, decode};
use libfuzzer_sys::fuzz_target;

fn walk(v: &Value) {
    let _int: Option<i64> = v.as_i64();
    let _uint: Option<u64> = v.as_u64();
    let _float: Option<f64> = v.as_f64();
    let _text: Option<&str> = v.as_str();
    let _bytes: Option<&[u8]> = v.as_bytes();
    let _flag: Option<bool> = v.as_bool();
    let _nil: bool = v.is_nil();
    if let Some(items) = v.as_array() {
        for e in items {
            walk(e);
        }
    }
    if let Some(pairs) = v.as_map() {
        for (k, val) in pairs {
            walk(k);
            walk(val);
        }
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(v) = decode(data) {
        walk(&v);
    }
});
