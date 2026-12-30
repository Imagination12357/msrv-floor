pub fn f(x: Option<u8>) -> u8 {
    let Some(y) = x else { return 0 };
    y
}
