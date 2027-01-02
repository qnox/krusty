//! Language-policy bits a parsed file carries into later phases.

mod header_mode;

use crate::ast::File;
use crate::features::LangFeatures;

/// Install the semantic language-policy bits consumed after parsing. Full-file parsing and bounded
/// declaration-unit reparsing must project the feature set through this one operation; otherwise a
/// Pass-2 unit can resolve the same source under different language rules than Pass 1.
pub(super) fn apply_file_features(file: &mut File, features: &LangFeatures) {
    file.language.reference = features.reference();
    file.language.prohibit_var_in_js_module_file = features.has("ProhibitVarInJsModuleFile");
    file.language.js_module_var_warning =
        features.deprecation_warning_format("ProhibitVarInJsModuleFile");
    file.language.assertions = features.assertions();
    file.language.explicit_context_arguments = features.has("ExplicitContextArguments");
    file.language.extension_function_supertypes =
        features.has("FunctionalTypeWithExtensionAsSupertype");
    file.language.callable_references_to_contextual =
        features.has("CallableReferencesToContextual");
    file.language.contextual_reference_requires_opt_in = features
        .table()
        .get("CallableReferencesToContextual")
        .and_then(|feature| feature.flag.as_deref())
        .map(|flag| {
            format!(
                "The feature 'callable reference to declarations with context parameters' is \
                 experimental and should be enabled explicitly. This can be done by supplying the \
                 compiler argument '{flag}', but note that no stability guarantees are provided.."
            )
        });
    file.language.prohibit_static_reference_lhs_qualifiers =
        features.has("ProhibitCallableReferencesToStaticsWithTypeArgumentsOrNullMarkInLhs");
    file.language.references_to_synthetic_java_properties =
        features.has("ReferencesToSyntheticJavaProperties");
    file.language.prohibit_typealias_callable_imports =
        features.has("ProhibitTypealiasAsCallableQualifierInImport");
    file.language.proper_field_access_behind_kotlin_property =
        features.has("ProperFieldAccessGenerationForFieldAccessShadowedByKotlinProperty");
    file.language
        .context_sensitive_resolution_using_expected_type =
        features.has("ContextSensitiveResolutionUsingExpectedType");
    file.language.protected_super_companion_fields_exposed =
        features.has("AllowAccessToProtectedFieldFromSuperCompanion");
    file.language
        .enforce_missing_named_arguments_on_java_annotation =
        features.has("EnforceMissingNamedArgumentsOnJavaAnnotation");
    file.language
        .positional_java_annotation_call_argument_warning = features.deprecation_warning_message(
        "EnforceMissingNamedArgumentsOnJavaAnnotation",
        "only named arguments are available for Java annotations.",
    );
    file.language.bare_array_class_literal = features.has("BareArrayClassLiteral");
    file.language
        .forbid_return_in_inferred_expression_body_edge_cases =
        features.has("ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases");
    file.language.dnn_type_for_unbounded_reified_type_parameters =
        features.has("DnnTypeForUnboundedReifiedTypeParameters");
    file.language
        .forbid_array_of_nothing_in_lhs_of_class_literal =
        features.has("ForbidArrayOfNothingInLhsOfClassLiteral");
    file.language.enum_entries_enabled = features.has("EnumEntries");
    file.language.forbid_java_default_super_call = !features.has("AllowSuperCallToJavaInterface")
        && !features.has("JvmDefaultEnableByDefault");
    file.language
        .precise_simplification_to_flexible_lower_constraint =
        features.has("PreciseSimplificationToFlexibleLowerConstraint");
    file.language
        .resolve_top_level_lambdas_as_synthetic_call_argument =
        features.has("ResolveTopLevelLambdasAsSyntheticCallArgument");
    file.language.fix_applicability_of_empty_intersection =
        features.has("FixApplicabilityOfEmptyIntersection");
    file.language
        .forbid_inferring_type_variables_into_empty_intersection =
        features.has("ForbidInferringTypeVariablesIntoEmptyIntersection");
    file.language.unsupported_collection_literals =
        crate::diag::unsupported_feature(features, "CollectionLiterals");
    file.language.prioritized_enum_entries = features.has("PrioritizedEnumEntries");
    file.language.lateinit_vals = features.has("LateinitVals");
    file.language.legacy_constructor_header_resolution =
        !features.has("ImprovedResolutionInSecondaryConstructors");
    file.language.implicit_signed_to_unsigned_integer_conversion =
        features.has("ImplicitSignedToUnsignedIntegerConversion");
    file.language.data_copy_respects_ctor_visibility =
        features.has("DataClassCopyRespectsConstructorVisibility");
    file.language.property_annotation_default_target_mode =
        if features.has("PropertyParamAnnotationDefaultTargetMode") {
            crate::types::PropertyAnnotationDefaultTargetMode::ParamProperty
        } else {
            crate::types::PropertyAnnotationDefaultTargetMode::FirstOnly
        };
    file.language.numeric_class_conversions =
        features.release() >= crate::kotlin_version::KotlinVersion::V2_5_0;
    file.language.name_read_keeps_bound_value_reads =
        features.release() < crate::kotlin_version::KotlinVersion::V2_5_0;
    file.language.unit_conversions_on_arbitrary_expressions =
        features.has("UnitConversionsOnArbitraryExpressions");
    file.language.legacy_captured_type_approximation =
        !features.has("ImprovedCapturedTypeApproximationInInference");
    file.language.eager_lambda_analysis = features.has("EagerLambdaAnalysis");
    file.language.allow_eager_supertype_accessibility_checks =
        features.has("AllowEagerSupertypeAccessibilityChecks");
    file.language.sam_constructor_missing_dependency = features
        .table()
        .get("ForbidSamConstructorCallsWithMissingDependencySupertype")
        .map(|_| features.has("ForbidSamConstructorCallsWithMissingDependencySupertype"));
    file.language.lambda_implementation_uses_inferred_result =
        features.language_version() < crate::language_version::LanguageVersion::V2_4;
    file.language.unsupported_full_value_classes =
        crate::diag::unsupported_feature(features, "FullValueClasses");
    file.language
        .expect_value_classes_without_primary_constructor =
        features.has("AllowExpectValueClassesWithNoPrimaryConstructor");
    file.language.explicit_inline_value_classes = features.has("ExplicitInlineValueClassesSyntax");
    file.language.smart_cast_value_class_components =
        features.has("AllowSmartCastsOnValueClassUnderlyingProperties");
    file.language
        .forbid_value_class_recursion_via_type_parameters =
        features.has("ForbidValueClassRecursionViaTypeParameters");
    file.language
        .value_class_recursion_via_type_parameters_warning = features.deprecation_warning_message(
        "ForbidValueClassRecursionViaTypeParameters",
        "Value class cannot be recursive.",
    );
    file.language.subclass_companion_protected_with_generics = feature_deprecation(
        features,
        "ReportSubclassCantCallCompanionProtectedNonStaticWithGenerics",
        crate::diagnostic_wording::SUBCLASS_COMPANION_PROTECTED_MESSAGE,
    );
    file.language.jvm_serializable_lambda_on_inlined_literals = feature_deprecation(
        features,
        "ForbidJvmSerializableLambdaOnInlinedFunctionLiterals",
        crate::diagnostic_wording::JVM_SERIALIZABLE_LAMBDA_ON_INLINED_MESSAGE,
    );
    file.language.deprecation_migrations =
        crate::features::DeprecationMigrations::from_features(features);
    file.language.check_opt_in_on_pure_enum_entries = features.has("CheckOptInOnPureEnumEntries");
    file.language
        .forbid_operator_equals_in_enum_entries_and_anonymous_objects =
        features.has("ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects");
    file.language.inapplicable_operator_modifier_warning = features.deprecation_warning_message(
        "ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects",
        "'operator' modifier is not applicable to function: must override 'equals()' in Any.",
    );
    file.language.forbid_non_top_level_eager_initialization =
        features.has("ForbidNonTopLevelEagerInitialization");
    file.language.inapplicable_eager_initialization_warning = features.deprecation_warning_message(
        "ForbidNonTopLevelEagerInitialization",
        crate::diagnostic_wording::INAPPLICABLE_EAGER_INITIALIZATION,
    );
    file.language.custom_equals_in_value_classes = features.has("CustomEqualsInValueClasses");
    file.language.normalize_nan_in_const_context = features.has("NormalizeNaNValuesInConstContext");
    file.language.no_when_branch_matched_with_subject =
        features.has("NoWhenBranchMatchedExceptionWithMessage");
    file.language.intrinsic_const_evaluation = features.has("IntrinsicConstEvaluation");
    file.language.return_value_checker = features.return_value_checker_mode();
    file.language.return_value_checker_is_stable = features.has("ReturnValueCheckerIsStable");
    // kotlinc binds the generated structural `equals` under `StrictEquals` from the release that
    // introduced strict equality for structural classes; 2.4 leaves it unbound.
    file.language.strict_equality = features.has("StrictEquals");
    file.language.strict_equality_for_structural_classes =
        features.has("StrictEqualsForStructuralClasses");
    file.language.unsupported_strict_equality =
        crate::diag::unsupported_feature(features, "StrictEquals");
    file.language.structural_equality_bound = file.language.strict_equality
        && features
            .table()
            .get("StrictEqualsForStructuralClasses")
            .is_some();
    file.language.companion_extensions =
        features.has("CompanionExtensions") || features.has("CompanionBlocksAndExtensions");
    file.language.companion_blocks_use_static_members =
        features.table().get("CompanionBlocks").is_some();
    file.language.companion_blocks =
        features.has("CompanionBlocks") || features.has("CompanionBlocksAndExtensions");
    file.language
        .forbid_upper_bounds_violation_on_type_operator_and_parameter_bounds =
        features.has("ForbidUpperBoundsViolationOnTypeOperatorAndParameterBounds");
    file.language.enforce_implicit_argument_upper_bounds =
        features.has("DontIgnoreUpperBoundViolatedOnImplicitArguments");
    let useless_type_arguments = features
        .table()
        .spellings_in_release("ForbidUselessTypeArgumentsIn25")[0];
    file.language.forbid_useless_type_arguments = features.has(useless_type_arguments);
    file.language.useless_type_arguments_warning_format =
        features.deprecation_warning_format(useless_type_arguments);
    file.language.forbid_package_qualifier_forms =
        features.has("ForbidAnnotationsTypeArgumentsAndParenthesesForPackageQualifier");
    file.language.parenthesized_package_qualifier_warning = features.deprecation_warning_message(
        "ForbidAnnotationsTypeArgumentsAndParenthesesForPackageQualifier",
        crate::features::deprecation_cycle_messages::PARENTHESIZED_PACKAGE_QUALIFIER,
    );
    file.language.package_qualifier_type_arguments_warning = features.deprecation_warning_message(
        "ForbidAnnotationsTypeArgumentsAndParenthesesForPackageQualifier",
        crate::features::deprecation_cycle_messages::PACKAGE_QUALIFIER_TYPE_ARGUMENTS,
    );
    file.language.type_arguments_not_allowed_warning = features.deprecation_warning_message(
        useless_type_arguments,
        "Type arguments are not allowed when static member is accessed.",
    );
    file.language
        .explicit_type_arguments_in_property_access_warning = features.deprecation_warning_message(
        useless_type_arguments,
        "Object access cannot have explicit type arguments.",
    );
    file.language.forbid_java_class_property_references =
        features.has("ForbidJavaClassPropertyReferences");
    file.language.java_class_property_reference_warning = features.deprecation_warning_message(
        "ForbidJavaClassPropertyReferences",
        "'::javaClass' returns a property reference and is error-prone. Use '.javaClass' or '::class.java' to access the Java class of the receiver.",
    );
    file.language.error_about_data_class_copy_visibility_change =
        features.has("ErrorAboutDataClassCopyVisibilityChange");
    file.language.data_class_copy_visibility_change_warning = features.deprecation_warning_message(
        "ErrorAboutDataClassCopyVisibilityChange",
        crate::features::deprecation_cycle_messages::DATA_CLASS_COPY_VISIBILITY,
    );
    file.language.data_class_invisible_copy_usage_warning = features.deprecation_warning_message(
        "ErrorAboutDataClassCopyVisibilityChange",
        crate::features::deprecation_cycle_messages::DATA_CLASS_INVISIBLE_COPY_USAGE,
    );
    file.language
        .report_type_variance_conflicts_in_dnn_and_flexible =
        features.has("ReportTypeVarianceConflictsInDnnAndFlexible");
    file.language.reified_type_arguments = crate::features::ReifiedTypeArgumentFeatures {
        report_in_dnn_and_flexible: features.has("ReportReificationProblemsInDnnAndFlexible"),
        report_in_dnn_and_flexible_warning_format: features
            .deprecation_warning_format("ReportReificationProblemsInDnnAndFlexible"),
        prohibit_intersection: features.has("ProhibitIntersectionReifiedTypeParameter"),
        prohibit_intersection_warning_format: features
            .deprecation_warning_format("ProhibitIntersectionReifiedTypeParameter"),
        nullable_nothing: features.has("NullableNothingInReifiedPosition"),
    };
    file.language.forbid_private_type_exposed_by_inline =
        features.has("ForbidExposingLessVisibleTypesInInline");
    file.language.private_type_exposed_by_inline_warning_format =
        features.deprecation_warning_format("ForbidExposingLessVisibleTypesInInline");
    file.language.recursive_type_of = features.has("JvmSupportRecursiveTypeOf");
    file.language.api_version = features.api_version();
    file.language.opted_in_markers = features.opted_in().map(str::to_string).collect();
    header_mode::leave_bodies_out(file, features);
}

