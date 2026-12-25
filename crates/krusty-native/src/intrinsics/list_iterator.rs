//! The members of `MutableListIterator` the runtime's own list iterator answers.

use super::FunctionSignature;

/// The runtime function behind `set(element)` or `add(element)` on the runtime's list iterator.
pub(super) fn runtime_member(signature: FunctionSignature<'_>) -> Option<&'static str> {
    match (signature.name, signature.params) {
        ("set", [_]) => Some("kt_list_iterator_set"),
        ("add", [_]) => Some("kt_list_iterator_add"),
        _ => None,
    }
}
