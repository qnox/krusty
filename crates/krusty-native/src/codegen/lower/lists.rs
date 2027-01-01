//! `listOf(...)` and what a program does with the list it answers.
//!
//! A list is an ordinary heap object of a runtime-owned type holding the `Array<T>` a vararg call
//! already built — which is what Kotlin's own `listOf(vararg)` wraps too, and what makes its
//! elements traced by a collector that already knows how to trace an array. The runtime answers its
//! members (`src/native/runtime/krusty_rt.c`, the `lists` section) so `equals`, `hashCode` and
//! `toString` agree with what the Kotlin declaration says.
//!
//! Only the READ-ONLY list is realized, and only `listOf`/`emptyList` produce one. `MutableList`,
//! `Set` and `Map` are not this type and decline by name, so a program using one is skipped rather
//! than answered wrongly.
//!
//! `Lazy` lives here as well — `by lazy { … }` is a delegate object like any other, and computing
//! its value is the one place the runtime calls back into emitted code.
//!
//! `Pair` lives here too, for the same reasons in miniature: `a to b` is a heap object of a
//! runtime-owned type holding two references, and the runtime answers its members so that the three
//! `kotlin.Any` declares agree with what Kotlin's data class says. `Triple` is not one of these.
//!
//! Which call reaches the runtime is decided by the RECEIVER's type, never by the owner declaring
//! the member: `iterator` is declared on `Iterable` and `hasNext` on `Iterator`, both of which a
//! user class may implement, and keying on the owner would send a user's object into the runtime.
//! Keying on the receiver is sound for the same reason it is for ranges — a file declaring a class
//! that implements one of these interfaces overrides a dependency method, and is declined whole.

use super::implementor_dispatch::ImplementorArm;
use super::*;
use krusty::types::CollectionKind;

/// Whether a list's `addAll` makes room before it reads its argument, as kotlinc-native's library
/// does ([`krusty::kotlin_version::Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument`]), or
/// reads the argument first, under `-Xfix-kotlinc-defects`.
fn add_all_grows_first(profile: krusty::kotlin_version::ReferenceProfile) -> bool {
    profile.has(krusty::kotlin_version::Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument)
}

/// The runtime's `MutableCollection.addAll`, read as [`add_all_grows_first`] says.
pub(super) fn collection_add_all_symbol(
    profile: krusty::kotlin_version::ReferenceProfile,
) -> &'static str {
    if add_all_grows_first(profile) {
        "kt_mutable_collection_add_all"
    } else {
        "kt_mutable_collection_add_all_reading_first"
    }
}

/// The runtime's `addAll(index, elements)`, read as [`add_all_grows_first`] says.
fn list_add_all_at_symbol(profile: krusty::kotlin_version::ReferenceProfile) -> &'static str {
    if add_all_grows_first(profile) {
        "kt_mutable_list_add_all_at"
    } else {
        "kt_mutable_list_add_all_at_reading_first"
    }
}

/// Whether a type is one of the list shapes the runtime builds.
///
/// `Iterable` is deliberately NOT one of them — a range is one, and answering a range's `size` out
/// of a list's header reads a bound as a pointer.
fn is_list(file: &FileLowering<'_>, ty: Ty) -> bool {
    file.mapped_collection(ty)
        .is_some_and(|collection| collection.kind == krusty::types::CollectionKind::List)
}

/// Whether a type is `Collection` itself, which a list, a set and a map's views all are. Its
/// members the runtime answers by the receiver's descriptor rather than by one shape's header.
fn is_collection(file: &FileLowering<'_>, ty: Ty) -> bool {
    file.mapped_collection(ty)
        .is_some_and(|collection| collection.kind == krusty::types::CollectionKind::Collection)
}

/// Whether the receiver has the exact standard-library declaration identity this native
/// implementation realizes.
fn has_standard_identity(ty: Ty, predicate: fn(krusty::types::TypeName) -> bool) -> bool {
    ty.non_null().obj_internal().is_some_and(predicate)
}

/// The runtime function answering one member of a `Pair`.
///
/// `component1`/`component2` are what a destructuring reads, and are the same two questions under
/// the names the convention uses.
fn pair_symbol(
    signature: super::super::super::intrinsics::FunctionSignature<'_>,
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    if !super::super::super::intrinsics::classifier_matches(
        signature.owner.physical(),
        "kotlin/Pair",
    ) {
        return None;
    }
    Some(match (signature.name, signature.params, signature.ret) {
        ("first" | "component1", [], ret) if ret.is_reference() => {
            ("kt_pair_first", vec![any()], any())
        }
        ("second" | "component2", [], ret) if ret.is_reference() => {
            ("kt_pair_second", vec![any()], any())
        }
        _ => return None,
    })
}

/// The runtime function answering one member of an `IndexedValue`.
///
/// `component1`/`component2` are what a destructuring reads, and are the same two questions under
/// the names the convention uses. The index is an `Int` the generator must not box to ask about,
/// which is why each signature is spelled out.
fn indexed_value_symbol(
    signature: super::super::super::intrinsics::FunctionSignature<'_>,
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    if !super::super::super::intrinsics::classifier_matches(
        signature.owner.physical(),
        "kotlin/collections/IndexedValue",
    ) {
        return None;
    }
    Some(match (signature.name, signature.params, signature.ret) {
        ("index" | "component1", [], Ty::Int) => ("kt_indexed_value_index", vec![any()], Ty::Int),
        ("value" | "component2", [], ret) if ret.is_reference() => {
            ("kt_indexed_value_value", vec![any()], any())
        }
        _ => return None,
    })
}

pub(in super::super) fn realizes_dependency_getter(
    getter: krusty::backend::DependencyGetterSignature<'_>,
) -> bool {
    let signature = super::super::super::intrinsics::FunctionSignature::new(
        super::super::super::intrinsics::DeclarationOwner::callable(
            getter.owner,
            Some(krusty::types::SemanticCallableOwner::Classifier(
                getter.owner,
            )),
        ),
        getter.name,
        getter.parameters,
        getter.result,
    );
    pair_symbol(signature).is_some() || indexed_value_symbol(signature).is_some()
}

/// Whether the runtime leaves a member of `Pair` or `IndexedValue` to the library's own body: the
/// runtime answers exactly the members `pair_symbol` and `indexed_value_symbol` name and the
/// members of `kotlin.Any`, so `copy` and every other member run their serialized bodies.
pub(in super::super) fn leaves_represented_member_to_library(
    declaration: krusty::backend::DependencyCallableSignature<'_>,
) -> bool {
    let krusty::types::SemanticCallableOwner::Classifier(owner) = declaration.owner else {
        return false;
    };
    if declaration.kind != krusty::libraries::ExternalCallableKind::Member {
        return false;
    }
    let signature = super::super::super::intrinsics::FunctionSignature::new(
        super::super::super::intrinsics::DeclarationOwner::callable(owner, Some(declaration.owner)),
        declaration.name,
        declaration.parameters,
        declaration.result,
    );
    let is_pair = super::super::super::intrinsics::classifier_matches(owner, "kotlin/Pair");
    let is_indexed_value = super::super::super::intrinsics::classifier_matches(
        owner,
        "kotlin/collections/IndexedValue",
    );
    let answered = pair_symbol(signature).is_some()
        || indexed_value_symbol(signature).is_some()
        || matches!(
            (declaration.name, declaration.parameters, declaration.result),
            ("equals", [parameter], Ty::Boolean) if *parameter == any()
        )
        || matches!(
            (declaration.name, declaration.parameters, declaration.result),
            ("hashCode", [], Ty::Int) | ("toString", [], Ty::String)
        );
    (is_pair || is_indexed_value) && !answered
}

/// The type one of those reads answers with: the index is an `Int`, the value a reference.
pub(super) fn indexed_value_getter_ty(name: &str) -> Ty {
    match name {
        "index" | "component1" => Ty::Int,
        _ => any(),
    }
}

