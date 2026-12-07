//! Type aliases to annotations recognized during compiler-required annotation resolution.

use crate::ast::{ModifierKeyword, TypeAliasDecl};
use crate::diag::names;
use crate::features::DeprecationMigration;
use crate::kotlin_version::KotlinVersion;
use crate::resolve::{Checker, DeprecationNames};
use crate::types::{Ty, TypeName};

fn common_required_annotation(classifier: TypeName, reference: KotlinVersion) -> bool {
    match classifier.as_str() {
        "kotlin/Deprecated"
        | "kotlin/annotation/Target"
        | "kotlin/DeprecatedSinceKotlin"
        | "kotlin/SinceKotlin"
        | "kotlin/WasExperimental" => true,
        "kotlin/IntroducedAt" => reference == KotlinVersion::V2_4_21,
        "kotlin/NumericClass" | "kotlin/EqualityBound" => reference >= KotlinVersion::V2_5_0,
        _ => false,
    }
}

impl Checker<'_> {
    pub(in crate::resolve) fn check_type_alias_annotation_target(
        &mut self,
        alias: &TypeAliasDecl,
        expansion: Ty,
        directly_names_target: bool,
    ) {
        let Some(classifier) = crate::libraries::type_alias_target_classifier(expansion) else {
            return;
        };
        if !self
            .resolver()
            .classifier(classifier)
            .is_some_and(|shape| shape.annotation_application().is_some())
        {
            return;
        }
        let qualified = classifier.as_str().replace(['/', '$'], ".");
        let package = classifier
            .as_str()
            .rsplit_once('/')
            .map(|(package, _)| package);
        let is_actual = self
            .file
            .declaration_prefixes
            .at(alias.span.lo)
            .is_some_and(|prefix| {
                self.file
                    .declaration_prefixes
                    .keywords(prefix)
                    .iter()
                    .any(|&(keyword, _)| keyword == ModifierKeyword::Actual)
            });
        if is_actual
            && directly_names_target
            && matches!(
                package,
                Some("kotlin" | "kotlin/annotation" | "kotlin/internal")
            )
        {
            self.diags.error_named(
                alias.target.span,
                names::ACTUAL_TYPEALIAS_TO_SPECIAL_ANNOTATION,
                format!("'actual typealias' to annotation which affects code compilation can lead to incorrect behavior. Instead, use '{qualified}' annotation directly."),
            );
        }
        if !common_required_annotation(classifier, self.session.features().reference())
            && !self.libraries.requires_platform_annotation(classifier)
        {
            return;
        }
        let policy = self
            .file
            .language
            .deprecation_migrations
            .policy(DeprecationMigration::RequiredAnnotationTypeAlias);
        let message = format!("Typealias to a compiler-required annotation '{qualified}' is not allowed. Remove the typealias and use the annotation directly.");
        let warning = policy
            .warning_format
            .as_ref()
            .map(|format| format.message(&message));
        self.report_deprecation_error(
            alias.target.span,
            policy.completed,
            warning.as_deref(),
            DeprecationNames {
                error: names::TYPEALIAS_EXPANDS_TO_COMPILER_REQUIRED_ANNOTATION_ERROR,
                warning: names::TYPEALIAS_EXPANDS_TO_COMPILER_REQUIRED_ANNOTATION_WARNING,
            },
            &message,
        );
    }
}
