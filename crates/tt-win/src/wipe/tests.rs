use super::*;

#[test]
fn every_item_is_zeroed() {
    let mut buffer = [7u16; 9];
    wipe(&mut buffer);
    assert_eq!(buffer, [0; 9]);
}