/// The runtime function answering one list member, with the types it is carried at.
///
/// `size` and an index are `Int`s the generator must not box to ask about, which is why each
/// signature is spelled out rather than taken as all-references.
/// `physical` is the member's REALIZED parameter list, which is what recovers `removeAt`.
///
/// Kotlin's `MutableList` declares `remove(element: E)` and `removeAt(index: Int)`. There is no
/// `remove(Int)` in Kotlin — the rename is deliberate, and it exists precisely so that removing
/// the element `2` cannot be confused with removing the element AT `2`.
///
/// Both still arrive here as `remove`, for the reason [`kotlin_owner`] exists: `removeAt` is
/// REALIZED as `java.util.List.remove(int)`, and a mapped builtin whose realization names a
/// different physical member hands over that physical name — the same way `CharSequence.get`
/// arrives as `charAt` and `Number.toByte` as `byteValue`.
///
/// Only the PHYSICAL parameter can tell the two apart, and the distinction is not academic:
/// `MutableList<Int>.remove(10)` substitutes `E` to `Int`, so the SEMANTIC parameter of the
/// ELEMENT overload is `Int` as well, and reading that one turns "remove the element 10" into
/// "remove at index 10" — an out-of-range index where Kotlin simply answers `false`. The
/// realizations differ where it counts: the index one takes an `Int` and the element one takes the
/// erased reference, whatever `E` was substituted to.
fn list_symbol(
    profile: krusty::kotlin_version::ReferenceProfile,
    declaration: classifier_shapes::CollectionDeclaration,
    signature: super::super::super::intrinsics::FunctionSignature<'_>,
    physical: &[Ty],
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    // The operand is the last physical parameter. This matters for mapped realizations because
    // the semantic parameter may have been substituted to the same Kotlin type in both overloads,
    // while the physical parameter still distinguishes the JVM-compatible representation.
    let operand = physical.last().map(|ty| ty.non_null());
    let by_index = matches!(operand, Some(Ty::Int));
    let reads = declaration.reads(&[CollectionKind::Collection, CollectionKind::List]);
    let mutates = declaration.mutates(&[CollectionKind::Collection, CollectionKind::List]);
    Some(match (signature.name, signature.params, signature.ret) {
        // `List.size` is a Kotlin property over a Java method, so the provider may present the
        // getter under either spelling; both name the same question.
        ("getSize" | "size", [], Ty::Int) if reads => ("kt_list_size", vec![any()], Ty::Int),
        ("isEmpty", [], Ty::Boolean) if reads => ("kt_list_is_empty", vec![any()], Ty::Boolean),
        ("get", [Ty::Int], ret) if reads && ret.is_reference() => {
            ("kt_list_get", vec![any(), Ty::Int], any())
        }
        // The range of a list as a view. Either face selects it: whether the view may write is the
        // parent's to say at run time, as it is for the JVM's, not the static type's.
        ("subList", [Ty::Int, Ty::Int], ret) if (reads || mutates) && ret.is_reference() => {
            ("kt_list_sub_list", vec![any(), Ty::Int, Ty::Int], any())
        }
        // The iterator over a list from its start or from an index: either face selects it, as
        // `subList` does, because the iterator is the runtime's own.
        ("listIterator", [], ret) if (reads || mutates) && ret.is_reference() => {
            ("kt_list_list_iterator_from_start", vec![any()], any())
        }
        ("listIterator", [Ty::Int], ret) if (reads || mutates) && ret.is_reference() => {
            ("kt_list_list_iterator", vec![any(), Ty::Int], any())
        }
        ("indexOf", [element], Ty::Int) if reads && element.is_reference() => {
            ("kt_list_index_of", vec![any(), any()], Ty::Int)
        }
        ("lastIndexOf", [element], Ty::Int) if reads && element.is_reference() => {
            ("kt_list_last_index_of", vec![any(), any()], Ty::Int)
        }
        ("contains", [element], Ty::Boolean) if reads && element.is_reference() => {
            ("kt_list_contains", vec![any(), any()], Ty::Boolean)
        }
        ("containsAll", [elements], Ty::Boolean) if reads && elements.is_reference() => (
            "kt_collection_contains_all",
            vec![any(), any()],
            Ty::Boolean,
        ),
        ("listIterator", [], ret) if reads && ret.is_reference() => {
            ("kt_list_iterator", vec![any()], any())
        }
        ("listIterator", [Ty::Int], ret) if reads && ret.is_reference() => {
            ("kt_list_iterator_at", vec![any(), Ty::Int], any())
        }
        // The mutating half, declared on the MUTABLE face (or by `ArrayList` itself). A read-only
        // face never declares one, so a same-shaped member of anything else stays its own.
        ("add", [element], Ty::Boolean) if mutates && element.is_reference() => {
            ("kt_mutable_list_add", vec![any(), any()], Ty::Boolean)
        }
        ("add", [Ty::Int, element], Ty::Unit) if mutates && element.is_reference() => (
            "kt_mutable_list_add_at",
            vec![any(), Ty::Int, any()],
            Ty::Unit,
        ),
        ("addAll", [Ty::Int, elements], Ty::Boolean) if mutates && elements.is_reference() => (
            list_add_all_at_symbol(profile),
            vec![any(), Ty::Int, any()],
            Ty::Boolean,
        ),
        ("set", [Ty::Int, element], ret)
            if mutates && element.is_reference() && ret.is_reference() =>
        {
            ("kt_mutable_list_set", vec![any(), Ty::Int, any()], any())
        }
        // `ArrayList.ensureCapacity`: a hint about storage, which the runtime's list sizes itself.
        ("ensureCapacity", [Ty::Int], Ty::Unit) if mutates => (
            "kt_mutable_list_ensure_capacity",
            vec![any(), Ty::Int],
            Ty::Unit,
        ),
        // `ArrayList.trimToSize`: drops the spare capacity, which is still a modification.
        ("trimToSize", [], Ty::Unit) if mutates => {
            ("kt_mutable_list_trim_to_size", vec![any()], Ty::Unit)
        }
        ("removeAt", [Ty::Int], ret) if mutates && ret.is_reference() => {
            ("kt_mutable_list_remove_at", vec![any(), Ty::Int], any())
        }
        // `removeAt`, under the name its realization gave it; see the note on this function.
        ("remove", [Ty::Int], ret) if mutates && by_index && ret.is_reference() => {
            ("kt_mutable_list_remove_at", vec![any(), Ty::Int], any())
        }
        ("remove", [element], Ty::Boolean) if mutates && element.is_reference() => {
            ("kt_mutable_list_remove", vec![any(), any()], Ty::Boolean)
        }
        ("removeAll", [elements], Ty::Boolean) if mutates && elements.is_reference() => (
            "kt_mutable_list_remove_all",
            vec![any(), any()],
            Ty::Boolean,
        ),
        ("retainAll", [elements], Ty::Boolean) if mutates && elements.is_reference() => (
            "kt_mutable_list_retain_all",
            vec![any(), any()],
            Ty::Boolean,
        ),
        ("clear", [], Ty::Unit) if mutates => ("kt_mutable_list_clear", vec![any()], Ty::Unit),
        ("addAll", [elements], Ty::Boolean) if mutates && elements.is_reference() => (
            collection_add_all_symbol(profile),
            vec![any(), any()],
            Ty::Boolean,
        ),
        _ => return None,
    })
}

/// The runtime function for one member `ListIterator` declares over a list's iterator: the steps
/// back and the positions on either side of the cursor. `hasNext` and `next` are every iterator's
/// and the walk answers them.
fn list_iterator_symbol(
    declaration: classifier_shapes::CollectionDeclaration,
    signature: super::super::super::intrinsics::FunctionSignature<'_>,
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    // `MutableListIterator.set` replaces the element the last step answered, in the list the
    // runtime's iterator walks. A source class that implements the interface answers it itself.
    if declaration.mutates(&[CollectionKind::ListIterator]) {
        match (signature.name, signature.params, signature.ret) {
            ("set", [_], Ty::Unit) => {
                return Some(("kt_list_iterator_set", vec![any(), any()], Ty::Unit));
            }
            ("add", [_], Ty::Unit) => {
                return Some(("kt_list_iterator_add", vec![any(), any()], Ty::Unit));
            }
            _ => {}
        }
    }
    if declaration.mutates(&[CollectionKind::Iterator, CollectionKind::ListIterator])
        && (signature.name, signature.params, signature.ret) == ("remove", &[][..], Ty::Unit)
    {
        return Some(("kt_iterator_remove", vec![any()], Ty::Unit));
    }
    if !declaration.reads(&[CollectionKind::ListIterator]) {
        return None;
    }
    Some(match (signature.name, signature.params, signature.ret) {
        ("hasPrevious", [], Ty::Boolean) => {
            ("kt_list_iterator_has_previous", vec![any()], Ty::Boolean)
        }
        ("previous", [], ret) if ret.is_reference() => {
            ("kt_list_iterator_previous", vec![any()], any())
        }
        ("nextIndex", [], Ty::Int) => ("kt_list_iterator_next_index", vec![any()], Ty::Int),
        ("previousIndex", [], Ty::Int) => ("kt_list_iterator_previous_index", vec![any()], Ty::Int),
        _ => return None,
    })
}

