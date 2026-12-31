//! `@Serializer(forClass = X::class)`: a class that serves as the serializer of another class.
//!
//! kotlinc's serialization plugin makes such a class a `KSerializer<X>` whether or not it writes
//! that supertype.

use super::KSERIALIZER_FQ;
use crate::plugins::FrontendClassifierHeader;
use crate::types::{type_name, Ty};

const SERIALIZER_FQ: &str = "kotlinx/serialization/Serializer";

/// `KSerializer<X>` for a class `header` annotates `@Serializer(forClass = X::class)`.
pub(super) fn serializer_supertype(header: &FrontendClassifierHeader<'_>) -> Option<Ty> {
    let serializer = type_name(SERIALIZER_FQ);
    let annotation = header
        .annotations
        .iter()
        .position(|&annotation| annotation == serializer)?;
    let (_, served) = header
        .annotation_class_arguments
        .iter()
        .find(|(ordinal, _)| *ordinal as usize == annotation)?;
    Some(Ty::obj_args(KSERIALIZER_FQ, &[Ty::obj_name(*served)]))
}
