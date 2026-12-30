#[allow(async_fn_in_trait)]
pub trait T {
    /// Built-in attributes do not hide the method.
    async fn f(&self);
}
