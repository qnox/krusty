//! What a header can tell about the members a data or value class generates.

use crate::ast::ClassDecl;

/// Whether `class` writes `name` with `Any`'s signature in so many words, which replaces the
/// generated member. Another `equals` parameter type is an overload beside it, or an alias of
/// `Any?` that signature finalization recognizes.
pub(super) fn spells_out_any_member(class: &ClassDecl, name: &str, parameter_count: usize) -> bool {
    class.methods.iter().any(|method| {
        method.receiver.is_none()
            && method.name == name
            && method.params.len() == parameter_count
            && method.params.iter().all(|parameter| {
                parameter.ty.nullable()
                    && matches!(parameter.ty.name.as_str(), "Any" | "kotlin.Any")
            })
            && method.is_override()
    })
}
