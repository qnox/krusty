//! Per-compilation policy for diagnostics migrating from warnings to errors.

use super::{DeprecationWarningFormat, LangFeatures};

/// A diagnostic kotlinc turns into an error when its language feature takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeprecationMigration {
    ClassifierInImplicitInvoke,
    OuterImportedClass,
    CompanionInDelegation,
    CompilerRequiredAnnotationString,
    RequiredAnnotationTypeAlias,
}

/// The selected policy for one migrating declaration-use position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeprecationMigrationPolicy {
    pub completed: bool,
    pub warning_format: Option<DeprecationWarningFormat>,
}

/// The migration policies selected for one source file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeprecationMigrations {
    classifiers_in_implicit_invokes: DeprecationMigrationPolicy,
    outer_imported_classes: DeprecationMigrationPolicy,
    companion_in_delegation: DeprecationMigrationPolicy,
    compiler_required_annotation_string: DeprecationMigrationPolicy,
    required_annotation_type_alias: DeprecationMigrationPolicy,
}

impl DeprecationMigrations {
    pub fn from_features(features: &LangFeatures) -> Self {
        let policy = |feature| DeprecationMigrationPolicy {
            completed: features.has(feature),
            warning_format: features.deprecation_warning_format(feature),
        };
        Self {
            classifiers_in_implicit_invokes: policy(
                "ReportDeprecationsOfClassifiersInImplicitInvokes",
            ),
            outer_imported_classes: policy("ReportDeprecationsOfOuterImportedClasses"),
            companion_in_delegation: policy("ReportDeprecatedCompanionInDelegation"),
            compiler_required_annotation_string: policy(
                "ForbidNonLiteralStringArgumentsForCompilerRequiredAnnotationParameters",
            ),
            required_annotation_type_alias: policy("ForbidTypeAliasToCompilerRequiredAnnotation"),
        }
    }

    pub fn policy(&self, migration: DeprecationMigration) -> &DeprecationMigrationPolicy {
        match migration {
            DeprecationMigration::ClassifierInImplicitInvoke => {
                &self.classifiers_in_implicit_invokes
            }
            DeprecationMigration::OuterImportedClass => &self.outer_imported_classes,
            DeprecationMigration::CompanionInDelegation => &self.companion_in_delegation,
            DeprecationMigration::CompilerRequiredAnnotationString => {
                &self.compiler_required_annotation_string
            }
            DeprecationMigration::RequiredAnnotationTypeAlias => {
                &self.required_annotation_type_alias
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kotlin_version::KotlinVersion;
    use crate::language_version::LanguageVersion;

    fn features(release: KotlinVersion) -> LangFeatures {
        LangFeatures::for_release(release, LanguageVersion::V2_4, LanguageVersion::V2_4)
    }

    #[test]
    fn release_and_explicit_feature_select_one_compilation_local_policy() {
        let mut current = features(KotlinVersion::V2_4_21);
        let migrations = DeprecationMigrations::from_features(&current);
        let policy = migrations.policy(DeprecationMigration::OuterImportedClass);
        assert!(!policy.completed);
        assert_eq!(
            policy
                .warning_format
                .as_ref()
                .map(|format| format.message("deprecated declaration.")),
            Some(
                "deprecated declaration. This will become an error in language version 2.5. See \
                 https://youtrack.jetbrains.com/issue/KTLC-397."
                    .to_string()
            )
        );

        current.enable("ReportDeprecationsOfOuterImportedClasses");
        assert!(
            DeprecationMigrations::from_features(&current)
                .policy(DeprecationMigration::OuterImportedClass)
                .completed
        );
    }
}