/// The runtime function for one list, set, collection or list-iterator member, selected by the
/// receiver's collection kind and the declaration's physical parameters.
///
/// `ArrayList.contains` is declared on `AbstractMutableList`. The receiver is still the runtime's
/// list, so the operation is that list's, not a member the owner alone names.
pub(super) fn collection_runtime_member(
    file: &FileLowering<'_>,
    ty: Ty,
    signature: super::super::super::intrinsics::FunctionSignature<'_>,
    physical: &[Ty],
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    // A list's iterator, held as a `ListIterator`: its steps back are the runtime's too.
    if file.iteration_shape_of(ty)
        == Some(super::super::super::intrinsics::CollectionShape::Iterator)
    {
        let owner = signature.owner.semantic_classifier()?;
        let declaration = classifier_shapes::collection_declaration(file.classifiers, owner)?;
        return list_iterator_symbol(declaration, signature);
    }
    if let Some(member) = super::maps::set_runtime_member(file, ty, signature) {
        return Some(member);
    }
    if let Some(member) = super::maps::map_runtime_member(file, ty, signature) {
        return Some(member);
    }
    let list = is_list(file, ty);
    if !(list || is_collection(file, ty)) {
        return None;
    }
    let owner = signature.owner.semantic_classifier()?;
    let declaration =
        classifier_shapes::collection_declaration(file.classifiers, owner).or_else(|| {
            let internal = ty.non_null().obj_internal()?;
            file.standard_collection_implementation(internal)
                .map(classifier_shapes::CollectionDeclaration::Implementation)
        })?;
    if list {
        list_symbol(file.ir.reference, declaration, signature, physical)
    } else {
        collection_symbol(file.ir.reference, declaration, signature)
    }
}

/// The runtime function answering one member declared on `Collection` itself, for a receiver
/// typed by no narrower collection. Which collection stands behind it is the descriptor's to say,
/// so each entry point asks it rather than reading one shape's header.
fn collection_symbol(
    profile: krusty::kotlin_version::ReferenceProfile,
    declaration: classifier_shapes::CollectionDeclaration,
    signature: super::super::super::intrinsics::FunctionSignature<'_>,
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    let reads = declaration.reads(&[CollectionKind::Collection]);
    let mutates = declaration.mutates(&[CollectionKind::Collection]);
    Some(match (signature.name, signature.params, signature.ret) {
        ("getSize" | "size", [], Ty::Int) if reads => ("kt_collection_size", vec![any()], Ty::Int),
        ("isEmpty", [], Ty::Boolean) if reads => {
            ("kt_collection_is_empty", vec![any()], Ty::Boolean)
        }
        ("contains", [element], Ty::Boolean) if reads && element.is_reference() => {
            ("kt_iterable_contains", vec![any(), any()], Ty::Boolean)
        }
        ("containsAll", [elements], Ty::Boolean) if reads && elements.is_reference() => (
            "kt_collection_contains_all",
            vec![any(), any()],
            Ty::Boolean,
        ),
        // The mutating half, declared on `MutableCollection`: the mutable face of the same mapping.
        ("add", [element], Ty::Boolean) if mutates && element.is_reference() => {
            ("kt_mutable_collection_add", vec![any(), any()], Ty::Boolean)
        }
        ("remove", [element], Ty::Boolean) if mutates && element.is_reference() => (
            "kt_mutable_collection_remove",
            vec![any(), any()],
            Ty::Boolean,
        ),
        ("removeAll", [elements], Ty::Boolean) if mutates && elements.is_reference() => (
            "kt_mutable_collection_remove_all",
            vec![any(), any()],
            Ty::Boolean,
        ),
        ("retainAll", [elements], Ty::Boolean) if mutates && elements.is_reference() => (
            "kt_mutable_collection_retain_all",
            vec![any(), any()],
            Ty::Boolean,
        ),
        ("addAll", [elements], Ty::Boolean) if mutates && elements.is_reference() => (
            collection_add_all_symbol(profile),
            vec![any(), any()],
            Ty::Boolean,
        ),
        ("clear", [], Ty::Unit) if mutates => {
            ("kt_mutable_collection_clear", vec![any()], Ty::Unit)
        }
        _ => return None,
    })
}

/// The runtime's own entry point for a member: the arm taken when the receiver is an object the
/// runtime made.
pub(super) struct RuntimeEntry<'c> {
    pub(super) symbol: &'static str,
    /// The entry point's parameter carriers, the receiver's first.
    pub(super) carried: &'c [Ty],
    /// What the entry point hands back.
    pub(super) answer: Ty,
}

/// The runtime entry that takes or answers a bare scalar where the call site holds one: an element
/// read at an `Int` or `Long` site hands over the number rather than a box the site would unbox,
/// and an `Int` or `Long` appended to a list is stored as the number rather than as a box made for
/// it. The twin and the generic entry do the same thing to any list; only what travels between them
/// differs, so any list the generic entry handles, the twin handles. A set or a map asked for a
/// number is asked with the number, where the generic entry would be handed a box made only for the
/// question. `operands` are the physical types of the call's arguments.
pub(super) fn scalar_entry(
    symbol: &str,
    carried: &[Ty],
    answer: Ty,
    operands: &[Option<Ty>],
    ret: Ty,
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    Some(match (symbol, operands, ret) {
        ("kt_list_get", _, Ty::Int) => ("kt_list_get_int", carried.to_vec(), Ty::Int),
        ("kt_iterator_next", _, Ty::Int) => ("kt_iterator_next_int", carried.to_vec(), Ty::Int),
        ("kt_list_get", _, Ty::Long) => ("kt_list_get_long", carried.to_vec(), Ty::Long),
        ("kt_iterator_next", _, Ty::Long) => ("kt_iterator_next_long", carried.to_vec(), Ty::Long),
        ("kt_mutable_list_add", [Some(Ty::Int)], _) if answer == Ty::Boolean => (
            "kt_mutable_list_add_int",
            vec![carried[0], Ty::Int],
            Ty::Boolean,
        ),
        ("kt_mutable_collection_add", [Some(Ty::Int)], _) if answer == Ty::Boolean => (
            "kt_mutable_collection_add_int",
            vec![carried[0], Ty::Int],
            Ty::Boolean,
        ),
        ("kt_mutable_list_add", [Some(Ty::Long)], _) if answer == Ty::Boolean => (
            "kt_mutable_list_add_long",
            vec![carried[0], Ty::Long],
            Ty::Boolean,
        ),
        (
            "kt_set_contains" | "kt_map_contains_key" | "kt_map_get",
            [Some(key @ (Ty::Int | Ty::Long))],
            _,
        ) => (
            number_key_entry(symbol, *key)?,
            vec![carried[0], *key],
            answer,
        ),
        _ => return None,
    })
}

/// The entry that asks a set or a map for a key the site holds as a number, without a box made
/// only to ask with.
fn number_key_entry(symbol: &str, key: Ty) -> Option<&'static str> {
    Some(match (symbol, key) {
        ("kt_set_contains", Ty::Int) => "kt_set_contains_int",
        ("kt_set_contains", Ty::Long) => "kt_set_contains_long",
        ("kt_map_contains_key", Ty::Int) => "kt_map_contains_key_int",
        ("kt_map_contains_key", Ty::Long) => "kt_map_contains_key_long",
        ("kt_map_get", Ty::Int) => "kt_map_get_int",
        ("kt_map_get", Ty::Long) => "kt_map_get_long",
        _ => return None,
    })
}

/// The receiver, operands and result type of a call whose member the program's classes may
/// implement.
pub(super) struct MemberOperands<'a> {
    pub(super) receiver: u32,
    pub(super) args: &'a [u32],
    pub(super) ret: Ty,
}

