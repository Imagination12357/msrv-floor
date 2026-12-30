//! Stands in for `std`.
#![feature(staged_api, hidden, unstable_lock)]
#![stable(feature = "rust1", since = "1.0.0")]
#![no_std]

#[stable(feature = "sync", since = "1.4.0")]
pub use fake_core::sync;

#[stable(feature = "rust1", since = "1.0.0")]
pub use fake_alloc::vec;

#[stable(feature = "moved_std", since = "1.7.0")]
pub use fake_core::moved::Moved;

#[stable(feature = "rust1", since = "1.0.0")]
pub mod globs {
    #[stable(feature = "rust1", since = "1.0.0")]
    pub use fake_core::globbed::*;

    // The same path as an item of the glob, with an older version.
    #[stable(feature = "older", since = "1.20.0")]
    pub use fake_core::globbed::from_glob;

    #[stable(feature = "rust1", since = "1.0.0")]
    pub use fake_core::Kind::*;
}

#[stable(feature = "rust1", since = "1.0.0")]
pub use fake_core::sync::UnstableLock;

#[unstable(feature = "hidden", issue = "none")]
pub use fake_core::globbed::from_glob as unstable_use;

#[stable(feature = "rust1", since = "1.0.0")]
pub use fake_core::unstable_module;

#[stable(feature = "fake_macro", since = "1.42.0")]
pub use fake_core::fake_macro;
