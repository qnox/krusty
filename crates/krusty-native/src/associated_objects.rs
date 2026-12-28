//! The rows `kotlin.reflect.findAssociatedObject` reads.
//!
//! A class annotated with an `@AssociatedObjectKey` annotation whose argument names an `object`
//! gets one row `{owner, key, object}` in [`ASSOCIATED_OBJECTS_SECTION`]: the descriptor of the
//! annotated class, the descriptor of the annotation class, and the function that answers the
//! object. Every object file contributes its own rows; the link lays them end to end and defines
//! [`SECTION_START`] and [`SECTION_STOP`] around them, the way GNU ld does for a section named
//! like a C identifier. The runtime scans the rows only when a lookup is made, so a program that
//! never asks pays for nothing but the rows it declares.

/// The section an object file keeps its rows in.
pub(super) const ASSOCIATED_OBJECTS_SECTION: &str = "kt_associated";

/// The symbol the link defines at the first byte of the rows.
pub(super) const SECTION_START: &str = "__start_kt_associated";

/// The symbol the link defines one past the last byte of the rows.
pub(super) const SECTION_STOP: &str = "__stop_kt_associated";

/// The bytes of one row: the owner's descriptor, the key's descriptor and the object's getter.
pub(super) const ROW_SIZE: u32 = 24;