/// `feature`'s deprecation policy, or `None` when this release has no such feature.
fn feature_deprecation(
    features: &crate::features::LangFeatures,
    feature: &str,
    message: &str,
) -> Option<crate::ast::FeatureDeprecation> {
    features.table().get(feature)?;
    Some(crate::ast::FeatureDeprecation {
        forbidden: features.has(feature),
        warning: features.deprecation_warning_message(feature, message),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kotlin_version::KotlinVersion;
    use crate::language_version::LanguageVersion;

    #[test]
    fn the_legacy_captured_type_approximation_is_the_improved_features_absence() {
        let mut features = LangFeatures::for_release(
            KotlinVersion::V2_4_21,
            LanguageVersion::V2_4,
            LanguageVersion::V2_4,
        );
        let mut file = File::default();
        apply_file_features(&mut file, &features);
        assert!(!file.language.legacy_captured_type_approximation);

        features.apply_directive("-ImprovedCapturedTypeApproximationInInference");
        apply_file_features(&mut file, &features);
        assert!(file.language.legacy_captured_type_approximation);
    }

    #[test]
    fn numeric_classes_convert_from_the_release_that_gives_their_annotation_a_meaning() {
        let converts = |release| {
            let mut file = File::default();
            apply_file_features(
                &mut file,
                &LangFeatures::for_release(release, LanguageVersion::V2_4, LanguageVersion::V2_4),
            );
            file.language.numeric_class_conversions
        };
        assert!(!converts(KotlinVersion::V2_4_21));
        assert!(converts(KotlinVersion::V2_5_0));
    }

    #[test]
    fn deprecation_policies_come_from_each_compilations_release() {
        let settings = |release| {
            LangFeatures::for_release(release, LanguageVersion::V2_4, LanguageVersion::V2_4)
        };
        let mut current = File::default();
        apply_file_features(&mut current, &settings(KotlinVersion::V2_4_21));
        let type_arguments_not_allowed_warning = Some(
            "Type arguments are not allowed when static member is accessed. This will become an \
             error in language version 2.5. See https://youtrack.jetbrains.com/issue/KTLC-390.",
        );
        let property_access_warning = Some(
            "Object access cannot have explicit type arguments. This will become an error in \
             language version 2.5. See https://youtrack.jetbrains.com/issue/KTLC-390.",
        );
        let dynamic_warning = |file: &File| {
            file.language
                .useless_type_arguments_warning_format
                .as_ref()
                .map(|format| {
                    format.message("One type argument expected for 'typealias Box<T> = String'.")
                })
        };
        let expected_dynamic_warning = Some(
            "One type argument expected for 'typealias Box<T> = String'. This will become an \
             error in language version 2.5. See https://youtrack.jetbrains.com/issue/KTLC-390."
                .to_string(),
        );

        assert_eq!(
            current
                .language
                .parenthesized_package_qualifier_warning
                .as_deref(),
            Some(
                "Wrapping package qualifiers in parentheses is not allowed. This will become an \
                 error in language version 2.5. See https://youtrack.jetbrains.com/issue/KTLC-396."
            )
        );
        assert_eq!(
            current
                .language
                .package_qualifier_type_arguments_warning
                .as_deref(),
            Some(
                "Type arguments are not allowed for packages. This will become an error in \
                 language version 2.5. See https://youtrack.jetbrains.com/issue/KTLC-396."
            )
        );
        assert_eq!(
            current.language.data_class_copy_visibility_change_warning.as_deref(),
            Some(
                "Non-public primary constructor is exposed via the generated 'copy()' method of the 'data' class.\n\nThe generated 'copy()' will change its visibility in future releases.\n\nTo suppress the warning do one of the following:\n- Annotate the data class with the '@ConsistentCopyVisibility' annotation.\n- Use the '-Xconsistent-data-class-copy-visibility' compiler flag.\n- Annotate the data class with the '@ExposedCopyVisibility' annotation \n  (Discouraged, but can be used to keep binary compatibility).\n\nTo learn more, see the documentation of the '@ConsistentCopyVisibility' and '@ExposedCopyVisibility' annotations.\n\nThis will become an error in language version 2.5. See https://youtrack.jetbrains.com/issue/KT-11914."
            )
        );
        assert_eq!(
            current.language.data_class_invisible_copy_usage_warning.as_deref(),
            Some(
                "This 'copy()' exposes the non-public primary constructor of a 'data class'. See the appropriate 'data class' documentation or contact the 'data class' author for migration guidance. This will become an error in language version 2.5. See https://youtrack.jetbrains.com/issue/KT-11914."
            )
        );
        assert_eq!(
            current
                .language
                .value_class_recursion_via_type_parameters_warning,
            Some(
                "Value class cannot be recursive. This will become an error in language version \
                 2.5. See https://youtrack.jetbrains.com/issue/KT-85848."
                    .to_string()
            )
        );
        assert_eq!(
            current.language.inapplicable_operator_modifier_warning,
            Some(
                "'operator' modifier is not applicable to function: must override 'equals()' in \
                 Any. This will become an error in language version 2.5. See \
                 https://youtrack.jetbrains.com/issue/KT-86143."
                    .to_string()
            )
        );
        assert_eq!(
            current
                .language
                .type_arguments_not_allowed_warning
                .as_deref(),
            type_arguments_not_allowed_warning
        );
        assert_eq!(
            current
                .language
                .explicit_type_arguments_in_property_access_warning
                .as_deref(),
            property_access_warning
        );
        assert_eq!(dynamic_warning(&current), expected_dynamic_warning);
    }

    #[test]
    fn sam_constructor_missing_dependency_follows_the_release_that_introduced_it() {
        let policy = |release, language| {
            let mut file = File::default();
            apply_file_features(
                &mut file,
                &LangFeatures::for_release(release, language, language),
            );
            file.language.sam_constructor_missing_dependency
        };
        assert_eq!(policy(KotlinVersion::V2_4_21, LanguageVersion::V2_4), None);
        assert_eq!(
            policy(KotlinVersion::V2_5_0, LanguageVersion::V2_5),
            Some(false)
        );
        assert_eq!(
            policy(KotlinVersion::V2_5_0, LanguageVersion::V2_6),
            Some(true)
        );
    }

    #[test]
    fn progressive_enforces_a_nested_positional_java_annotation_argument_at_language_2_5() {
        let mut features = LangFeatures::for_release(
            KotlinVersion::V2_5_0,
            LanguageVersion::V2_5,
            LanguageVersion::V2_5,
        );
        let progressive: Vec<String> = features
            .table()
            .progressive()
            .map(|feature| feature.name.clone())
            .collect();
        for name in &progressive {
            features.enable(name);
        }
        let mut file = File::default();
        apply_file_features(&mut file, &features);
        assert!(
            file.language
                .enforce_missing_named_arguments_on_java_annotation
        );
        assert!(file
            .language
            .positional_java_annotation_call_argument_warning
            .is_some());
    }

    #[test]
    fn a_nested_positional_java_annotation_argument_warns_until_its_feature_is_enforced() {
        let warning = "only named arguments are available for Java annotations. This will \
                       become an error in language version 2.6. See: \
                       https://youtrack.jetbrains.com/issue/KTLC-418";
        for (language, enforced) in [
            (LanguageVersion::V2_5, false),
            (LanguageVersion::V2_6, true),
        ] {
            let mut file = File::default();
            apply_file_features(
                &mut file,
                &LangFeatures::for_release(KotlinVersion::V2_5_0, language, language),
            );
            assert_eq!(
                file.language
                    .enforce_missing_named_arguments_on_java_annotation,
                enforced,
                "{language}"
            );
            assert_eq!(
                file.language
                    .positional_java_annotation_call_argument_warning
                    .as_deref(),
                Some(warning),
                "{language}"
            );
        }
        let mut older = File::default();
        apply_file_features(
            &mut older,
            &LangFeatures::for_release(
                KotlinVersion::V2_4_21,
                LanguageVersion::V2_4,
                LanguageVersion::V2_4,
            ),
        );
        assert!(
            !older
                .language
                .enforce_missing_named_arguments_on_java_annotation
        );
        assert_eq!(
            older
                .language
                .positional_java_annotation_call_argument_warning,
            None
        );
    }

    #[test]
    fn useless_type_arguments_follow_the_feature_spelling_of_the_release() {
        for (release, language, feature, error_version) in [
            (
                KotlinVersion::V2_4_21,
                LanguageVersion::V2_4,
                "ForbidUselessTypeArgumentsIn25",
                "2.5",
            ),
            (
                KotlinVersion::V2_5_0,
                LanguageVersion::V2_5,
                "ForbidUselessTypeArgumentsIn26",
                "2.6",
            ),
        ] {
            let mut features = LangFeatures::for_release(release, language, language);
            let mut file = File::default();
            apply_file_features(&mut file, &features);
            assert!(!file.language.forbid_useless_type_arguments, "{release}");
            assert!(
                file.language
                    .type_arguments_not_allowed_warning
                    .as_deref()
                    .is_some_and(|warning| warning.contains(error_version)),
                "{release}"
            );
            features.enable(feature);
            apply_file_features(&mut file, &features);
            assert!(file.language.forbid_useless_type_arguments, "{release}");
        }

        let mut file = File::default();
        apply_file_features(
            &mut file,
            &LangFeatures::for_release(
                KotlinVersion::V2_5_0,
                LanguageVersion::V2_6,
                LanguageVersion::V2_6,
            ),
        );
        assert!(file.language.forbid_useless_type_arguments);
    }

    #[test]
    fn a_javaclass_property_reference_warns_until_its_feature_is_forbidden() {
        let warning = "'::javaClass' returns a property reference and is error-prone. Use \
                       '.javaClass' or '::class.java' to access the Java class of the receiver. \
                       This will become an error in language version 2.6. See: \
                       https://youtrack.jetbrains.com/issue/KTLC-375";
        let mut before = File::default();
        apply_file_features(
            &mut before,
            &LangFeatures::for_release(
                KotlinVersion::V2_5_0,
                LanguageVersion::V2_5,
                LanguageVersion::V2_5,
            ),
        );
        assert!(!before.language.forbid_java_class_property_references);
        assert_eq!(
            before
                .language
                .java_class_property_reference_warning
                .as_deref(),
            Some(warning)
        );

        let mut at_since = File::default();
        apply_file_features(
            &mut at_since,
            &LangFeatures::for_release(
                KotlinVersion::V2_5_0,
                LanguageVersion::V2_6,
                LanguageVersion::V2_6,
            ),
        );
        assert!(at_since.language.forbid_java_class_property_references);

        let mut older = File::default();
        apply_file_features(
            &mut older,
            &LangFeatures::for_release(
                KotlinVersion::V2_4_21,
                LanguageVersion::V2_4,
                LanguageVersion::V2_4,
            ),
        );
        assert!(!older.language.forbid_java_class_property_references);
        assert_eq!(older.language.java_class_property_reference_warning, None);
    }

    #[test]
    fn subject_when_failure_follows_the_release_that_introduced_it() {
        let mut before = File::default();
        apply_file_features(
            &mut before,
            &LangFeatures::for_release(
                KotlinVersion::V2_4_21,
                LanguageVersion::V2_4,
                LanguageVersion::V2_4,
            ),
        );
        assert!(!before.language.no_when_branch_matched_with_subject);

        let mut rc = File::default();
        apply_file_features(
            &mut rc,
            &LangFeatures::for_release(
                KotlinVersion::V2_5_0,
                LanguageVersion::V2_5,
                LanguageVersion::V2_5,
            ),
        );
        assert!(rc.language.no_when_branch_matched_with_subject);
    }
}
