//! The Wasm stdlib's GC array classes and the `String` seam over them, recognized by their exact
//! declared signatures. Their members and the two functions moving between a `String` and its
//! code units are declarations of the target's own runtime: this target lays arrays and strings
//! out itself, so each call is realized here as the array instruction it names instead of being
//! linked to the stdlib's body, which reads the stdlib's layout.

use krusty::backend::{BackendCallableFact, DependencyCallableSignature};
use krusty::libraries::ExternalCallableKind;
use krusty::types::{type_name, SemanticCallableOwner, Ty};

use super::super::*;
use super::own_storage_element;

/// Which declaration of the array-storage runtime a call selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::codegen) enum StorageCall {
    /// `len()` of a GC array class: one `array.len`.
    Length,
    /// `get(index)` of a GC array class: one `array.get` of the form's element read.
    Get,
    /// `set(index, value)` of a GC array class: one `array.set`.
    Set,
    /// `WasmCharArray.createString()`: the string over the array's code units.
    StringFromChars,
    /// `String.getChars()`: the code units of a string.
    StringChars,
}

/// The call `signature` declares, when it is exactly a member of a GC array class or one of the
/// two string seam functions of package `kotlin`.
pub(in crate::codegen) fn recognize(
    signature: DependencyCallableSignature<'_>,
) -> Option<StorageCall> {
    let chars = Ty::obj("kotlin/wasm/internal/WasmCharArray");
    match (
        signature.owner,
        signature.kind,
        signature.name,
        signature.parameters,
    ) {
        (
            SemanticCallableOwner::Classifier(owner),
            ExternalCallableKind::Member,
            name,
            parameters,
        ) => {
            let element = own_storage_element(owner)?;
            match (name, parameters) {
                ("len", []) if signature.result == Ty::Int => Some(StorageCall::Length),
                ("get", [index]) if *index == Ty::Int && signature.result == element => {
                    Some(StorageCall::Get)
                }
                ("set", [index, value])
                    if *index == Ty::Int && *value == element && signature.result == Ty::Unit =>
                {
                    Some(StorageCall::Set)
                }
                _ => None,
            }
        }
        (
            SemanticCallableOwner::Package(package),
            ExternalCallableKind::Extension,
            name,
            [receiver],
        ) if package == type_name("kotlin") => match name {
            "createString" if *receiver == chars && signature.result == Ty::String => {
                Some(StorageCall::StringFromChars)
            }
            "getChars" if *receiver == Ty::String && signature.result == chars => {
                Some(StorageCall::StringChars)
            }
            _ => None,
        },
        _ => None,
    }
}

/// The array-storage call `fact` declares, if any.
pub(in crate::codegen) fn call_of(fact: &BackendCallableFact) -> Option<StorageCall> {
    recognize(fact.declared_signature()?)
}

