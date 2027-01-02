//! Kotlin collection classifiers for types read from JVM signatures.
//!
//! A JVM signature spells every collection by its Java interface (`java/util/List`) and every
//! primitive type argument by its wrapper (`java/lang/Integer`), erasing the read-only/mutable split.
//! These restore the Kotlin classifiers the front end resolves against.

use crate::jvm::classpath::kotlin_name_to_ty;
use crate::jvm::jvm_class_map;
use crate::types::{Ty, TyKind, TyList, TypeName, TypeNameList};

/// Publish mapped Kotlin supertypes and remove physical JDK collection edges from ordinary classes.
///
/// A JVM mapped builtin and its Kotlin declaration are one source-level classifier face. Concrete
/// classes and ordinary Java interfaces that extend collection interfaces are mutable; a collection
/// interface face itself is not, because `java/util/List` also realizes read-only `List`. Physical
/// JDK interfaces are removed after adding their Kotlin faces: kotlinc maps every inherited one, so
/// `StringBuilder` has the members of `kotlin.CharSequence`, not `java.lang.CharSequence.isEmpty()`.
pub(super) fn publish_mapped_supertypes(
    libraries: &super::JvmLibraries,
    internal_name: TypeName,
    is_interface: bool,
    mut supertypes: TypeNameList,
    mut mapped: Vec<TypeName>,
) -> TypeNameList {
    let is_collection_face = jvm_class_map::is_mapped_collection_face(internal_name);
    if !is_interface || !is_collection_face {
        for name in std::iter::once(internal_name)
            .chain(supertypes.iter_ids())
            .filter_map(jvm_class_map::jvm_collection_to_kotlin_mutable_type_name)
        {
            if !mapped.contains(&name) {
                mapped.push(name);
            }
        }
    }
    for name in mapped {
        let duplicate_class_face = libraries.cp.builtin_is_interface_name(name) == Some(false)
            && supertypes
                .iter_ids()
                .any(|existing| jvm_class_map::type_names_map_to_same_jvm_internal(existing, name));
        if !supertypes.contains_name(name) && !duplicate_class_face {
            supertypes.push_name(name);
        }
    }
    if is_collection_face {
        return supertypes;
    }
    let mut kotlin_faces = TypeNameList::new();
    for supertype in supertypes.iter_ids().filter(|&supertype| {
        let replaced = jvm_class_map::jvm_to_kotlin_builtin_metadata_name(supertype)
            .is_some_and(|face| face != supertype && supertypes.contains_name(face));
        !replaced && jvm_class_map::jvm_collection_to_kotlin_type_name(supertype).is_none()
    }) {
        kotlin_faces.push_name(supertype);
    }
    kotlin_faces
}

/// Overlay the `@Metadata`-declared collection classifiers onto a JVM-signature-derived type, level
/// by level. The signature erases read-only vs mutable (`List`/`MutableList` both spell
/// `java/util/List`) at EVERY nesting depth; the metadata type preserves it. At each level the
/// metadata classifier replaces the signature's name ONLY when the shared builtin-erasure table says
/// it is a Kotlin collection sibling mapping to the same JVM internal — guaranteeing the same
/// collection family and arity —
/// and the walk descends into type arguments only when the two classifiers agree (sibling or
/// identical) with matching arity, so a divergent classifier (stale metadata) never forms an
/// arity-mismatched or misaligned type. The base keeps its structure, primitives, and nullability;
/// only names are taken from metadata.
pub(super) fn overlay_metadata_collection_names(base: Ty, meta: Ty) -> Ty {
    // Nullability lives on the base (the resolution pipeline applies it separately); look through a
    // metadata `T?` to its classifier.
    let meta = meta.non_null();
    let (TyKind::Obj(base_name, base_args), TyKind::Obj(meta_name, meta_args)) =
        (base.kind(), meta.kind())
    else {
        return base;
    };
    let sibling = jvm_class_map::is_kotlin_collection_type_name(meta_name)
        && jvm_class_map::type_names_map_to_same_jvm_internal(meta_name, base_name);
    if !sibling && base_name != meta_name {
        return base;
    }
    let name = if sibling { meta_name } else { base_name };
    if !base_args.is_empty() && base_args.len() == meta_args.len() {
        let merged: Vec<Ty> = base_args
            .iter()
            .zip(meta_args.iter())
            .map(|(&base_arg, &meta_arg)| overlay_metadata_collection_names(base_arg, meta_arg))
            .collect();
        Ty::obj_args_name(name, &merged)
    } else {
        // No arguments to align (a raw erased base) or an arity mismatch: the outer classifier is
        // still sound to take, the arguments stay the base's own.
        Ty::obj_args_name(name, base_args.as_slice())
    }
}

/// Recursively rewrite each JVM collection interface in `ty` (`java/util/List<T>` → its Kotlin
/// `kotlin/collections/List<T>`), leaving every other type and the type arguments' own structure intact.
pub(super) fn canonicalize_jvm_collections(ty: Ty) -> Ty {
    match ty.kind() {
        // A boxed primitive wrapper (`java/lang/Integer`) — always a type ARGUMENT here (a top-level
        // return is a collection with args, or handled by the suspend bare-class path). Its Kotlin type is
        // the PRIMITIVE (`kotlin/Int` → `Ty::Int`), not a boxed `Obj("kotlin/Int")`: a signature spells a
        // generic argument's primitive in its boxed JVM form (`List<Integer>`), but `List<Int>`'s element
        // is `Int`, so `for (x in xs) { s += x }` / `xs.sum()` resolve and the element unboxes rather than
        // comparing `Int` against a boxed reference.
        TyKind::Obj(name, TyList::EMPTY) => {
            match jvm_class_map::wrapper_to_kotlin_prim_name(name) {
                Some(prim) => kotlin_name_to_ty(prim),
                None => Ty::obj_name(
                    jvm_class_map::jvm_collection_to_kotlin_type_name(name).unwrap_or(name),
                ),
            }
        }
        TyKind::Obj(name, args) => {
            // Canonicalize a JVM collection to its Kotlin form (`java/util/List` →
            // `kotlin/collections/List`), so a member/`for`/extension keyed on the Kotlin collection
            // resolves on the recovered type.
            let kname = jvm_class_map::jvm_collection_to_kotlin_type_name(name).unwrap_or(name);
            let cargs: Vec<Ty> = args
                .iter()
                .map(|a| canonicalize_jvm_collections(*a))
                .collect();
            Ty::obj_args_name(kname, &cargs)
        }
        TyKind::Fun(sig) => {
            let params = sig
                .params
                .iter()
                .map(|param| canonicalize_jvm_collections(*param))
                .collect();
            let ret = canonicalize_jvm_collections(sig.ret);
            sig.with_components(params, ret)
        }
        TyKind::Nullable(inner) => Ty::nullable(canonicalize_jvm_collections(inner)),
        _ => ty,
    }
}
