use super::AccessClass;

#[test]
fn maps_all_two_bit_classes() {
    assert_eq!(AccessClass::from_flags(0b0000_0000), AccessClass::Public);
    assert_eq!(
        AccessClass::from_flags(AccessClass::PRIVATE_OWN_ONLY_BITS),
        AccessClass::PrivateOwnOnly
    );
    assert_eq!(AccessClass::from_flags(0b0000_1000), AccessClass::ReservedAccessList);
    assert_eq!(AccessClass::from_flags(0b0000_1100), AccessClass::Reserved);
}

#[test]
fn ignores_other_flag_bits() {
    for low in [0b0000_0000, 0b0000_0001, 0b0000_0010, 0b0000_0011] {
        assert_eq!(AccessClass::from_flags(low), AccessClass::Public);
        assert_eq!(
            AccessClass::from_flags(low | AccessClass::PRIVATE_OWN_ONLY_BITS),
            AccessClass::PrivateOwnOnly
        );
        assert_eq!(
            AccessClass::from_flags(low | 0b0000_1000),
            AccessClass::ReservedAccessList
        );
        assert_eq!(
            AccessClass::from_flags(low | 0b0000_1100),
            AccessClass::Reserved
        );
    }
    assert_eq!(AccessClass::from_flags(u8::MAX), AccessClass::Reserved);
}

#[test]
fn only_public_is_public() {
    assert!(AccessClass::Public.is_public());
    assert!(!AccessClass::PrivateOwnOnly.is_public());
    assert!(!AccessClass::ReservedAccessList.is_public());
    assert!(!AccessClass::Reserved.is_public());
}
