//! Type aliases to annotations recognized during compiler-required annotation resolution.

use crate::ast::{ModifierKeyword, TypeAliasDecl};
use crate::diag::{names, Span};
use crate::features::DeprecationMigration;
use crate::kotlin_version::KotlinVersion;
use crate::resolve::{Checker, DeprecationNames};
use crate::types::{Ty, TypeName};

fn common_required_annotation(classifier: TypeName, reference: KotlinVersion) -> bool {
    let common = [
        "kotlin/Deprecated",
        "kotlin/annotation/Target",
        "kotlin/DeprecatedSinceKotlin",
        "kotlin/SinceKotlin",
        "kotlin/WasExperimental",
    ];
    let release: &[&str] = if reference >= KotlinVersion::V2_5_0 {
        &["kotlin/NumericClass", "kotlin/EqualityBound"]
    } else {
        &["kotlin/IntroducedAt"]
    };
    common
        .into_iter()
        .chain(release.iter().copied())
        .any(|name| classifier.matches(name))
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
            .is_some_and(|shape| shape.is_annotation())
        {
            return;
        }
        let qualified = classifier.render().replace(['/', '$'], ".");
        let target_span = Span::new(alias.target.span.lo, alias.span.hi);
        let mut package_member = classifier;
        while let Some(owner) = package_member.exact_nested_owner() {
            package_member = owner;
        }
        let special = ["kotlin", "kotlin/annotation", "kotlin/internal"]
            .into_iter()
            .any(|package| package_member.package_matches(package));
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
        if is_actual && directly_names_target && special {
            self.diags.error_named(
                target_span,
                names::ACTUAL_TYPEALIAS_TO_SPECIAL_ANNOTATION,
                format!("'actual typealias' to annotation which affects code compilation can lead to incorrect behavior. Instead, use '{qualified}' annotation directly."),
            );
        }
        if !common_required_annotation(classifier, self.session.features().reference().release())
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
            target_span,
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
