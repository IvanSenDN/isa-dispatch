//! Reads and decodes the auxiliary vector provided by the kernel.

use core::{
    mem::{
        MaybeUninit,
        size_of,
        size_of_val, //
    },
    slice::from_raw_parts, //
};

use super::syscall::syscall;
use crate::detection::auxv::Auxv;

#[cfg(target_os = "linux")]
use crate::detection::auxv::cached;

#[cfg(not(any(
    target_arch = "arm",
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "s390x",
)))]
const OPENAT: usize = 56;
#[cfg(target_arch = "arm")]
const OPENAT: usize = 322;
#[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
const OPENAT: usize = 286;
#[cfg(target_arch = "s390x")]
const OPENAT: usize = 288;

#[cfg(not(any(
    target_arch = "arm",
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "s390x",
)))]
const CLOSE: usize = 57;
#[cfg(any(
    target_arch = "arm",
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "s390x",
))]
const CLOSE: usize = 6;

#[cfg(not(any(
    target_arch = "arm",
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "s390x",
)))]
const READ: usize = 63;
#[cfg(any(
    target_arch = "arm",
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "s390x",
))]
const READ: usize = 3;

#[cfg(not(any(
    target_arch = "arm",
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "s390x",
)))]
const PRCTL: usize = 167;
#[cfg(any(target_arch = "arm", target_arch = "s390x"))]
const PRCTL: usize = 172;
#[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
const PRCTL: usize = 171;

const PR_GET_AUXV: usize = 0x41555856;
const AT_FDCWD: isize = -100;
const O_CLOEXEC: usize = 0x80000;
const EINTR: isize = -4;

pub(super) fn auxv() -> Option<Auxv> {
    #[cfg(target_os = "linux")]
    {
        cached(read)
    }

    #[cfg(target_os = "android")]
    {
        read()
    }
}

fn read() -> Option<Auxv> {
    let mut words: [MaybeUninit<usize>; 128] = [MaybeUninit::uninit(); 128];
    let address: usize = words.as_mut_ptr() as usize;
    let capacity: usize = size_of_val(&words);

    // SAFETY: The buffer is writable and has capacity bytes for the kernel.
    let result: isize = unsafe { syscall(PRCTL, [PR_GET_AUXV, address, capacity, 0, 0]) };

    if let Ok(length) = usize::try_from(result) {
        // SAFETY: The kernel initialized min(length, capacity) bytes on success.
        if let Some(data) = unsafe { parse_auxv(&words, length) } {
            return Some(data);
        }
    }

    // SAFETY: The path is NUL terminated and the call opens it read-only.
    let fd: isize = unsafe {
        syscall(
            OPENAT,
            [
                AT_FDCWD as usize,
                c"/proc/self/auxv".as_ptr() as usize,
                O_CLOEXEC,
                0,
                0,
            ],
        )
    };
    let fd: usize = usize::try_from(fd).ok()?;

    let length: Option<usize> = read_auxv(fd, &mut words);

    // SAFETY: fd is the returned open file descriptor, owned by this call.
    unsafe { syscall(CLOSE, [fd, 0, 0, 0, 0]) };

    // SAFETY: read_auxv initialized exactly the returned number of bytes.
    unsafe { parse_auxv(&words, length?) }
}

fn read_auxv(fd: usize, words: &mut [MaybeUninit<usize>]) -> Option<usize> {
    let address: usize = words.as_mut_ptr() as usize;
    let capacity: usize = size_of_val(words);
    let mut length: usize = 0;

    while length < capacity {
        let remaining: usize = capacity - length;

        // SAFETY: The remaining bytes lie inside the borrowed writable buffer.
        let result: isize = unsafe { syscall(READ, [fd, address + length, remaining, 0, 0]) };

        if result == EINTR {
            continue;
        }

        let read: usize = usize::try_from(result).ok()?;
        if read == 0 {
            break;
        }
        if read > remaining {
            return None;
        }

        length += read;
    }

    Some(length)
}

// The caller guarantees that the first min(length, size_of_val(words)) bytes were written.
unsafe fn parse_auxv(words: &[MaybeUninit<usize>], length: usize) -> Option<Auxv> {
    if length > size_of_val(words) || length % size_of::<usize>() != 0 {
        return None;
    }

    // SAFETY: Every included word is initialized and usize accepts all bit patterns.
    let entries: &[usize] =
        unsafe { from_raw_parts(words.as_ptr().cast(), length / size_of::<usize>()) };

    Auxv::decode(
        entries
            .chunks_exact(2)
            .map(|pair: &[usize]| [pair[0], pair[1]]),
    )
}
