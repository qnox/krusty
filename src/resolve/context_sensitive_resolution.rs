//! Classifier selection contributed by an expression or type position's expected type.
//!
//! This module owns only the additional classifier-scope rung. Value/property selection stays in
//! the ordinary checker so it records the same semantic targets as explicitly qualified source.

use crate::symbol_resolver::InheritedNestedClassifier;
use crate::symbol_resolver::{direct_supertypes, inherited_nested_classifier_name};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName};

pub(super) fn expected_nested_classifier(
    source: &dyn SymbolSource,
    expected: Ty,
    name: &str,
) -> InheritedNestedClassifier {
    let Some(root) = expected.non_null().obj_internal() else {
        return InheritedNestedClassifier::NotFound;
    };
    inherited_nested_classifier_name(
        name,
        vec![root],
        |owner| {
            direct_supertypes(source, Ty::obj_name(owner))
                .into_iter()
                .filter_map(Ty::obj_internal)
                .collect()
        },
        |candidate: TypeName| source.classifier(candidate).is_some(),
    )
}

/// Attach the represented classifier to the reflection-class base selected by normal resolution.
pub(super) fn parameterized_class_literal_type(
    base: Ty,
    represented: Ty,
    dnn_reified_parameter: bool,
) -> Ty {
    let represented = if dnn_reified_parameter {
        represented.marked_definitely_not_null()
    } else {
        represented
    };
    match base.kind() {
        TyKind::Obj(internal, args) if args.is_empty() => {
            Ty::obj_args_name(internal, &[represented])
        }
        _ => base,
    }
}
