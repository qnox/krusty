//! Which declarations of a delegate or a superclass can realize an interface member.
//!
//! Interface delegation and an inherited interface default both look for a member the class would
//! otherwise forward to or inherit. A `private` or Java package-private declaration cannot override
//! the interface's public or internal member, and a physical field (a Java field or a Kotlin
//! `@JvmField`) never overrides an accessor. One rule decides it, for a function, a property and a
//! property's setter alike.

use crate::libraries::{PropertyInfo, PropertyProducer};
use crate::types::Visibility;

/// Whether a member declared with `visibility` can realize an interface member.
pub(in crate::resolve) fn can_realize_interface_member(visibility: Visibility) -> bool {
    !matches!(visibility, Visibility::Private | Visibility::PackagePrivate)
}

/// Whether `property`'s getter side can realize an interface property.
pub(in crate::resolve) fn can_realize_interface_property(property: &PropertyInfo) -> bool {
    property.producer != PropertyProducer::Field
        && can_realize_interface_member(property.visibility)
}

/// Whether `property` has a setter that can realize an interface property's setter.
pub(in crate::resolve) fn can_realize_interface_property_setter(property: &PropertyInfo) -> bool {
    property.setter.is_some() && can_realize_interface_member(property.setter_visibility)
}
