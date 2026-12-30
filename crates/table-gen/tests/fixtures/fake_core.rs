//! Stands in for `core`.
#![feature(staged_api)]
#![stable(feature = "rust1", since = "1.0.0")]
#![no_std]

#[stable(feature = "rust1", since = "1.0.0")]
pub mod sync {
    #[stable(feature = "lock", since = "1.5.0")]
    pub struct Lock;

    impl Lock {
        #[stable(feature = "lock", since = "1.5.0")]
        pub const MAX: u8 = 1;

        #[stable(feature = "lock", since = "1.5.0")]
        pub fn new() -> Lock {
            Lock
        }

        #[stable(feature = "lock_get", since = "1.9.0")]
        pub fn get(&self) {}

        #[unstable(feature = "lock_raw", issue = "none")]
        pub fn raw(&self) {}
    }

    #[stable(feature = "lock_clone", since = "1.8.0")]
    impl Clone for Lock {
        fn clone(&self) -> Lock {
            Lock
        }
    }

    #[unstable(feature = "unstable_lock", issue = "none")]
    pub struct UnstableLock;
}

/// Its item moved here from `fake_std`, where it is older.
#[stable(feature = "rust1", since = "1.0.0")]
pub mod moved {
    #[stable(feature = "moved", since = "1.77.0")]
    pub struct Moved;

    impl Moved {
        #[stable(feature = "moved_old", since = "1.7.0")]
        pub fn old() {}
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
pub mod globbed {
    #[stable(feature = "globbed", since = "1.30.0")]
    pub fn from_glob() {}

    #[stable(feature = "rust1", since = "1.0.0")]
    pub use self::private::*;

    mod private {
        #[stable(feature = "private", since = "1.31.0")]
        pub fn from_private() {}
    }
}

#[unstable(feature = "hidden", issue = "none")]
pub mod unstable_module {
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn stable_inside() {}
}

#[stable(feature = "rust1", since = "1.0.0")]
pub enum Kind {
    #[stable(feature = "rust1", since = "1.0.0")]
    Old,
    #[stable(feature = "new_kind", since = "1.83.0")]
    New,
}

#[stable(feature = "rust1", since = "1.0.0")]
pub mod cycle {
    #[stable(feature = "again", since = "1.2.0")]
    pub use super::cycle as again;
}

#[macro_export]
#[stable(feature = "fake_macro", since = "1.42.0")]
macro_rules! fake_macro {
    () => {};
}

#[stable(feature = "rust1", since = "1.0.0")]
pub mod prelude {
    /// Its items were here before, through another import.
    #[stable(feature = "rust1", since = "1.0.0")]
    pub mod v1 {
        #[stable(feature = "builtin_macro_prelude", since = "1.38.0")]
        pub use super::super::sync::Lock;
    }

    #[stable(feature = "prelude_2021", since = "1.55.0")]
    pub mod rust_2021 {
        #[stable(feature = "prelude_2021", since = "1.55.0")]
        pub use super::v1::*;
    }
}
