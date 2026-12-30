//! The exact converter overloads in the selected Kotlin standard library.

use crate::libraries::FloatingPointText;
use crate::libraries::{ExternalCallableRealization, FnKind, SemanticPlatform};
use crate::types::{type_name, SemanticCallableOwner, Ty};

pub(crate) struct SelectedFloatingPointText {
    pub bindings: FloatingPointText,
    pub realizations: [ExternalCallableRealization; 2],
}

pub(super) fn selected(platform: &dyn SemanticPlatform) -> Option<SelectedFloatingPointText> {
    let converter = platform.classifier(type_name("kotlin/internal/NumberConverter"))?;
    let (_, companion) = converter.companion_object.as_ref()?;
    let companion = *companion;
    let overloads = crate::symbol_resolver::declared_member_callables(
        platform,
        Ty::obj_name(companion),
        "convert",
    );
    let select = |operand| {
        let mut candidates = overloads.functions().iter().filter(|function| {
            let declaration = &function.callable;
            function.kind == FnKind::Member
                && declaration.declaration_owner
                    == Some(SemanticCallableOwner::Classifier(companion))
                && declaration.params.as_slice() == [operand]
                && declaration.ret == Ty::String
                && declaration
                    .generic_sig
                    .as_ref()
                    .is_none_or(|signature| signature.formals.is_empty())
                && declaration.context_count == 0
        });
        let (Some(candidate), None) = (candidates.next(), candidates.next()) else {
            return None;
        };
        let realization = platform.external_callable(candidate.callable.external_identity?)?;
        let identity = realization.dependency_callable.clone()?;
        platform
            .is_platform_stdlib_dependency(&identity)
            .then_some((identity, realization))
    };
    let (float, float_realization) = select(Ty::Float)?;
    let (double, double_realization) = select(Ty::Double)?;
    Some(SelectedFloatingPointText {
        bindings: FloatingPointText {
            companion,
            float,
            double,
        },
        realizations: [float_realization, double_realization],
    })
}
