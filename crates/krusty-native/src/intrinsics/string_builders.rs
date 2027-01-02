//! `kotlin.text.StringBuilder` runtime member mappings whose operands cross unboxed.

use super::DeclarationOwner;
use krusty::types::{Ty, TyKind};

/// Whether `param` is `CharSequence` or `CharSequence?`, which a builder reads unit by unit rather
/// than through the value's `toString`.
pub(super) fn is_char_sequence(param: Ty) -> bool {
    matches!(param.non_null().kind(), TyKind::Obj(owner, _)
        if super::classifier_matches(owner, "kotlin/CharSequence"))
}

/// The runtime function realizing `append` or, with `newline`, `appendLine` of one operand.
pub(super) fn append_symbol(newline: bool, param: Ty) -> Option<&'static str> {
    if is_char_sequence(param) {
        Some(if newline {
            "kt_string_builder_append_line_sequence"
        } else {
            "kt_string_builder_append_sequence"
        })
    } else if param == Ty::array(Ty::Char) {
        Some(if newline {
            "kt_string_builder_append_line_chars"
        } else {
            "kt_string_builder_append_chars"
        })
    } else if param.is_array() {
        None
    } else {
        Some(if newline {
            "kt_string_builder_append_line"
        } else {
            "kt_string_builder_append"
        })
    }
}

pub(super) fn scalar_member(
    owner: DeclarationOwner,
    name: &str,
    params: &[Ty],
    reference: Ty,
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    if !owner.classifier_matches("kotlin/text/StringBuilder") {
        return None;
    }
    match (name, params) {
        // `sb.setLength(n)` counts UTF-16 units, so the operand is an `Int` the generator must not
        // box to hand over. It answers nothing, which is why it is not one of the builder's
        // reference-carried members.
        ("setLength", [Ty::Int]) => Some((
            "kt_string_builder_set_length",
            vec![reference, Ty::Int],
            Ty::Unit,
        )),
        // `sb.insert(index, value)`: the index is an `Int` the generator hands over unboxed, the
        // value a reference rendered through its own `toString` as `append` renders it. It
        // answers the builder itself.
        // A `CharArray` inserts the characters it holds, an array of anything else is no overload
        // the runtime realizes.
        ("insert", [Ty::Int, value]) => {
            let symbol = match value.array_elem() {
                Some(Ty::Char) => "kt_string_builder_insert_chars",
                Some(_) => return None,
                None if is_char_sequence(*value) => "kt_string_builder_insert_sequence",
                None => "kt_string_builder_insert",
            };
            Some((symbol, vec![reference, Ty::Int, reference], reference))
        }
        // `sb[index] = value` replaces one UTF-16 unit and answers nothing.
        ("set", [Ty::Int, Ty::Char]) => Some((
            "kt_string_builder_set",
            vec![reference, Ty::Int, Ty::Char],
            Ty::Unit,
        )),
        // `sb.deleteAt(index)` removes one UTF-16 unit and answers the builder itself.
        ("deleteAt", [Ty::Int]) => Some((
            "kt_string_builder_delete_at",
            vec![reference, Ty::Int],
            reference,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        runtime_implementation, scalar_member, DeclarationOwner, FunctionSignature,
    };
    use krusty::types::{type_name, wk, Ty};

    #[test]
    fn builder_realizes_sub_sequence_directly_and_through_char_sequence() {
        let builder = type_name("kotlin/text/StringBuilder");
        let char_sequence_ty = Ty::obj_name(wk::char_sequence());
        let reference = Ty::nullable(Ty::obj_name(wk::any()));
        let expected = Some((
            "kt_string_substring",
            vec![reference, Ty::Int, Ty::Int],
            char_sequence_ty,
        ));
        assert_eq!(
            scalar_member(
                DeclarationOwner::classifier(builder),
                "subSequence",
                &[Ty::Int, Ty::Int],
            ),
            expected
        );
        assert_eq!(
            runtime_implementation(
                builder,
                FunctionSignature::new(
                    DeclarationOwner::classifier(wk::char_sequence()),
                    "subSequence",
                    &[Ty::Int, Ty::Int],
                    char_sequence_ty,
                ),
            ),
            expected
        );
    }
}
