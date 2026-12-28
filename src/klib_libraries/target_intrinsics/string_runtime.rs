//! The `kotlin.text` string entries the Native runtime realizes, authenticated by their exact
//! declarations: range comparison, search and character replacement.

use crate::libraries::{CompilerIntrinsic, ExternalCallableKind};
use crate::metadata::semantic::KotlinFunction;
use crate::types::{type_name, Ty};

use super::{exact_type, semantic_type, KlibIntrinsicShape};

/// `String.unsafeRangeEquals(thisOffset: Int, other: String, otherOffset: Int, length: Int):
/// Boolean` in `kotlin.text`.
pub(super) fn string_range_equals(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    let string = Ty::obj("kotlin/String");
    let [this_offset, other, other_offset, length] = declaration.params.as_slice() else {
        return None;
    };
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin/text"))
        && declaration
            .receiver
            .as_ref()
            .is_some_and(|receiver| exact_type(receiver, "kotlin/String"))
        && semantic_type(this_offset) == Some(Ty::Int)
        && exact_type(other, "kotlin/String")
        && semantic_type(other_offset) == Some(Ty::Int)
        && semantic_type(length) == Some(Ty::Int)
        && exact_type(&declaration.ret, "kotlin/Boolean"))
    .then(|| KlibIntrinsicShape {
        operation: CompilerIntrinsic::StringRangeEquals,
        kind: ExternalCallableKind::Extension,
        receiver: Some(string),
        params: vec![string, Ty::Int, string, Ty::Int, Ty::Int],
        ret: Ty::Boolean,
    })
}

/// `String.replace(oldChar: Char, newChar: Char): String` in `kotlin.text`, the private
/// `@GCUnsafeCall("Kotlin_String_replace")` external that the public `replace` calls when it is
/// not ignoring case.
pub(super) fn string_replace_char(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    let string = Ty::obj("kotlin/String");
    let [old_char, new_char] = declaration.params.as_slice() else {
        return None;
    };
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin/text"))
        && declaration
            .receiver
            .as_ref()
            .is_some_and(|receiver| exact_type(receiver, "kotlin/String"))
        && exact_type(old_char, "kotlin/Char")
        && exact_type(new_char, "kotlin/Char")
        && exact_type(&declaration.ret, "kotlin/String"))
    .then(|| KlibIntrinsicShape {
        operation: CompilerIntrinsic::StringReplaceChar,
        kind: ExternalCallableKind::Extension,
        receiver: Some(string),
        params: vec![string, Ty::Char, Ty::Char],
        ret: string,
    })
}

/// `String.nativeIndexOf(sought, fromIndex: Int): Int` and `String.nativeLastIndexOf(sought,
/// fromIndex: Int): Int` in `kotlin.text`, where `sought` is a `String` or a `Char`.
pub(super) fn string_index_of(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
    sought: Ty,
    sought_name: &str,
    last: bool,
) -> Option<KlibIntrinsicShape> {
    let string = Ty::obj("kotlin/String");
    let [value, from] = declaration.params.as_slice() else {
        return None;
    };
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin/text"))
        && declaration
            .receiver
            .as_ref()
            .is_some_and(|receiver| exact_type(receiver, "kotlin/String"))
        && exact_type(value, sought_name)
        && semantic_type(from) == Some(Ty::Int)
        && exact_type(&declaration.ret, "kotlin/Int"))
    .then(|| KlibIntrinsicShape {
        operation: CompilerIntrinsic::StringIndexOf { sought, last },
        kind: ExternalCallableKind::Extension,
        receiver: Some(string),
        params: vec![string, sought, Ty::Int],
        ret: Ty::Int,
    })
}
