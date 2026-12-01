//! Atomic slots for resolved entry points and native feature snapshots.

#[cfg(target_has_atomic = "ptr")]
use core::sync::atomic::AtomicPtr;

#[cfg(target_has_atomic = "8")]
use core::sync::atomic::AtomicU8;

#[cfg(any(target_has_atomic = "8", target_has_atomic = "ptr"))]
use core::sync::atomic::Ordering;

pub(crate) mod snapshot;

/// Stores the address of a resolver or the selected function variant.
#[cfg(target_has_atomic = "ptr")]
#[derive(Debug)]
pub struct FunctionSlot(AtomicPtr<()>);

#[cfg(target_has_atomic = "ptr")]
impl FunctionSlot {
    /// Starts with the address of the cold resolver.
    pub const fn new(resolver: *mut ()) -> Self {
        Self(AtomicPtr::new(resolver))
    }

    /// Loads the address to invoke for this entry point.
    #[inline(always)]
    pub fn load(&self) -> *mut () {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn publish(&self, selected: *mut ()) -> *mut () {
        // The address refers to code and publishes no associated data.
        self.0.store(selected, Ordering::Relaxed);
        selected
    }
}

/// Caches a profile shared by all instantiations of a method.
#[cfg(target_has_atomic = "8")]
#[derive(Debug)]
pub struct ProfileSlot(AtomicU8);

#[cfg(target_has_atomic = "8")]
impl ProfileSlot {
    const UNRESOLVED: u8 = u8::MAX;

    /// Starts with an unresolved profile.
    pub const fn new() -> Self {
        Self(AtomicU8::new(Self::UNRESOLVED))
    }

    #[inline(always)]
    pub(crate) fn get_or_resolve(&self, resolve: impl FnOnce() -> u8) -> u8 {
        let selected: u8 = self.0.load(Ordering::Relaxed);

        if selected == Self::UNRESOLVED {
            return resolve();
        }

        selected
    }

    pub(crate) fn publish(&self, selected: u8) -> u8 {
        assert!(
            selected < Self::UNRESOLVED,
            "profile ID reserved for an unresolved cache"
        );

        self.0.store(selected, Ordering::Relaxed);
        selected
    }
}

#[cfg(target_has_atomic = "8")]
impl Default for ProfileSlot {
    fn default() -> Self {
        Self::new()
    }
}