impl BodyLowering<'_, '_, '_> {
    /// Realize the selected provider's storage plan, never a callable spelling or substituted
    /// physical parameter. Packed mutable storage copies the array; readonly storage wraps it.
    pub(super) fn list_storage_construction(
        &mut self,
        plan: krusty::libraries::ListStorageConstruction,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        use krusty::libraries::ListStorageConstruction;
        match (plan, args) {
            (ListStorageConstruction::ReadonlyEmpty, []) => {
                self.runtime_call("kt_list_empty", &[], any(), &[])
            }
            (ListStorageConstruction::MutableEmpty, []) => {
                self.runtime_call("kt_mutable_list_new", &[], any(), &[])
            }
            (ListStorageConstruction::ReadonlySingleton, [element]) => self.list_single(*element),
            (ListStorageConstruction::ReadonlyPacked, [elements]) => self.list_of(*elements),
            (ListStorageConstruction::MutablePacked, [elements]) => self.mutable_list_of(*elements),
            _ => Err("a list storage construction with malformed operands".into()),
        }
    }

    /// `mutableListOf(a, b, c)`: a growable list holding a COPY of the vararg array's elements.
    ///
    /// Copied rather than shared, which is the one place this differs from `listOf`: the array a
    /// vararg call built belongs to the caller, and a list that could be written through would
    /// reach back into it.
    fn mutable_list_of(&mut self, elements: u32) -> Result<Option<Value>, Unsupported> {
        let elements = self.reference(elements)?;
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call("kt_mutable_list_of", &[any()], any(), &[elements])
    }

    /// `ReadOnlyProperty.getValue` on a delegate this FILE declares.
    ///
    /// Unlike `ReadWriteProperty`, whose `notNull()` and `observable(…)` the runtime builds itself,
    /// this runtime makes no `ReadOnlyProperty` at all — so every object that can stand behind the
    /// type is a class of this file, and the dispatch among them is exhaustive. The last arm is
    /// still emitted and still fails loudly: an object of neither class cannot arrive, and saying
    /// so where it would is cheaper than reasoning about it later.
    ///
    /// A call through the interface cannot go through a slot: an override of a DEPENDENCY member
    /// takes a slot of its own, so the interface names no number to dispatch on. Testing the
    /// receiver against each implementor is what that leaves, and it is the same dispatch a
    /// collection member of a type this file implements already uses.
    pub(super) fn read_only_property_member(
        &mut self,
        internal: krusty::types::TypeName,
        target: krusty::fir::ExternalCallableId,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        if !super::super::super::intrinsics::classifier_matches(
            signature.owner.physical(),
            "kotlin/properties/ReadOnlyProperty",
        ) || signature.name != "getValue"
            || !matches!(signature.params, [_, _])
            || !signature.ret.is_reference()
            || args.len() != 2
        {
            return None;
        }
        let declared = self.file.implementors_of(internal);
        let implementors: Vec<ImplementorArm> = declared
            .iter()
            .filter_map(|&class| self.external_override_slot(class, target, signature.params))
            .collect();
        // A class whose `getValue` this generator cannot place leaves the set short, and a
        // dispatch missing an arm would answer the wrong body for it.
        if implementors.is_empty() || implementors.len() != declared.len() {
            return None;
        }
        Some(self.read_only_property_dispatch(&implementors, receiver, args, ret))
    }

    fn read_only_property_dispatch(
        &mut self,
        implementors: &[ImplementorArm],
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let object = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        // Each operand once, at whatever type it already has; every arm converts from there.
        let mut operands = Vec::with_capacity(args.len());
        for argument in args {
            let Some(operand) = self.handed_over(*argument)? else {
                return Ok(None);
            };
            operands.push(operand);
        }
        let produced = self.dispatch_by_implementor_with(
            implementors,
            object,
            &operands,
            ret,
            false,
            |body, _| {
                // Unreachable: the arms above cover every class that can stand behind the type.
                body.runtime_call("kt_abstract_method_called", &[], Ty::Unit, &[])?;
                Ok(Some(body.builder.ins().iconst(types::I64, 0)))
            },
        )?;
        Ok(produced)
    }

    /// `a to b`, or `None` when the declaration is something else.
    ///
    /// It is an extension of the tuples file facade rather than a member of anything, so it arrives
    /// with its left operand as the receiver and its right as the one argument.
    pub(super) fn pair_construction(
        &mut self,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        receiver: u32,
        args: &[u32],
    ) -> Option<Result<Option<Value>, Unsupported>> {
        if !super::super::super::intrinsics::is_tuples_facade(signature.owner)
            || signature.name != "to"
            || !signature.receiver.is_some_and(Ty::is_reference)
            || !matches!(signature.params, [value] if value.is_reference())
            || !signature.ret.is_reference()
        {
            return None;
        }
        let [second] = args else { return None };
        Some(self.pair_of(receiver, *second))
    }

    pub(super) fn pair_of(
        &mut self,
        first: u32,
        second: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let first = self.reference(first)?;
        if self.terminated {
            return Ok(None);
        }
        let second = self.reference(second)?;
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call("kt_pair_of", &[any(), any()], any(), &[first, second])
    }

    /// `p.first` — a checked read of a dependency property the runtime answers.
    ///
    /// The RECEIVER is part of the question, not just the getter's name: a range declares `first`
    /// too, and answering a range's bound out of a pair's header reads it as a pointer.
    pub(super) fn pair_getter(
        &self,
        target: krusty::fir::ExternalPropertyId,
        receiver: u32,
    ) -> Option<String> {
        if !self
            .checked_type(receiver)
            .is_some_and(|ty| has_standard_identity(ty, super::classifier_shapes::is_pair))
        {
            return None;
        }
        let property = self.file.callables.property(target)?;
        if !matches!(property.name.as_ref(), "first" | "second") || !property.result.is_reference()
        {
            return None;
        }
        Some(property.name.to_string())
    }

    /// `Iterable<T>.toList()`: the runtime's read-only list of the receiver's elements, which is
    /// the receiver itself when the runtime made it read-only.
    pub(super) fn iterable_to_list(&mut self, iterable: u32) -> Result<Option<Value>, Unsupported> {
        let iterable = self.reference(iterable)?;
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call("kt_iterable_read_only_list", &[any()], any(), &[iterable])
    }

    /// `listOf(vararg elements)`: the read-only list over the array it is handed. A call packs an
    /// array nothing else holds. A callable reference hands over the program's own array whole
    /// (Kotlin before 2.5), whose later writes the list shows.
    fn list_of(&mut self, elements: u32) -> Result<Option<Value>, Unsupported> {
        let array = self.reference(elements)?;
        if self.terminated {
            return Ok(None);
        }
        let symbol = if self.packs_a_new_array(elements) {
            "kt_list_of"
        } else {
            "kt_list_viewing"
        };
        self.runtime_call(symbol, &[any()], any(), &[array])
    }

    /// Whether `array` is packed where it is evaluated, so nothing else holds it.
    fn packs_a_new_array(&self, array: u32) -> bool {
        match self.file.ir.expr(array) {
            IrExpr::Vararg { .. } => true,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.packs_a_new_array(*arg),
            _ => false,
        }
    }

    /// `listOf(x)`: the one-element array the list needs, since this overload hands over no array.
    ///
    /// Kotlin/Native's standard library answers `arrayListOf(x)` here, a list the program can add
    /// to. This runtime answers the read-only list every other `listOf` is, unless the program
    /// asks for kotlinc-native's
    /// ([`krusty::kotlin_version::Quirk::SingleElementListIsArrayList`]).
    fn list_single(&mut self, element: u32) -> Result<Option<Value>, Unsupported> {
        let value = self.reference(element)?;
        if self.terminated {
            return Ok(None);
        }
        let symbol = if self
            .file
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::SingleElementListIsArrayList)
        {
            "kt_mutable_list_single"
        } else {
            "kt_list_single"
        };
        self.runtime_call(symbol, &[any()], any(), &[value])
    }

    /// `values.size` — a checked read of a dependency property whose getter the runtime answers.
    ///
    /// The receiver settles which objects the getter may be asked of, exactly as it does for a
    /// call. Returns the getter's name, so the caller answers it as an explicit call would.
    /// `iv.index` / `iv.value` — a checked read of a dependency property the runtime answers.
    ///
    /// Returns the getter's name, so the caller can route it through [`Self::list_member`] exactly
    /// as an explicit call to it would be.
    pub(super) fn indexed_value_getter(
        &self,
        target: krusty::fir::ExternalPropertyId,
        receiver: u32,
    ) -> Option<String> {
        if !self
            .checked_type(receiver)
            .is_some_and(|ty| has_standard_identity(ty, super::classifier_shapes::is_indexed_value))
        {
            return None;
        }
        let property = self.file.callables.property(target)?;
        match (property.name.as_ref(), property.result) {
            ("index", Ty::Int) => {}
            ("value", ret) if ret.is_reference() => {}
            _ => return None,
        }
        Some(property.name.to_string())
    }

    pub(super) fn list_getter(
        &self,
        target: krusty::fir::ExternalPropertyId,
        receiver: u32,
    ) -> Option<String> {
        let ty = self.checked_type(receiver)?;
        let set = super::maps::is_set(self.file, ty);
        if !(is_list(self.file, ty) || is_collection(self.file, ty) || set) {
            return None;
        }
        let property = self.file.callables.property(target)?;
        // The selected getter's declaring owner and complete shape decide: a dependency subtype
        // that declares its own `size` is reached through its own declaration, never this table.
        // Read the selected property's normalized name, not its accessor's target spelling (for
        // example KLIB's `<get-size>`). The property ID already joins these exact declarations.
        let getter = self.file.callables.callable(property.getter)?;
        let Some(krusty::types::SemanticCallableOwner::Classifier(owner)) =
            getter.declaration_owner
        else {
            return None;
        };
        let declaration = classifier_shapes::collection_declaration(self.file.classifiers, owner)?;
        let signature = super::super::super::intrinsics::FunctionSignature::new(
            super::super::super::intrinsics::DeclarationOwner::callable(
                getter.physical_owner,
                getter.declaration_owner,
            ),
            &property.name,
            &getter.params,
            getter.ret,
        );
        let (symbol, _, _) = if is_list(self.file, ty) {
            list_symbol(
                self.file.ir.reference,
                declaration,
                signature,
                &getter.physical_params,
            )?
        } else if set {
            super::maps::set_runtime_member(self.file, ty, signature)?
        } else {
            collection_symbol(self.file.ir.reference, declaration, signature)?
        };
        // A set's runtime size is its map's (`kt_map_size`); `kt_collection_size` reads that for a
        // set the runtime made, as it reads a list's.
        matches!(
            symbol,
            "kt_list_size" | "kt_collection_size" | "kt_map_size"
        )
        .then(|| property.name.to_string())
    }

    /// A checked dependency-property read over one of the runtime-owned representations in this
    /// module. The selected property identity is validated by the corresponding getter helper.
    pub(super) fn list_property_member(
        &mut self,
        name: &str,
        receiver: u32,
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let ty = self.checked_type(receiver)?;
        let (symbol, answer) = if has_standard_identity(ty, super::classifier_shapes::is_pair) {
            match name {
                "first" => ("kt_pair_first", any()),
                "second" => ("kt_pair_second", any()),
                _ => return None,
            }
        } else if has_standard_identity(ty, super::classifier_shapes::is_indexed_value) {
            match name {
                "index" => ("kt_indexed_value_index", Ty::Int),
                "value" => ("kt_indexed_value_value", any()),
                _ => return None,
            }
        } else if is_list(self.file, ty)
            || is_collection(self.file, ty)
            || super::maps::is_set(self.file, ty)
        {
            // `kt_collection_size` reads a runtime collection's own storage and asks any other
            // object for the `size` getter its class publishes on the descriptor, whichever unit
            // laid that class out.
            match name {
                "getSize" | "size" => ("kt_collection_size", Ty::Int),
                _ => return None,
            }
        } else {
            return None;
        };
        Some(self.list_call(symbol, &[any()], answer, receiver, &[], ret))
    }

    /// The same, told the member's REALIZED parameter list — see [`list_symbol`] for what it
    /// decides and why the semantic one cannot.
    pub(super) fn list_member_declared(
        &mut self,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        receiver: u32,
        args: &[u32],
        ret: Ty,
        physical: &[Ty],
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let ty = self.checked_type(receiver)?;
        // Iteration first: a `List` is iterated through the same dispatch an `Iterable` is, so the
        // one member both spellings share is answered in one place.
        if has_standard_identity(ty, super::classifier_shapes::is_pair) {
            let (symbol, carried, answer) = pair_symbol(signature)?;
            return Some(self.list_call(symbol, &carried, answer, receiver, args, ret));
        }
        if has_standard_identity(ty, super::classifier_shapes::is_indexed_value) {
            let (symbol, carried, answer) = indexed_value_symbol(signature)?;
            return Some(self.list_call(symbol, &carried, answer, receiver, args, ret));
        }
        // A LIST's OWN members — indexed access, size, removal — are about the runtime's list
        // REPRESENTATION rather than about walking. A call through an interface member reaches
        // here only when it has no interface stub to dispatch a program's object through (see
        // [`BodyLowering::collection_interface_member`]).
        let (symbol, carried, answer) =
            collection_runtime_member(self.file, ty, signature, physical)?;
        Some(self.list_call(symbol, &carried, answer, receiver, args, ret))
    }

    /// An iteration-protocol member the runtime answers through the receiver descriptor.
    ///
    /// The walk reaches an object's elements through `iterator`, `hasNext` and `next`, which the
    /// runtime can ask of an object of the PROGRAM too: a walkable class carries a thunk for each
    /// of its own in its descriptor (`objects::WalkMembers`). Algorithms implemented by stdlib
    /// bodies never reach this backend path.
    ///
    /// `Map` and `Map.Entry` declare none of the three, so a class of this file behind one of
    /// those is still beyond a walk's reach; see
    /// [`FileLowering::implements_unwalkable_collection_of`].
    pub(super) fn iteration_member(
        &mut self,
        site: u32,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        receiver: u32,
        args: &[u32],
        ret: Ty,
        stub: Option<(Vec<u8>, &[Ty])>,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let ty = self.checked_type(receiver)?;
        // With a class of this file the runtime cannot walk behind the type, the object says who
        // answers: the runtime for one it made, the member's interface stub for any other.
        let stub = match self.file.implements_unwalkable_collection_of(ty) {
            true => Some(stub.filter(|_| args.is_empty())?),
            false => None,
        };
        // A receiver typed by a runtime-known collection type, or by a CLASS OF THIS FILE whose
        // own members answer for one — the runtime walks either. The two are the same walk, and a
        // program that wrote `xs.withIndex()` over a collection of its own is entitled to the same
        // answer.
        let shape = self
            .file
            .iteration_shape_of(ty)
            .or_else(|| self.file.walkable_shape(ty))?;
        let declaration_shape = signature
            .owner
            .semantic_classifier()
            .and_then(|owner| self.file.iteration_shape_of(Ty::obj_name(owner)))
            .or_else(|| {
                signature
                    .receiver
                    .and_then(|receiver| self.file.iteration_shape_of(receiver))
            });
        let result_shape = self.file.iteration_shape_of(signature.ret);
        let (symbol, carried, answer) = super::super::super::intrinsics::iteration_runtime_member(
            shape,
            declaration_shape,
            result_shape,
            signature,
        )?;
        if carried.len() != args.len() + 1 {
            return None;
        }
        if let Some((identity, params)) = stub {
            let runtime = RuntimeEntry {
                symbol,
                carried: &carried,
                answer,
            };
            self.frame.iterator_site = self.keeps_loop_iterator_in_frame(site);
            let produced = self.member_by_stub(identity, params, signature, runtime, receiver, ret);
            self.frame.iterator_site = false;
            return Some(produced);
        }
        if symbol == "kt_iterable_iterator"
            && args.is_empty()
            && self.keeps_loop_iterator_in_frame(site)
        {
            return Some(self.frame_loop_iterator(receiver, answer, ret));
        }
        Some(self.list_call(symbol, &carried, answer, receiver, args, ret))
    }

    /// Whether the iterator the `iterator()` call at `site` makes never leaves its function, in a frame whose locals stay
    /// in the machine stack: a suspend function's locals live in its continuation across a
    /// suspension, and a pointer into the frame would not survive one.
    pub(super) fn keeps_loop_iterator_in_frame(&self, site: u32) -> bool {
        self.frame.iterators.contains(&site)
            && matches!(self.scope, krusty::ir::IrEnclosure::Function(function)
                if !self.file.ir.suspend_funs.contains(&function))
    }

    /// The iterator of a `for` loop over `receiver`, built in 32 bytes of this frame when the
    /// runtime's own list answers (see `kt_iterable_iterator_in_frame`). The loop's `hasNext()` and
    /// `next()` are the only readers of the local that holds it, so it never outlives the frame.
    fn frame_loop_iterator(
        &mut self,
        receiver: u32,
        answer: Ty,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let iterable = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        self.frame_iterator_of(iterable, answer, ret)
    }

    /// The iterator over the evaluated `iterable`, built in 32 bytes of this frame; the shared end of
    /// the direct path above and of the runtime arm of an interface call (`runtime_entry_call`).
    pub(super) fn frame_iterator_of(
        &mut self,
        iterable: Value,
        answer: Ty,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let slot = self
            .builder
            .create_sized_stack_slot(super::StackSlotData::new(
                super::StackSlotKind::ExplicitSlot,
                32,
                3,
            ));
        let frame = self.builder.ins().stack_addr(super::types::I64, slot, 0);
        let any = || Ty::obj("kotlin/Any");
        let Some(value) = self.runtime_call(
            "kt_iterable_iterator_in_frame",
            &[any(), any()],
            any(),
            &[frame, iterable],
        )?
        else {
            return Ok(None);
        };
        if self.terminated {
            return Ok(Some(value));
        }
        self.convert(value, Some(answer), ret)
    }

    /// A complete stdlib collection declaration whose body the active provider cannot publish.
    /// Signature matching lives at the Native intrinsic boundary; this method only validates the
    /// actual receiver representation and evaluates the already-selected operands.
    pub(super) fn collection_algorithm_member(
        &mut self,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        use super::super::super::intrinsics::CollectionAlgorithm;

        let operation = super::super::super::intrinsics::collection_algorithm(signature)?;
        let receiver_ty = self.checked_type(receiver)?;
        let shape = self
            .file
            .iteration_shape_of(receiver_ty)
            .or_else(|| self.file.walkable_shape(receiver_ty))?;
        if matches!(
            shape,
            super::super::super::intrinsics::CollectionShape::MapEntry
        ) {
            return None;
        }
        let (symbol, carried, answer, operands): (&str, Vec<Ty>, Ty, &[u32]) = match operation {
            CollectionAlgorithm::Map if args.len() == 1 => {
                ("kt_iterable_map", vec![any(), any()], any(), args)
            }
            CollectionAlgorithm::ForEach if args.len() == 1 => {
                ("kt_iterable_for_each", vec![any(), any()], Ty::Unit, args)
            }
            CollectionAlgorithm::WithIndex if args.is_empty() => {
                ("kt_iterable_with_index", vec![any()], any(), args)
            }
            CollectionAlgorithm::JoinToStringDefaults
                if args.is_empty() || self.is_defaulted_join(args) =>
            {
                ("kt_iterable_join_to_string", vec![any()], Ty::String, &[])
            }
            CollectionAlgorithm::Any if args.len() == 1 => {
                ("kt_iterable_any", vec![any(), any()], Ty::Boolean, args)
            }
            CollectionAlgorithm::All if args.len() == 1 => {
                ("kt_iterable_all", vec![any(), any()], Ty::Boolean, args)
            }
            CollectionAlgorithm::None if args.len() == 1 => {
                ("kt_iterable_none", vec![any(), any()], Ty::Boolean, args)
            }
            CollectionAlgorithm::IsNotEmpty if args.is_empty() => {
                ("kt_iterable_is_not_empty", vec![any()], Ty::Boolean, args)
            }
            CollectionAlgorithm::IsEmpty if args.is_empty() => {
                ("kt_iterable_is_empty", vec![any()], Ty::Boolean, args)
            }
            CollectionAlgorithm::Count if args.is_empty() => {
                ("kt_iterable_count", vec![any()], Ty::Int, args)
            }
            CollectionAlgorithm::CountMatching if args.len() == 1 => (
                "kt_iterable_count_matching",
                vec![any(), any()],
                Ty::Int,
                args,
            ),
            CollectionAlgorithm::Filter if args.len() == 1 => {
                ("kt_iterable_filter", vec![any(), any()], any(), args)
            }
            CollectionAlgorithm::FilterNot if args.len() == 1 => {
                ("kt_iterable_filter_not", vec![any(), any()], any(), args)
            }
            CollectionAlgorithm::First if args.is_empty() => {
                ("kt_iterable_first", vec![any()], any(), args)
            }
            CollectionAlgorithm::FirstMatching if args.len() == 1 => (
                "kt_iterable_first_matching",
                vec![any(), any()],
                any(),
                args,
            ),
            CollectionAlgorithm::FirstOrNull if args.len() == 1 => {
                ("kt_iterable_first_or_null", vec![any(), any()], any(), args)
            }
            CollectionAlgorithm::Last if args.is_empty() => {
                ("kt_iterable_last", vec![any()], any(), args)
            }
            CollectionAlgorithm::LastMatching if args.len() == 1 => {
                ("kt_iterable_last_matching", vec![any(), any()], any(), args)
            }
            CollectionAlgorithm::Fold if args.len() == 2 => {
                ("kt_iterable_fold", vec![any(), any(), any()], any(), args)
            }
            CollectionAlgorithm::ForEachIndexed if args.len() == 1 => (
                "kt_iterable_for_each_indexed",
                vec![any(), any()],
                Ty::Unit,
                args,
            ),
            CollectionAlgorithm::ToList if args.is_empty() => {
                ("kt_iterable_to_list", vec![any()], any(), args)
            }
            CollectionAlgorithm::Reversed if args.is_empty() => {
                ("kt_iterable_reversed", vec![any()], any(), args)
            }
            CollectionAlgorithm::IndexOf if args.len() == 1 => {
                ("kt_iterable_index_of", vec![any(), any()], Ty::Int, args)
            }
            CollectionAlgorithm::Contains if args.len() == 1 => (
                "kt_iterable_contains",
                vec![any(), any()],
                Ty::Boolean,
                args,
            ),
            CollectionAlgorithm::SumOfInt if args.len() == 1 => {
                ("kt_iterable_sum_of_int", vec![any(), any()], Ty::Int, args)
            }
            CollectionAlgorithm::SumOfLong if args.len() == 1 => (
                "kt_iterable_sum_of_long",
                vec![any(), any()],
                Ty::Long,
                args,
            ),
            CollectionAlgorithm::SumOfDouble if args.len() == 1 => (
                "kt_iterable_sum_of_double",
                vec![any(), any()],
                Ty::Double,
                args,
            ),
            CollectionAlgorithm::PlusElement if args.len() == 1 => {
                ("kt_iterable_plus_element", vec![any(), any()], any(), args)
            }
            CollectionAlgorithm::PlusAll if args.len() == 1 => {
                ("kt_iterable_plus_all", vec![any(), any()], any(), args)
            }
            CollectionAlgorithm::AsSequence if args.is_empty() => {
                ("kt_sequence_of", vec![any()], any(), args)
            }
            CollectionAlgorithm::ToTypedArray if args.is_empty() => {
                ("kt_iterable_to_typed_array", vec![any()], any(), args)
            }
            _ => return None,
        };
        Some(self.list_call(symbol, &carried, answer, receiver, operands, ret))
    }

    /// The runtime entry point that answers one exact selected iteration declaration on a receiver
    /// of type `receiver`: the runtime's own iteration protocol, which reaches a program class's
    /// slots as well as the objects it makes. `None` for a member the protocol does not carry.
    pub(super) fn iteration_protocol_member(
        &self,
        receiver: Ty,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
    ) -> Option<(&'static str, Vec<Ty>, Ty)> {
        let declaration_shape = signature
            .owner
            .semantic_classifier()
            .and_then(|owner| self.file.iteration_shape_of(Ty::obj_name(owner)))
            .or_else(|| {
                signature
                    .receiver
                    .and_then(|receiver| self.file.iteration_shape_of(receiver))
            });
        let result_shape = self.file.iteration_shape_of(signature.ret);
        self.file.iteration_shape_of(receiver).and_then(|shape| {
            super::super::super::intrinsics::iteration_runtime_member(
                shape,
                declaration_shape,
                result_shape,
                signature,
            )
        })
    }

    /// The runtime entry point that answers one exact declaration on a receiver of type `ty`, which
    /// is `internal`: the iteration table keyed on the receiver representation and the complete
    /// declaration signature, then the scalar, map and `Comparable` tables.
    pub(super) fn runtime_member_entry(
        &self,
        internal: krusty::types::TypeName,
        ty: Ty,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
    ) -> Option<(&'static str, Vec<Ty>, Ty)> {
        let (name, params) = (signature.name, signature.params);
        // Which runtime entry point would have answered this. Three tables reach a member of a
        // runtime-known type: the ITERATION one, keyed on the receiver representation and complete
        // declaration signature; the SCALAR one, keyed on the owner AND the parameter types, because that is
        // what tells `s[i]` from a member of the same name over something else; and the map one.
        let owner = super::super::super::intrinsics::DeclarationOwner::callable(internal, None);
        let (symbol, carried, answer) = self
            .iteration_protocol_member(ty, signature)
            .or_else(|| super::super::super::intrinsics::scalar_member(owner, name, params))
            .or_else(|| super::maps::runtime_symbol(self.file, internal, signature))
            // `Comparable.compareTo` is answered from the DESCRIPTOR rather than from a table
            // keyed on a shape, so it is named here rather than found: one member, one entry
            // point, both operands references and the answer an `Int`.
            .or_else(|| {
                super::super::super::intrinsics::is_comparable_compare_to(signature)
                    .then(|| ("kt_compare_any", vec![any(), any()], Ty::Int))
            })?;
        Some((symbol, carried, answer))
    }

    /// A ZERO-ARGUMENT collection member asked of a type this file implements ITSELF.
    ///
    /// The runtime answers such a member for the objects IT makes, and a class of this file's is
    /// not one of them — which is why the caller declines. But the file knows every class of its
    /// own that could stand behind that static type, so the choice can be made here: test the
    /// receiver against each, dispatch on that implementor's own slot when it matches, and fall
    /// through to the runtime entry point otherwise.
    ///
    /// Zero arguments on purpose. An argument would have to cross at the DECLARATION's carriers in
    /// one arm and at the runtime entry point's in the other, and reconciling those is more than
    /// the receiver test this is. `iterator`, `hasNext` and `next` take none, which is every member
    /// in this group.
    ///
    /// `None` when the member takes arguments, when the runtime has no entry point for it, or when
    /// any implementor does not supply it — a partial chain would fall through to the runtime for
    /// an object the runtime cannot answer for.
    pub(super) fn implemented_member(
        &mut self,
        internal: krusty::types::TypeName,
        target: krusty::fir::ExternalCallableId,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        operands: MemberOperands<'_>,
        stub: Option<(Vec<u8>, &[Ty])>,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let MemberOperands {
            receiver,
            args,
            ret,
        } = operands;
        let name = signature.name;
        // A member Kotlin gives a SPECIAL BRIDGE is not this dispatch's to make, except the `Map` reads
        // the runtime's own thunks guard (`KType.map_members`): a call through the
        // wide type answers the member's default rather than reaching the override when the
        // argument cannot be what the declaration accepts, and there is no bridge here to put in
        // front of an implementor's arm. Every one of them takes an argument, so the nullary
        // members are untouched.
        if classifier_shapes::mapped_collection(self.file.classifiers, internal).is_some_and(
            |collection| {
                collection.has_special_bridge(name)
                    && !super::super::super::intrinsics::map_thunk_guards_bridge(collection, name)
            },
        ) {
            return None;
        }
        let ty = self.checked_type(receiver)?;
        let (symbol, carried, answer) = self.runtime_member_entry(internal, ty, signature)?;
        if carried.len() != args.len() + 1 {
            return None;
        }
        let declared = self.file.implementors_of(internal);
        // A `Map` read the runtime's thunks guard goes to the runtime entry point alone: an arm of
        // this dispatch would hand the override an argument its bridge has not checked, and the
        // thunk of `KType.map_members` is where the guard lives for a program class, whichever
        // unit declares it. Each implementor of this file must reach such a table, its own or the
        // one of a superclass.
        let guarded = classifier_shapes::mapped_collection(self.file.classifiers, internal)
            .is_some_and(|collection| {
                super::super::super::intrinsics::map_thunk_guards_bridge(collection, name)
            });
        if guarded {
            if !declared
                .iter()
                .all(|&class| self.file.reaches_map_members(class))
            {
                return None;
            }
            let runtime = RuntimeEntry {
                symbol,
                carried: &carried,
                answer,
            };
            return Some(self.member_by_implementor(&[], runtime, receiver, args, ret));
        }
        let implementors: Vec<ImplementorArm> = declared
            .iter()
            .filter_map(|&class| self.external_override_slot(class, target, signature.params))
            .collect();
        if implementors.len() != declared.len() {
            return None;
        }
        // With no class of the program left to tell apart, the runtime's order answers alone. A
        // `Comparable` another unit of the program declares is not among this file's implementors,
        // so the table dispatch stays.
        if implementors.is_empty()
            && !(super::super::super::intrinsics::is_comparable_compare_to(signature)
                && !self.file.declares_its_own_comparable)
        {
            return None;
        }
        let runtime = RuntimeEntry {
            symbol,
            carried: &carried,
            answer,
        };
        // The member's interface stub reaches every implementation record, this file's classes
        // included, so the call costs the same however many classes implement the interface: the
        // runtime's own objects answer through its entry point and any other through the stub.
        if let Some((identity, params)) = stub {
            if args.is_empty()
                && !super::super::super::intrinsics::is_comparable_compare_to(signature)
            {
                return Some(
                    self.member_by_stub(identity, params, signature, runtime, receiver, ret),
                );
            }
        }
        Some(self.member_by_implementor(&implementors, runtime, receiver, args, ret))
    }

    /// A member with no operands on an object any unit may have made: see
    /// [`BodyLowering::collection_interface_call`].
    fn member_by_stub(
        &mut self,
        identity: Vec<u8>,
        params: &[Ty],
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        runtime: RuntimeEntry<'_>,
        receiver: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let (number, declared) = self.interface_stub_number(identity, &signature, params)?;
        let object = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        self.collection_interface_call(
            "kt_has_no_interface_table",
            runtime,
            super::implementor_dispatch::InterfaceStub {
                number,
                params: &declared,
                ret: signature.ret,
            },
            object,
            &[],
            ret,
        )
    }

    /// One of those, with the runtime entry point as the last arm.
    fn member_by_implementor(
        &mut self,
        implementors: &[ImplementorArm],
        runtime: RuntimeEntry<'_>,
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let RuntimeEntry {
            symbol,
            carried,
            answer,
        } = runtime;
        let object = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        // Each operand is evaluated ONCE here, at whatever type it already has; every arm converts
        // from that to the one it wants. Evaluating per arm would run a side effect twice.
        let mut operands = Vec::with_capacity(args.len());
        for argument in args {
            let Some(operand) = self.handed_over(*argument)? else {
                return Ok(None);
            };
            operands.push(operand);
        }
        let runtime_params: Vec<Ty> = carried.to_vec();
        let runtime_operands = operands.clone();
        let produced = self.dispatch_by_implementor_with(
            implementors,
            object,
            &operands,
            answer,
            false,
            move |body, object| {
                let mut values = Vec::with_capacity(runtime_operands.len() + 1);
                values.push(object);
                for ((value, source), target) in
                    runtime_operands.iter().zip(runtime_params.iter().skip(1))
                {
                    let Some(converted) = body.convert(*value, *source, *target)? else {
                        return Ok(None);
                    };
                    values.push(converted);
                }
                body.runtime_call(symbol, &runtime_params, answer, &values)
            },
        )?;
        let Some(produced) = produced else {
            return Ok(None);
        };
        self.convert(produced, Some(answer), ret)
    }

    /// Whether every operand of `joinToString` is the declaration's own default value.
    fn is_defaulted_join(&self, args: &[u32]) -> bool {
        let [separator, prefix, postfix, limit, truncated, transform] = args else {
            return false;
        };
        let string = |id: &u32, expected: &str| {
            matches!(
                self.file.ir.expr(*id),
                IrExpr::Const(IrConst::String(value)) if value.as_str() == Some(expected)
            )
        };
        string(separator, ", ")
            && string(prefix, "")
            && string(postfix, "")
            && matches!(self.file.ir.expr(*limit), IrExpr::Const(IrConst::Int(-1)))
            && string(truncated, "...")
            && matches!(self.file.ir.expr(*transform), IrExpr::Const(IrConst::Null))
    }

    fn list_call(
        &mut self,
        symbol: &str,
        carried: &[Ty],
        answer: Ty,
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let physical: Vec<Option<Ty>> = args
            .iter()
            .map(|argument| self.handed_over_type(*argument))
            .collect();
        let scalar = scalar_entry(symbol, carried, answer, &physical, ret);
        let (symbol, carried, answer) = match &scalar {
            Some((entry, entry_carried, entry_answer)) => {
                (*entry, entry_carried.as_slice(), *entry_answer)
            }
            None => (symbol, carried, answer),
        };
        let mut operands = vec![self.reference(receiver)?];
        for (argument, ty) in args.iter().zip(&carried[1..]) {
            let Some(value) = self.coerce(*argument, *ty)? else {
                return Err(declined!("a `Unit` operand of `{symbol}`"));
            };
            operands.push(value);
        }
        if self.terminated {
            return Ok(None);
        }
        let Some(value) = self.runtime_call(symbol, carried, answer, &operands)? else {
            return Ok(None);
        };
        if self.terminated {
            return Ok(Some(value));
        }
        self.convert(value, Some(answer), ret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> krusty::kotlin_version::ReferenceProfile {
        krusty::kotlin_version::ReferenceProfile::default()
    }

    fn signature<'a>(
        owner: &str,
        name: &'a str,
        params: &'a [Ty],
        ret: Ty,
    ) -> crate::intrinsics::FunctionSignature<'a> {
        crate::intrinsics::FunctionSignature::new(
            crate::intrinsics::DeclarationOwner::callable(krusty::types::type_name(owner), None),
            name,
            params,
            ret,
        )
    }

    use classifier_shapes::{CollectionDeclaration, StandardCollectionImplementation};
    use krusty::types::MappedCollection;

    fn face(kind: CollectionKind, mutable: bool) -> CollectionDeclaration {
        CollectionDeclaration::Interface(MappedCollection { kind, mutable })
    }

    #[test]
    fn list_runtime_members_require_complete_signatures() {
        let element = Ty::ty_param("E", any());
        let list = face(CollectionKind::List, false);
        assert!(list_symbol(
            profile(),
            list,
            signature("kotlin/collections/List", "get", &[Ty::Int], element),
            &[Ty::Int],
        )
        .is_some());
        assert!(list_symbol(
            profile(),
            list,
            signature("kotlin/collections/List", "get", &[Ty::String], element),
            &[Ty::String],
        )
        .is_none());
        assert!(list_symbol(
            profile(),
            list,
            signature(
                "kotlin/collections/List",
                "contains",
                &[Ty::Int],
                Ty::Boolean
            ),
            &[any()],
        )
        .is_none());
        assert!(list_symbol(
            profile(),
            face(CollectionKind::Set, false),
            signature("kotlin/collections/List", "get", &[Ty::Int], element),
            &[Ty::Int],
        )
        .is_none());
    }

    /// A query is declared on the read-only face and a mutation on the mutable one; `ArrayList`
    /// declares both itself. The face is part of the selected declaration, so a member of the
    /// other face with the same shape is not this table's.
    #[test]
    fn list_and_collection_members_match_their_declaration_face() {
        let element = Ty::ty_param("E", any());
        let size = signature("kotlin/collections/List", "size", &[], Ty::Int);
        let clear = signature("kotlin/collections/MutableList", "clear", &[], Ty::Unit);
        let add_params = [element];
        let add = signature(
            "kotlin/collections/MutableList",
            "add",
            &add_params,
            Ty::Boolean,
        );
        let array_list =
            CollectionDeclaration::Implementation(StandardCollectionImplementation::List);

        assert!(list_symbol(profile(), face(CollectionKind::List, false), size, &[]).is_some());
        assert!(list_symbol(profile(), face(CollectionKind::List, true), size, &[]).is_none());
        assert!(list_symbol(profile(), face(CollectionKind::List, true), clear, &[]).is_some());
        assert!(list_symbol(profile(), face(CollectionKind::List, false), clear, &[]).is_none());
        assert!(list_symbol(profile(), face(CollectionKind::List, false), add, &[any()]).is_none());
        assert!(list_symbol(profile(), array_list, size, &[]).is_some());
        assert!(list_symbol(profile(), array_list, clear, &[]).is_some());

        let collection = face(CollectionKind::Collection, false);
        let mutable_collection = face(CollectionKind::Collection, true);
        assert!(collection_symbol(profile(), collection, size).is_some());
        assert!(collection_symbol(profile(), mutable_collection, size).is_none());
        assert!(collection_symbol(profile(), mutable_collection, clear).is_some());
        assert!(collection_symbol(profile(), collection, clear).is_none());
        assert!(collection_symbol(profile(), collection, add).is_none());
        // `Collection` is the only declaration a `Collection`-typed receiver can select.
        assert!(collection_symbol(profile(), face(CollectionKind::List, false), size).is_none());
        assert!(collection_symbol(profile(), array_list, size).is_none());
    }

    /// `listIterator` is a query of a list, and the steps back are `ListIterator`'s own: an
    /// `Iterator` declares no `previous`, and a step with another shape is not this table's.
    #[test]
    fn list_iterator_members_match_their_declaration() {
        let element = Ty::ty_param("E", any());
        let iterator = Ty::obj_args("kotlin/collections/ListIterator", &[element]);
        let list = face(CollectionKind::List, false);
        let at_params = [Ty::Int];
        let at = signature(
            "kotlin/collections/List",
            "listIterator",
            &at_params,
            iterator,
        );
        let first = signature("kotlin/collections/List", "listIterator", &[], iterator);
        let by_text_params = [Ty::String];
        let by_text = signature(
            "kotlin/collections/List",
            "listIterator",
            &by_text_params,
            iterator,
        );
        assert!(list_symbol(profile(), list, first, &[]).is_some());
        assert!(list_symbol(profile(), list, at, &[Ty::Int]).is_some());
        assert!(list_symbol(profile(), list, by_text, &[Ty::String]).is_none());
        assert!(list_symbol(profile(), face(CollectionKind::Set, false), at, &[Ty::Int]).is_none());

        let steps = face(CollectionKind::ListIterator, false);
        let previous = signature("kotlin/collections/ListIterator", "previous", &[], element);
        let next_index = signature("kotlin/collections/ListIterator", "nextIndex", &[], Ty::Int);
        let long_index = signature(
            "kotlin/collections/ListIterator",
            "nextIndex",
            &[],
            Ty::Long,
        );
        assert!(list_iterator_symbol(steps, previous).is_some());
        assert!(list_iterator_symbol(steps, next_index).is_some());
        assert!(list_iterator_symbol(steps, long_index).is_none());
        assert!(list_iterator_symbol(face(CollectionKind::Iterator, false), previous).is_none());

        // `set` is the mutable face's: the read-only `ListIterator` declares none.
        let set_params = [element];
        let set = signature(
            "kotlin/collections/MutableListIterator",
            "set",
            &set_params,
            Ty::Unit,
        );
        assert!(list_iterator_symbol(face(CollectionKind::ListIterator, true), set).is_some());
        assert!(list_iterator_symbol(steps, set).is_none());

        let remove = signature(
            "kotlin/collections/MutableIterator",
            "remove",
            &[],
            Ty::Unit,
        );
        assert!(list_iterator_symbol(face(CollectionKind::Iterator, true), remove).is_some());
        assert!(list_iterator_symbol(face(CollectionKind::Iterator, false), remove).is_none());
    }

    #[test]
    fn pair_runtime_members_reject_same_name_wrong_signatures() {
        let element = Ty::ty_param("A", any());
        assert!(pair_symbol(signature("kotlin/Pair", "component1", &[], element)).is_some());
        assert!(pair_symbol(signature("sample/Pair", "component1", &[], element,)).is_none());
        assert!(
            pair_symbol(signature("kotlin/Pair", "component1", &[Ty::Int], element,)).is_none()
        );
    }
}
