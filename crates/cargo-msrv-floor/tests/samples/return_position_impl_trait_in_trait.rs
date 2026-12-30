pub trait T {
    fn f(&self) -> Option<impl Iterator<Item = impl Copy>>;
}
