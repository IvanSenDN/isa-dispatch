//! Raw Linux syscall ABIs for the native detectors.

use core::arch::asm;

#[cfg(target_arch = "arm")]
pub(crate) unsafe fn syscall(number: usize, arguments: [usize; 5]) -> isize {
    let result: isize;

    // SAFETY: Linux ARM EABI takes the syscall number in r7 and arguments in
    // r0–r4. Save r7 because the compiler can use it as the Thumb frame pointer.
    unsafe {
        asm!(
            "mov r5, r7",
            "mov r7, r12",
            "svc 0",
            "mov r7, r5",
            in("r12") number,
            inlateout("r0") arguments[0] => result,
            in("r1") arguments[1],
            in("r2") arguments[2],
            in("r3") arguments[3],
            in("r4") arguments[4],
            out("r5") _,
            options(nostack),
        );
    }

    result
}

// The caller must uphold the kernel contract for the syscall and all its arguments.
#[cfg(target_arch = "aarch64")]
pub(crate) unsafe fn syscall(number: usize, arguments: [usize; 5]) -> isize {
    let result: isize;

    // SAFETY: These operands use the AArch64 Linux syscall ABI.
    unsafe {
        asm!("svc 0",
            in("x8") number,
            inlateout("x0") arguments[0] => result,
            in("x1") arguments[1], in("x2") arguments[2],
            in("x3") arguments[3], in("x4") arguments[4],
            options(nostack),
        );
    }

    result
}

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub(crate) unsafe fn syscall(number: usize, arguments: [usize; 5]) -> isize {
    let result: isize;

    // SAFETY: These operands use the RISC-V Linux syscall ABI.
    unsafe {
        asm!("ecall",
            in("a7") number,
            inlateout("a0") arguments[0] => result,
            in("a1") arguments[1], in("a2") arguments[2],
            in("a3") arguments[3], in("a4") arguments[4],
            options(nostack),
        );
    }

    result
}

#[cfg(any(target_arch = "loongarch32", target_arch = "loongarch64"))]
pub(crate) unsafe fn syscall(number: usize, arguments: [usize; 5]) -> isize {
    let result: isize;

    // SAFETY: These operands use the LoongArch Linux syscall ABI.
    unsafe {
        asm!("syscall 0",
            in("$a7") number,
            inlateout("$a0") arguments[0] => result,
            in("$a1") arguments[1], in("$a2") arguments[2],
            in("$a3") arguments[3], in("$a4") arguments[4],
            options(nostack),
        );
    }

    result
}

#[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
pub(crate) unsafe fn syscall(number: usize, arguments: [usize; 5]) -> isize {
    let result: isize;

    // SAFETY: Linux PowerPC takes the syscall number in r0 and arguments in
    // r3–r7. On failure cr0.SO is set and r3 contains positive errno.
    unsafe {
        asm!(
            "sc",
            "bns 2f",
            "neg 3, 3",
            "2:",
            inlateout("r0") number => _,
            inlateout("r3") arguments[0] => result,
            inlateout("r4") arguments[1] => _,
            inlateout("r5") arguments[2] => _,
            inlateout("r6") arguments[3] => _,
            inlateout("r7") arguments[4] => _,
            clobber_abi("C"),
            options(nostack),
        );
    }

    result
}

#[cfg(target_arch = "s390x")]
pub(crate) unsafe fn syscall(number: usize, arguments: [usize; 5]) -> isize {
    let result: isize;

    // SAFETY: These operands use the s390x Linux syscall ABI.
    unsafe {
        asm!("svc 0",
            inlateout("r1") number => _,
            inlateout("r2") arguments[0] => result,
            in("r3") arguments[1], in("r4") arguments[2],
            in("r5") arguments[3], in("r6") arguments[4],
            options(nostack),
        );
    }

    result
}
