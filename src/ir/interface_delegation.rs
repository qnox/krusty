//! Interface delegation (`: I by d`) provenance attached to forwarded IR members.

use crate::types::TypeName;

/// The delegation (`: I by d`) an interface-delegation forwarder belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrInterfaceDelegationOrigin {
    /// The delegated interface, as the class declares it.
    pub interface: TypeName,
    /// The class's delegations in declaration order.
    pub delegation: u32,
    /// The interface itself declares the forwarded member; otherwise a supertype does.
    pub declared_by_interface: bool,
    /// How the forwarded member is realized on its platform.
    pub platform: crate::fir::PlatformMember,
}
