use super::group_attribute;

#[test]
fn a_constant_range_attribute_is_skipped_up_to_the_next_attribute() {
    // Group 1 on the return value: `range(i32 0, 256)` (kind 83), then `zeroext` (kind 34).
    let narrow = [1, 0, 7, 83, 32, 0, 256, 0, 34];
    assert_eq!(group_attribute(&narrow), Ok(Some("zeroext")));
    // `range(i128 0, 256)`: one word each for the bounds, packed as two counts.
    let wide = [1, 0, 7, 83, 128, 1 | (1 << 32), 0, 256, 0, 34];
    assert_eq!(group_attribute(&wide), Ok(Some("zeroext")));
    // The range alone changes nothing about how a call is made.
    assert_eq!(group_attribute(&narrow[..7]), Ok(None));
}

#[test]
fn a_truncated_constant_range_attribute_is_refused() {
    assert_eq!(
        group_attribute(&[1, 0, 7, 83, 32, 0]),
        Err("a short attribute record".to_string())
    );
    assert_eq!(
        group_attribute(&[1, 0, 7, 83]),
        Err("a constant range attribute without its bit width".to_string())
    );
}
