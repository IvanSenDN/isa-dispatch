//! Publishes the native detector's snapshot without a runtime dependency.

#![cfg(any(
    all(target_os = "linux", target_has_atomic = "8"),
    target_arch = "x86",
    target_arch = "x86_64",
    all(target_arch = "arm", any(target_os = "linux", target_os = "android"),),
    all(
        target_arch = "aarch64",
        any(
            target_os = "linux",
            target_os = "android",
            target_os = "windows",
            target_vendor = "apple",
        ),
    ),
    all(target_arch = "arm64ec", target_os = "windows"),
    all(
        target_os = "linux",
        any(
            target_arch = "loongarch32",
            target_arch = "loongarch64",
            all(
                rustc_at_least_1_95,
                any(target_arch = "powerpc", target_arch = "powerpc64"),
            ),
            target_arch = "riscv32",
            target_arch = "riscv64",
            target_arch = "s390x",
        ),
    ),
))]

use core::{
    cell::UnsafeCell,
    hint::spin_loop,
    mem::{
        MaybeUninit,
        forget, //
    },
    sync::atomic::{
        AtomicU8,
        Ordering, //
    }, //
};

type State = AtomicU8;

const EMPTY: u8 = 0;
const INITIALIZING: u8 = 1;
const READY: u8 = 2;

pub(crate) struct Cache<T> {
    state: State,
    value: UnsafeCell<MaybeUninit<T>>,
}

// SAFETY: Only the initializer can write the value. Readers acquire READY
// before accessing the initialized immutable snapshot.
unsafe impl<T: Send + Sync> Sync for Cache<T> {}

impl<T> Cache<T> {
    pub(crate) const fn new() -> Self {
        Self {
            state: State::new(EMPTY),
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    pub(crate) fn get_or_init(&self, initialize: impl FnOnce() -> T) -> &T {
        loop {
            let state: u8 = self.state.load(Ordering::Acquire);

            if state == READY {
                break;
            }

            if state == EMPTY
                && self
                    .state
                    .compare_exchange(EMPTY, INITIALIZING, Ordering::Acquire, Ordering::Relaxed)
                    .is_ok()
            {
                let reset: Reset<'_> = Reset(&self.state);
                let value: T = initialize();

                // SAFETY: The successful exchange grants exclusive access to the slot.
                unsafe { (*self.value.get()).write(value) };

                forget(reset);
                self.state.store(READY, Ordering::Release);
                break;
            }

            spin_loop();
        }

        // SAFETY: This call initialized the slot or observed READY with Acquire.
        unsafe { (*self.value.get()).assume_init_ref() }
    }
}

struct Reset<'state>(&'state State);

impl Drop for Reset<'_> {
    fn drop(&mut self) {
        self.0.store(EMPTY, Ordering::Release);
    }
}
