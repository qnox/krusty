//! JVM diagnostics for applications resolved to Java's standard annotation declarations.

use super::*;
use crate::diag::names::{
    ANNOTATION_TARGETS_ONLY_IN_JAVA, DEPRECATED_JAVA_ANNOTATION, INCOMPATIBLE_ANNOTATION_TARGETS,
};
use crate::kotlin_version::KotlinVersion;
use crate::types::{AnnotationValue, AppliedAnnotation, KotlinTarget, JAVA_ELEMENT_TYPES};

pub(super) const JAVA_REPEATABLE: &str = "java/lang/annotation/Repeatable";
pub(super) const JAVA_TARGET: &str = "java/lang/annotation/Target";
pub(super) const KOTLIN_TARGET: &str = "kotlin/annotation/Target";
const JAVA_DEPRECATED: &str = "java/lang/Deprecated";

impl Checker<'_> {
    pub(super) fn report_java_annotation_replacement(
        &mut self,
        written: &AnnotationRef,
        internal: TypeName,
        applied: Option<&AppliedAnnotation>,
    ) {
        let replacement = if internal.matches(JAVA_DEPRECATED) {
            // Kotlin 2.5 preserves a written Java element even when it equals the default.
            if self.file.language.reference.at_least(KotlinVersion::V2_5_0)
                && applied.is_some_and(|application| !application.values.is_empty())
            {
                return;
            }
            "kotlin.Deprecated"
        } else if internal.matches(JAVA_TARGET) {
            "kotlin.annotation.Target"
        } else if internal.matches("java/lang/annotation/Retention") {
            "kotlin.annotation.Retention"
        } else if internal.matches("java/lang/annotation/Documented") {
            "kotlin.annotation.MustBeDocumented"
        } else {
            return;
        };
        if self.fragment.publishes_annotation_metadata()
            || self.suppresses_diagnostic(DEPRECATED_JAVA_ANNOTATION.as_str())
            || !self
                .resolver()
                .classifier(internal)
                .is_some_and(|classifier| !classifier.is_kotlin)
        {
            return;
        }
        self.diags.warning_named(
            application_span(written),
            DEPRECATED_JAVA_ANNOTATION,
            format!("This annotation is deprecated in Kotlin. Use '@{replacement}' instead."),
        );
    }

    pub(super) fn check_java_annotation_targets(
        &mut self,
        java: &AnnotationRef,
        kotlin: Option<&AnnotationRef>,
    ) {
        let Some(kotlin) = kotlin else {
            if !self.suppresses_diagnostic(ANNOTATION_TARGETS_ONLY_IN_JAVA.as_str()) {
                self.diags.warning_named(
                    application_span(java),
                    ANNOTATION_TARGETS_ONLY_IN_JAVA,
                    "No Kotlin '@Target' annotation specified (implicitly targeting everything), \
                     but one exists for Java.",
                );
            }
            return;
        };
        if self.suppresses_diagnostic(INCOMPATIBLE_ANNOTATION_TARGETS.as_str()) {
            return;
        }
        let get_application = |annotation: &AnnotationRef| {
            self.applied_annotations
                .get(&(annotation.span.lo, annotation.span.hi))
        };
        let Some((java_targets, kotlin_targets)) =
            get_application(java).zip(get_application(kotlin))
        else {
            return;
        };
        let java_enum = type_name("java/lang/annotation/ElementType");
        let allowed = enum_arguments(java_targets, "value")
            .filter_map(|value| match value {
                AnnotationValue::Enum(owner, value) if *owner == java_enum => Some(value.as_str()),
                _ => None,
            })
            .collect::<HashSet<_>>();
        let mut missing: Vec<(&str, Vec<KotlinTarget>)> = Vec::new();
        for value in enum_arguments(kotlin_targets, "allowedTargets") {
            let AnnotationValue::Enum(owner, name) = value else {
                continue;
            };
            let Some(target) = KotlinTarget::of_entry(*owner, name) else {
                continue;
            };
            let Some(java_index) = target.java_element_type() else {
                continue;
            };
            let java_name = JAVA_ELEMENT_TYPES[java_index];
            if allowed.contains(java_name) {
                continue;
            }
            if let Some((_, group)) = missing.iter_mut().find(|(name, _)| *name == java_name) {
                if !group.contains(&target) {
                    group.push(target);
                }
            } else {
                missing.push((java_name, vec![target]));
            }
        }
        if missing.is_empty() {
            return;
        }
        let java_names = rendered_targets(missing.iter().map(|(name, _)| *name));
        let kotlin_names = rendered_targets(
            missing
                .iter()
                .flat_map(|(_, targets)| targets.iter().map(|target| target.entry_name())),
        );
        self.diags.warning_named(
            application_span(java),
            INCOMPATIBLE_ANNOTATION_TARGETS,
            format!("Incompatible annotation targets: Java {java_names} missing, corresponding to Kotlin {kotlin_names}."),
        );
    }
}

fn enum_arguments<'a>(
    annotation: &'a AppliedAnnotation,
    element: &str,
) -> impl Iterator<Item = &'a AnnotationValue> {
    annotation
        .values
        .iter()
        .find_map(|(name, value)| {
            if let AnnotationValue::Array(entries) = value {
                if name == element {
                    return Some(entries.as_slice());
                }
            }
            None
        })
        .unwrap_or_default()
        .iter()
}

fn rendered_targets<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names = names.map(|name| format!("'{name}'")).collect::<Vec<_>>();
    let kind = if names.len() == 1 {
        "target"
    } else {
        "targets"
    };
    format!("{kind} {}", names.join(", "))
}

fn application_span(annotation: &AnnotationRef) -> Span {
    Span::new(annotation.at, annotation.application_end)
}
