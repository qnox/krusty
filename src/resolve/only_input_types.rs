//! Which written type parameters of a callable carry `@kotlin.internal.OnlyInputTypes`.
//!
//! The annotation spelling is bound once, in the declaration's own signature scope, to its
//! qualified identity; the flag is that identity's comparison, never a spelling check.

use crate::fir::{DeclarationStub, HeaderDeclarationKind, SignatureScope};
use crate::types::TypeName;

/// The flag of each name in `declared_names`, in order. `bind` binds an annotation spelling in a
/// declaration's signature scope to its qualified identity.
pub(super) fn type_parameter_flags(
    files: &[crate::ast::File],
    stub: &DeclarationStub,
    kind: &HeaderDeclarationKind,
    declaration_start: u32,
    declared_names: &[String],
    bind: &dyn Fn(SignatureScope, &str) -> Option<TypeName>,
) -> Vec<bool> {
    let annotated = matches!(kind, HeaderDeclarationKind::Callable { .. })
        .then(|| files.get(stub.source.raw() as usize))
        .flatten()
        .and_then(|file| {
            file.declaration_type_parameter_annotations
                .get(&declaration_start)
        });
    let scope = SignatureScope {
        owner: stub.id,
        source: stub.source,
    };
    declared_names
        .iter()
        .map(|name| {
            annotated.is_some_and(|parameters| {
                parameters
                    .iter()
                    .filter(|parameter| parameter.name == *name)
                    .flat_map(|parameter| &parameter.annotations)
                    .any(|annotation| {
                        bind(scope, &annotation.name).is_some_and(|identity| {
                            identity.matches("kotlin/internal/OnlyInputTypes")
                        })
                    })
            })
        })
        .collect()
}
