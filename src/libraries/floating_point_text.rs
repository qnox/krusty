//! The standard-library declarations that spell floating-point values as text.

use super::KlibDependencyCallable;
use crate::types::TypeName;

/// Exact declarations the selected standard library uses to format floating-point values.
pub struct FloatingPointText {
    pub companion: TypeName,
    pub float: KlibDependencyCallable,
    pub double: KlibDependencyCallable,
}
