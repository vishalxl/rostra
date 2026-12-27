/// Access class encoded in bits 2..3 of [`Event::flags`] (high bit first).
///
/// `0b00` is the existing public event class. Unknown classes fail closed on
/// private body delivery.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AccessClass {
    Public,
    PrivateOwnOnly,
    ReservedAccessList,
    Reserved,
}

impl AccessClass {
    pub const MASK: u8 = 0b0000_1100;
    pub const SHIFT: u32 = 2;

    /// Value for [`Self::PrivateOwnOnly`], shifted into `Event::flags` position.
    pub const PRIVATE_OWN_ONLY_BITS: u8 = 0b0000_0100;

    pub const fn from_flags(flags: u8) -> Self {
        match (flags & Self::MASK) >> Self::SHIFT {
            0b00 => Self::Public,
            0b01 => Self::PrivateOwnOnly,
            0b10 => Self::ReservedAccessList,
            _ => Self::Reserved,
        }
    }

    pub const fn is_public(self) -> bool {
        matches!(self, Self::Public)
    }
}

#[cfg(test)]
#[path = "access_class/tests.rs"]
mod tests;