impl Body<'_> {
    /// The array-storage call `target` selects, if any.
    pub(in crate::codegen) fn array_storage_call(
        &self,
        target: krusty::fir::ExternalCallableId,
    ) -> Option<StorageCall> {
        call_of(self.callables.callable(target)?)
    }

    /// Emit `call` over its checked operands.
    pub(in crate::codegen) fn lower_array_storage_call(
        &mut self,
        call: StorageCall,
        dispatch_receiver: Option<u32>,
        extension_receiver_parameter: Option<u32>,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        match (call, dispatch_receiver, extension_receiver_parameter, args) {
            (StorageCall::Length, Some(receiver), None, []) => self.array_storage_length(receiver),
            (StorageCall::Get, Some(receiver), None, [index]) => {
                self.array_storage_get(receiver, *index)
            }
            (StorageCall::Set, Some(receiver), None, [index, value]) => {
                self.array_storage_set(receiver, *index, *value)
            }
            (StorageCall::StringFromChars, None, Some(0), [chars]) => {
                self.string_from_char_storage(*chars)
            }
            (StorageCall::StringChars, None, Some(0), [string]) => {
                self.string_char_storage(*string)
            }
            _ => Err(format!(
                "an array storage call {call:?} with malformed operands"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHARS: &str = "kotlin/wasm/internal/WasmCharArray";

    fn member<'a>(
        owner: &str,
        name: &'a str,
        parameters: &'a [Ty],
        result: Ty,
    ) -> DependencyCallableSignature<'a> {
        DependencyCallableSignature {
            owner: SemanticCallableOwner::Classifier(type_name(owner)),
            name,
            kind: ExternalCallableKind::Member,
            parameters,
            result,
            declaration: None,
        }
    }

    fn extension<'a>(
        package: &str,
        name: &'a str,
        parameters: &'a [Ty],
        result: Ty,
    ) -> DependencyCallableSignature<'a> {
        DependencyCallableSignature {
            owner: SemanticCallableOwner::Package(type_name(package)),
            name,
            kind: ExternalCallableKind::Extension,
            parameters,
            result,
            declaration: None,
        }
    }

    #[test]
    fn a_gc_array_classs_members_are_recognized_by_their_declared_signature() {
        assert_eq!(
            recognize(member(CHARS, "len", &[], Ty::Int)),
            Some(StorageCall::Length)
        );
        assert_eq!(
            recognize(member(CHARS, "get", &[Ty::Int], Ty::Char)),
            Some(StorageCall::Get)
        );
        assert_eq!(
            recognize(member(CHARS, "set", &[Ty::Int, Ty::Char], Ty::Unit)),
            Some(StorageCall::Set)
        );
        // The byte storage class reads and writes `Byte`s, whichever array it backs.
        let bytes = "kotlin/wasm/internal/WasmByteArray";
        assert_eq!(
            recognize(member(bytes, "get", &[Ty::Int], Ty::Byte)),
            Some(StorageCall::Get)
        );
        assert_eq!(
            recognize(member(bytes, "get", &[Ty::Int], Ty::Boolean)),
            None
        );
    }

    #[test]
    fn a_member_with_another_shape_owner_or_kind_is_no_array_instruction() {
        // The element is the class's own, the index an `Int`, and the result what the member
        // declares.
        assert_eq!(recognize(member(CHARS, "get", &[Ty::Int], Ty::Int)), None);
        assert_eq!(recognize(member(CHARS, "get", &[Ty::Long], Ty::Char)), None);
        assert_eq!(recognize(member(CHARS, "len", &[], Ty::Long)), None);
        assert_eq!(
            recognize(member(CHARS, "set", &[Ty::Int, Ty::Int], Ty::Unit)),
            None
        );
        assert_eq!(recognize(member(CHARS, "size", &[], Ty::Int)), None);
        // Another class of the same member names is not a GC array class.
        assert_eq!(
            recognize(member("other/WasmCharArray", "len", &[], Ty::Int)),
            None
        );
        assert_eq!(
            recognize(member("kotlin/CharArray", "get", &[Ty::Int], Ty::Char)),
            None
        );
        // A top-level function of the owner's name is not its member.
        assert_eq!(
            recognize(extension(CHARS, "len", &[Ty::obj(CHARS)], Ty::Int)),
            None
        );
    }

    #[test]
    fn the_string_seam_is_recognized_by_its_whole_extension_shape() {
        let chars = Ty::obj(CHARS);
        assert_eq!(
            recognize(extension("kotlin", "createString", &[chars], Ty::String)),
            Some(StorageCall::StringFromChars)
        );
        assert_eq!(
            recognize(extension("kotlin", "getChars", &[Ty::String], chars)),
            Some(StorageCall::StringChars)
        );
        assert_eq!(
            recognize(extension(
                "kotlin",
                "createString",
                &[Ty::String],
                Ty::String
            )),
            None
        );
        assert_eq!(
            recognize(extension("kotlin", "getChars", &[chars], chars)),
            None
        );
        assert_eq!(
            recognize(extension("other", "createString", &[chars], Ty::String)),
            None
        );
        let parameters = [chars];
        let mut top_level = extension("kotlin", "createString", &parameters, Ty::String);
        top_level.kind = ExternalCallableKind::TopLevel;
        assert_eq!(recognize(top_level), None);
    }
}
