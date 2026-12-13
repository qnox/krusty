//! Annotations written on a property's accessors (`@A get()`, `@A set(v)`) and on a setter's value
//! parameter (`set(@A v)`).
//!
//! Each is an ordinary checked application resolved in the scope of the property's own
//! annotations. Its declaration is the getter, the setter or the value parameter, so the
//! annotation class must list that target: kotlinc's WRONG_ANNOTATION_TARGET otherwise, at the
//! application's `@`.

use super::annotation_host_kind::AnnotationHostKind;
use super::*;
use crate::types::{KotlinTarget, PropertyAnnotationSite};

impl Checker<'_> {
    pub(super) fn check_accessor_annotations(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
    ) {
        // The property's declaration policies cover its accessors.
        let policy_depth = self.push_property_declaration_policies(
            scope,
            &property.annotations,
            &property.annotation_args,
        );
        self.check_lateinit_accessor_applicability(property);
        if let Some(setter) = &property.setter {
            let setter_depth =
                self.push_accessor_policies(scope, property, PropertyAnnotationSite::Setter);
            self.check_written_setter(property, setter);
            self.active_lexical_policies.truncate(setter_depth);
        }
        self.check_selected_accessor_annotations(scope, property, &|_| true);
        self.active_lexical_policies.truncate(policy_depth);
    }

    pub(super) fn check_selected_accessor_annotations(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) {
        let getter_depth = self.push_selected_accessor_policies(
            scope,
            property,
            PropertyAnnotationSite::Getter,
            include,
        );
        self.check_accessor_annotation_site(
            scope,
            &property.getter_annotations,
            KotlinTarget::PropertyGetter,
            include,
        );
        self.active_lexical_policies.truncate(getter_depth);
        if let Some(setter) = &property.setter {
            let setter_depth = self.push_selected_accessor_policies(
                scope,
                property,
                PropertyAnnotationSite::Setter,
                include,
            );
            self.check_accessor_annotation_site(
                scope,
                &setter.annotations,
                KotlinTarget::PropertySetter,
                include,
            );
            self.push_selected_accessor_policies(
                scope,
                property,
                PropertyAnnotationSite::SetterParameter,
                include,
            );
            self.check_accessor_annotation_site(
                scope,
                &setter.param_annotations,
                KotlinTarget::ValueParameter,
                include,
            );
            self.active_lexical_policies.truncate(setter_depth);
        }
    }

    /// A setter's value is required regardless of where its annotation was written.
    pub(super) fn check_required_setter_parameter_annotation(
        &mut self,
        annotation: &AnnotationRef,
    ) {
        let span = annotation.span;
        let versioned = self
            .applied_annotations
            .get(&(span.lo, span.hi))
            .is_some_and(|applied| {
                applied
                    .internal
                    .matches(super::parameter_defaults::INTRODUCED_AT)
            });
        if versioned {
            self.check_introduced_parameter_requiredness(
                Span::new(annotation.at, annotation.application_end),
                false,
            );
        }
    }

    fn check_lateinit_accessor_applicability(&mut self, property: &PropDecl) {
        let Some(span) = property.lateinit_span else {
            return;
        };
        let diagnostic = crate::diag::names::INAPPLICABLE_LATEINIT_MODIFIER;
        if self.suppresses_diagnostic(diagnostic.as_str()) {
            return;
        }
        if !property.is_var && !self.file.language.lateinit_vals {
            self.diags.error_named(
                span,
                diagnostic,
                "'lateinit' modifier is allowed only on mutable properties.",
            );
        }
        if property.getter.is_some()
            || property
                .setter
                .as_ref()
                .is_some_and(|setter| setter.body.is_some())
        {
            self.diags.error_named(
                span,
                diagnostic,
                "'lateinit' modifier is not allowed on properties with a custom getter or setter.",
            );
        }
    }

    fn check_written_setter(&mut self, property: &PropDecl, setter: &crate::ast::PropAccessor) {
        let diagnostic = crate::diag::names::VAL_WITH_SETTER;
        if !property.is_var
            && !(property.is_lateinit && self.file.language.lateinit_vals)
            && !self.suppresses_diagnostic(diagnostic.as_str())
        {
            self.diags.error_named(
                setter.declaration_span,
                diagnostic,
                "A 'val' property cannot have a setter.",
            );
        }
        if let (Some(visibility), Some(span)) = (setter.visibility, setter.visibility_span) {
            let diagnostic =
                crate::diag::names::SETTER_VISIBILITY_INCONSISTENT_WITH_PROPERTY_VISIBILITY;
            if visibility != property.visibility
                && !visibility.is_private()
                && !property.visibility.is_public()
                && !self.suppresses_diagnostic(diagnostic.as_str())
            {
                self.diags.error_named(
                    span,
                    diagnostic,
                    "Setter visibility cannot be more permissive than property visibility.",
                );
            }
        }
    }

    fn check_accessor_annotation_site(
        &mut self,
        scope: &CheckerScope<'_>,
        annotations: &[crate::ast::AccessorAnnotation],
        target: KotlinTarget,
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) {
        for entry in annotations
            .iter()
            .filter(|entry| include(&entry.annotation))
        {
            let applied = self.check_non_property_annotation_application(
                scope,
                &entry.annotation,
                &entry.arguments,
                AnnotationHostKind::accessor(target),
            );
            if applied.is_some()
                && entry.annotation.property_site.is_none()
                && target == KotlinTarget::ValueParameter
            {
                self.check_required_setter_parameter_annotation(&entry.annotation);
            }
        }
    }
}
