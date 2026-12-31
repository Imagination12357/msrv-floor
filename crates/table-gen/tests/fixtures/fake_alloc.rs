//! Stands in for `alloc`.
#![feature(staged_api)]
#![stable(feature = "alloc", since = "1.36.0")]
#![no_std]

#[stable(feature = "alloc", since = "1.36.0")]
pub mod vec {
    #[stable(feature = "rust1", since = "1.0.0")]
    pub struct Vec;

    #[stable(feature = "inner_lock", since = "1.6.0")]
    pub use fake_core::sync::Lock as InnerLock;
}
