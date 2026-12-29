//! What a library says about a class private to its file: the classes it declares as supertypes
//! and the provenance of its name.

use super::*;

/// The direct supertypes a library declares for its non-public class `name`, read from the class
/// the library serializes at the file-local signature `name` identifies. `None` when no library
/// serializes such a class; an error when one does and its hierarchy is not one the lowering
/// admits, so a class that fails authentication is never read as an unrelated one.
pub(crate) fn declared_supertypes(
    bodies: &KlibDeclarationBodies,
    name: TypeName,
) -> Result<Option<Vec<TypeName>>, KlibBodyDeclineReason> {
    for module in bodies.module_names() {
        let Some((arena, class)) = bodies.module_local_class_where(module, |signature| {
            classifier_name(module, signature) == Some(name)
        }) else {
            continue;
        };
        let resolve = |signature: &KlibIrSignature| classifier(bodies, module, signature);
        let outer = if crate::metadata::semantic::class_is_inner(class.base.flags) {
            Some(arena.enclosing_class(class).ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "an inner class is not a member of a class".to_string(),
                )
            })?)
        } else {
            None
        };
        let formals = class_formals(arena, bodies, module, class, outer, &resolve)?;
        let headers =
            authenticate_supertypes(bodies, module, arena, class, &formals.types, &resolve)?;
        return Ok(Some(
            headers
                .supertypes
                .iter()
                .filter_map(|ty| ty.non_null().obj_internal())
                .collect(),
        ));
    }
    Ok(None)
}

/// The naming provenance of the class `key` names when it is a class private to its file:
/// rooted in that file's package, owned by the classes it is nested in, if any, with no ordinal.
pub(super) fn file_private_naming(
    bodies: &KlibDeclarationBodies,
    key: &LocalIdentity,
) -> Option<crate::ir::IrLocalClassNameProvenance> {
    let (package, enclosing, class) =
        bodies.module_file_private_class(&key.module, &key.signature)?;
    let package = package.iter().fold(TypeName::ROOT, |parent, segment| {
        crate::types::type_name_child(parent, segment)
    });
    // A nested class is named inside its outer class's name, as the source declares it.
    let lexical_owner = enclosing.split_first().map(|(first, nested)| {
        crate::ir::IrLocalClassOwner::External(nested.iter().fold(
            crate::types::type_name_child(package, first),
            |parent, segment| crate::types::type_name_nested_child(parent, segment),
        ))
    });
    Some(crate::ir::IrLocalClassNameProvenance {
        source: crate::ir::IrLocalClassNameRoot::Dependency { package },
        lexical_owner,
        segments: Box::new([class.name.clone()]),
        ordinal: None,
        parents: Box::new([]),
    })
}
