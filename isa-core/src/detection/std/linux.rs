//! Linux auxv queries for targets where this crate cannot invoke syscalls
//! directly on its minimum stable compiler.

use core::mem::size_of;
use std::{
    fs::File,
    io::{
        ErrorKind,
        Read, //
    }, //
};

use crate::detection::auxv::Auxv;

pub(in crate::detection) fn read_auxv() -> Option<Auxv> {
    let mut file: File = File::open("/proc/self/auxv").ok()?;
    let mut bytes: [u8; 1024] = [0; 1024];
    let mut length: usize = 0;

    while length < bytes.len() {
        match file.read(&mut bytes[length..]) {
            Ok(0) => break,
            Ok(read) => length += read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }

    let entries = bytes[..length]
        .chunks_exact(2 * size_of::<usize>())
        .map_while(|pair: &[u8]| {
            let (kind, value): (&[u8], &[u8]) = pair.split_at(size_of::<usize>());
            Some([
                usize::from_ne_bytes(kind.try_into().ok()?),
                usize::from_ne_bytes(value.try_into().ok()?),
            ])
        });

    Auxv::decode(entries)
}
