//! kotlinc's frontend rule for a `@kotlinx.serialization.Transient` property: it must have an
//! initializer.
//!
//! A transient property is not a serial element (`serial_elements`), so the deserialization
//! constructor has no argument for it and runs its initializer instead. The plugin's FIR class
//! checker (`TRANSIENT_MISSING_INITIALIZER`) therefore rejects a transient property that stores a
//! value but has neither an initializer (a constructor property's default, a body property's
//! initializer) nor `lateinit`. It reports the whole declaration, modifiers and annotations
//! included.
//!
//! The rule belongs to the classes whose serializer the plugin builds from their properties:
//! `@Serializable` without a custom serializer, and neither an object nor an enum. An abstract or a
//! sealed class is checked too.

use crate::libraries::TypeKind;
use crate::plugins::{FrontendClassCheckContext, FrontendPluginDiagnostic};
use crate::types::type_name;

use super::generated_classifier::serializable_by_plugin;
use super::TRANSIENT_FQ;

/// The plugin's wording for `TRANSIENT_MISSING_INITIALIZER`.
const TRANSIENT_MISSING_INITIALIZER: &str =
    "this property is marked as @Transient and therefore must have an initializing expression.";

pub(super) fn missing_initializers<'a>(
    ctx: &'a FrontendClassCheckContext<'a>,
) -> impl Iterator<Item = FrontendPluginDiagnostic> + 'a {
    let checked = matches!(ctx.kind, TypeKind::Class)
        && serializable_by_plugin(ctx.annotations, ctx.annotation_class_arguments);
    let transient = type_name(TRANSIENT_FQ);
    ctx.properties
        .iter()
        .filter(move |property| {
            checked
                && property.annotations.contains(&transient)
                && property.has_backing_field
                && !property.has_initializer
                && !property.is_lateinit
        })
        .map(|property| {
            FrontendPluginDiagnostic::error(
                property.declaration_span,
                TRANSIENT_MISSING_INITIALIZER.to_string(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Span;
    use crate::plugins::FrontendPropertyFacts;

    use super::super::SERIALIZABLE_FQ;

    fn property(
        annotations: &[&str],
        has_initializer: bool,
        is_lateinit: bool,
    ) -> FrontendPropertyFacts {
        FrontendPropertyFacts {
            annotations: annotations.iter().map(|name| type_name(name)).collect(),
            type_annotations: Vec::new(),
            has_backing_field: true,
            has_initializer,
            is_lateinit,
            declaration_span: Span::new(10, 20),
            type_use: None,
        }
    }

    fn reported(
        kind: TypeKind,
        class_arguments: &[(u32, crate::types::TypeName)],
        properties: &[FrontendPropertyFacts],
    ) -> Vec<FrontendPluginDiagnostic> {
        let annotations = [type_name(SERIALIZABLE_FQ)];
        missing_initializers(&FrontendClassCheckContext {
            kind,
            annotations: &annotations,
            name_span: crate::diag::Span::new(0, 0),
            annotation_class_arguments: class_arguments,
            properties,
            file_annotations: &[],
            file_served_classifiers: &[],
        })
        .collect()
    }

    #[test]
    fn only_a_transient_property_without_a_value_is_rejected() {
        let properties = [
            property(&[TRANSIENT_FQ], false, false),
            property(&[TRANSIENT_FQ], true, false),
            property(&[TRANSIENT_FQ], false, true),
            property(&["demo/Transient"], false, false),
        ];
        assert_eq!(
            reported(TypeKind::Class, &[], &properties),
            vec![FrontendPluginDiagnostic::error(
                Span::new(10, 20),
                TRANSIENT_MISSING_INITIALIZER.to_string(),
            )]
        );
    }

    #[test]
    fn a_class_the_plugin_does_not_build_from_its_properties_is_not_checked() {
        let properties = [property(&[TRANSIENT_FQ], false, false)];
        assert!(reported(TypeKind::Object, &[], &properties).is_empty());
        assert!(reported(TypeKind::Enum, &[], &properties).is_empty());
        assert!(reported(
            TypeKind::Class,
            &[(0, type_name("demo/CustomSerializer"))],
            &properties
        )
        .is_empty());
    }
}
