use super::*;

#[test]
fn what_is_protected_comes_back_and_is_not_readable() {
    let plain = b"marker-secret-7c1e marker-secret-7c1e";
    let protected = protect(plain).expect("protect");

    assert!(!protected.windows(13).any(|part| part == b"marker-secret"));
    assert_eq!(unprotect(&protected).expect("unprotect"), plain);
}

#[test]
fn empty_data_round_trips() {
    let protected = protect(b"").expect("protect");
    assert_eq!(unprotect(&protected).expect("unprotect"), b"");
}

#[test]
fn changed_bytes_are_refused() {
    let mut protected = protect(b"value").expect("protect");
    let last = protected.len() - 1;
    protected[last] ^= 1;

    assert!(unprotect(&protected).is_err());
    assert!(unprotect(b"not a blob").is_err());
}
