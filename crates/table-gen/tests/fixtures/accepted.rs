//! An excerpt in the format of `compiler/rustc_feature/src/accepted.rs`.

macro_rules! declare_features {
    ($(
        $(#[doc = $doc:tt])* (accepted, $feature:ident, $ver:expr, $issue:expr),
    )+) => {};
}

declare_features! (
    // -------------------------------------------------------------------------
    // feature-group-start: accepted features
    // -------------------------------------------------------------------------

    /// Allows `let...else` statements.
    (accepted, let_else, "1.65.0", Some(87335)),
    /// Allows `async` closures.
    (accepted, async_closure, "1.85.0", Some(62290)),
    // (accepted, commented_out, "1.2.0", None),
    /// Allows `..=` ranges.
    (accepted, dotdoteq_in_patterns, "1.26.0", Some(28237)),
    /// Not in a release yet.
    (accepted, not_released, "CURRENT_RUSTC_VERSION", Some(1)),
);
