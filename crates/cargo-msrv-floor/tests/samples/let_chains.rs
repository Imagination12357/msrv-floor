pub fn f(a: bool, b: Option<u8>, c: Option<u8>) -> bool {
    if a && let Some(x) = b && let Some(y) = c && x == y {
        return true;
    }
    false
}
