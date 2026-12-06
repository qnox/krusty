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
        self.check_accessor_annotation_site(
            scope,
            &property.getter_annotations,
            KotlinTarget::PropertyGetter,
        );
        if let Some(setter) = &property.setter {
            let setter_depth =
                self.push_accessor_policies(scope, property, PropertyAnnotationSite::Setter);
            self.check_written_setter(property, setter);
            self.check_accessor_annotation_site(
                scope,
                &setter.annotations,
                KotlinTarget::PropertySetter,
            );
            self.push_accessor_policies(scope, property, PropertyAnnotationSite::SetterParameter);
            self.check_accessor_annotation_site(
                scope,
                &setter.param_annotations,
                KotlinTarget::ValueParameter,
            );
            self.active_lexical_policies.truncate(setter_depth);
        }
        self.active_lexical_policies.truncate(policy_depth);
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
        let diagnostic = crate::diag::names::INVALID_VERSIONING_ON_NON_OPTIONAL;
        if versioned && !self.suppresses_diagnostic(diagnostic.as_str()) {
            self.diags.error_named(
                Span::new(annotation.at, annotation.application_end),
                diagnostic,
                "'@IntroducedAt' annotation can only be added to parameters with default values.",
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
    ) {
        for entry in annotations {
            let Some(classifier) = self.check_non_property_annotation_application(
                scope,
                &entry.annotation,
                &entry.arguments,
                AnnotationHostKind::accessor(target),
            ) else {
                continue;
            };
            if entry.annotation.property_site.is_some() {
                continue;
            }
            if target == KotlinTarget::ValueParameter {
                self.check_required_setter_parameter_annotation(&entry.annotation);
            }
            let Some(targets) = self.diagnostic_annotation_targets(classifier) else {
                continue;
            };
            if targets.allows(target) || self.suppresses_diagnostic("WRONG_ANNOTATION_TARGET") {
                continue;
            }
            self.diags.error(
                Span::new(entry.at, entry.annotation.span.hi),
                super::annotation_applications::wrong_annotation_target_message(
                    target.description(),
                    targets,
                ),
            );
        }
    }
}
