//! A member result as its dispatch receiver applies it.

use crate::libraries::GenericSig;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

use super::SymbolTable;

/// The member's dispatch receiver, the classifier that declares the member, and its own generics.
pub(super) struct Dispatch<'a> {
    pub(super) receiver: Ty,
    pub(super) owner: TypeName,
    pub(super) generic_signature: Option<&'a GenericSig>,
}

/// `result` with the owner's type parameters bound by the receiver's application of it. The result
/// slot is read, so the shared slot walk decides what a projected or captured receiver argument
/// becomes inside it (`List<T>` through `Holder<in String>` is `List<Any?>`, the covariant
/// formal's own bound).
pub(super) fn apply(
    table: &SymbolTable,
    source: &dyn SymbolSource,
    dispatch: Dispatch<'_>,
    result: Ty,
) -> Ty {
    let Some((_, applied, _)) = table
        .applied_type_hierarchy(dispatch.receiver.non_null())
        .into_iter()
        .find(|(candidate, _, _)| *candidate == dispatch.owner)
    else {
        return result;
    };
    let Some(class) = table.class_by_type_name(dispatch.owner) else {
        return result;
    };
    let mut bindings = class.type_parameter_bindings(applied);
    if let Some(signature) = dispatch.generic_signature {
        for formal in &signature.formals {
            bindings.remove(formal.as_str());
        }
    }
    let specialized = crate::symbol_resolver::instantiate_slot(
        source,
        dispatch.generic_signature,
        result,
        &bindings,
        crate::symbol_resolver::TypePosition::Out,
        crate::symbol_resolver::UnboundSpecialization::Preserve,
    );
    crate::trace_compiler!(
        "signature",
        "apply dispatch receiver={:?} owner={:?} applied={applied:?} result={result:?} bindings={bindings:?} specialized={specialized:?}",
        dispatch.receiver,
        dispatch.owner,
    );
    specialized
}
