//! The language-feature policy a parsed file carries into later phases.
//!
//! Each field is projected once from the compilation's language features (see
//! `parser::file_features`), so parsing, checking and lowering read the same decision. A file
//! carries every feature decision here, in one value, rather than as fields of its own: a phase
//! that needs a new feature reads it from the policy it already holds.

/// One file's language-feature decisions.
#[derive(Default)]
pub struct FileLanguagePolicy {
    /// What this file's compilation reproduces of kotlinc: its reference release and the quirks of
    /// it the compilation fixes.
    pub reference: crate::kotlin_version::ReferenceProfile,
    /// `+ProhibitVarInJsModuleFile` makes invalid mutable JS module imports an error.
    pub prohibit_var_in_js_module_file: bool,
    /// The release's warning format before the prohibition takes effect.
    pub js_module_var_warning: Option<crate::features::DeprecationWarningFormat>,
    /// `+CallableReferencesToContextual`: a reference to a declaration with context parameters
    /// selects those arguments from the reference site and exposes only the value parameters.
    pub callable_references_to_contextual: bool,
    /// `+ProhibitCallableReferencesToStaticsWithTypeArgumentsOrNullMarkInLhs`: a callable
    /// reference whose left-hand side names a classifier may not carry type arguments or a `?`.
    pub prohibit_static_reference_lhs_qualifiers: bool,
    /// The experimental opt-in diagnostic for releases with an explicit compiler argument.
    pub contextual_reference_requires_opt_in: Option<String>,
    /// Reject callable imports whose immediate qualifier was written as a type alias.
    pub prohibit_typealias_callable_imports: bool,
    /// `+ReferencesToSyntheticJavaProperties`: a callable reference may select a property derived
    /// from a Java getter. Without it kotlinc reports the selected reference as unsupported.
    pub references_to_synthetic_java_properties: bool,
    /// `+ProperFieldAccessGenerationForFieldAccessShadowedByKotlinProperty`: an access that
    /// resolves to a Java field behind a hiding Kotlin property is accepted. Without it (every
    /// released language version) kotlinc reports it as `JAVA_FIELD_SHADOWED_BY_KOTLIN_PROPERTY`.
    pub proper_field_access_behind_kotlin_property: bool,
    /// The `assert(...)` mode `-Xassertions` / `// ASSERTIONS_MODE:` selects, or `None` for the
    /// platform's default (kotlinc's JVM default is `legacy`: an ordinary inline call).
    pub assertions: Option<crate::types::AssertionCompilation>,
    /// `+ExplicitContextArguments`: named context parameters may be supplied at a call site instead
    /// of being selected from the implicit receiver and lexical scope.
    pub explicit_context_arguments: bool,
    /// `+FunctionalTypeWithExtensionAsSupertype`: a function type with an extension receiver or
    /// context parameters may be a supertype.
    pub extension_function_supertypes: bool,
    /// `+ContextSensitiveResolutionUsingExpectedType`: an otherwise-unbound simple classifier or
    /// classifier value may be selected from the expected type's nested classifier hierarchy.
    pub context_sensitive_resolution_using_expected_type: bool,
    /// `+AllowAccessToProtectedFieldFromSuperCompanion`: a protected `const` or `@JvmField`
    /// property of a superclass's companion is a static field of the superclass, which a subclass
    /// may use. Without it only a `@JvmStatic` member is exposed.
    pub protected_super_companion_fields_exposed: bool,
    /// `+EnforceMissingNamedArgumentsOnJavaAnnotation`: a positional argument of a Java annotation
    /// written as a constructor call (a nested annotation argument) is an error, as it already is
    /// on a top-level annotation use.
    pub enforce_missing_named_arguments_on_java_annotation: bool,
    /// The warning text kotlinc reports for that argument while the feature is off; `None` when the
    /// release predates it and accepts the argument silently.
    pub positional_java_annotation_call_argument_warning: Option<String>,
    /// `+BareArrayClassLiteral`: permit builtin `Array` without explicit type arguments on the
    /// left of `::class`; semantic resolution supplies its star projection.
    pub bare_array_class_literal: bool,
    /// Treat a non-local return to an inferred expression body as an error.
    pub forbid_return_in_inferred_expression_body_edge_cases: bool,
    /// `+DnnTypeForUnboundedReifiedTypeParameters`: a class literal of a reified parameter
    /// represents its definitely non-null type.
    pub dnn_type_for_unbounded_reified_type_parameters: bool,
    /// `+ForbidArrayOfNothingInLhsOfClassLiteral`: a class literal of `Array<Nothing>` or
    /// `Array<Nothing?>` is an error rather than a warning.
    pub forbid_array_of_nothing_in_lhs_of_class_literal: bool,
    /// `+EnumEntries`: expose the synthetic classifier property `E.entries` on enum classes.
    pub enum_entries_enabled: bool,
    /// `-AllowSuperCallToJavaInterface -JvmDefaultEnableByDefault`: a Kotlin interface cannot call
    /// a JVM default member of a Java interface through `super`, which its compatibility
    /// (`$DefaultImpls`) mode has no way to forward.
    pub forbid_java_default_super_call: bool,
    /// The missing-feature diagnostic for collection literal declarations. Enabling the feature
    /// also accepts uses of `kotlin.ExperimentalCollectionLiteralsApi` without an opt-in.
    pub unsupported_collection_literals: Option<crate::diag::NamedMessage>,
    /// `+PrioritizedEnumEntries`: the synthetic enum property wins over a same-named companion
    /// declaration. With the legacy feature disabled, the companion rung is considered first.
    pub prioritized_enum_entries: bool,
    /// `-ImprovedResolutionInSecondaryConstructors`: a secondary constructor's header resolves a name
    /// against the class under construction first, so a member it cannot read yet is reported even when an
    /// enclosing scope has an applicable candidate.
    pub legacy_constructor_header_resolution: bool,
    /// `+LateinitVals` permits a read-only lateinit property with a default accessor.
    pub lateinit_vals: bool,
    /// Whether signed integer constant expressions may adapt to unsigned parameters explicitly
    /// marked with `kotlin.internal.ImplicitIntegerCoercion`.
    pub implicit_signed_to_unsigned_integer_conversion: bool,
    /// `+DataClassCopyRespectsConstructorVisibility` (`-Xconsistent-data-class-copy-visibility`):
    /// a data class's synthesized `copy`/`copy$default` take the primary constructor's visibility
    /// instead of being unconditionally public. Signature collection combines it with the per-class
    /// `kotlin.ConsistentCopyVisibility` / `kotlin.ExposedCopyVisibility` annotations.
    pub data_copy_respects_ctor_visibility: bool,
    /// Configured property-parameter annotation defaulting, projected once from language features.
    pub property_annotation_default_target_mode: crate::types::PropertyAnnotationDefaultTargetMode,
    /// `+UnitConversionsOnArbitraryExpressions`: a call argument whose function value returns
    /// non-`Unit` may be converted to a function type returning `Unit`.
    pub unit_conversions_on_arbitrary_expressions: bool,
    /// A `@kotlin.NumericClass` class converts to and from the builtin integers its annotation
    /// names (KT-87284). The annotation has no language feature: kotlinc gives it this meaning
    /// from release 2.5.0, so this is the release's, not the language version's, policy.
    pub numeric_class_conversions: bool,
    /// `-ImprovedCapturedTypeApproximationInInference`: the capture a supertype walk introduces
    /// (a capture read through its bound at another class) is approximated to its projections
    /// before it is related, so it is no longer the capture the rest of the call mentions.
    pub legacy_captured_type_approximation: bool,
    /// `+EagerLambdaAnalysis`: a lambda that does not discriminate applicable candidates by its
    /// shape is analyzed before the most specific candidate is chosen.
    pub eager_lambda_analysis: bool,
    /// `+ResolveTopLevelLambdasAsSyntheticCallArgument`: a lambda that is no call argument shares
    /// its returns' constraint system as a call argument does; without it each return is checked
    /// on its own.
    pub resolve_top_level_lambdas_as_synthetic_call_argument: bool,
    /// `+PreciseSimplificationToFlexibleLowerConstraint`: `Foo? <: T!` contributes the flexible
    /// non-null face `(Foo .. Foo?)` rather than the rigid nullable `Foo?`.
    pub precise_simplification_to_flexible_lower_constraint: bool,
    /// An empty intersection warning keeps its candidate in the low-priority applicability level.
    pub fix_applicability_of_empty_intersection: bool,
    /// An intersection of incompatible classes is an error when this feature is enabled.
    pub forbid_inferring_type_variables_into_empty_intersection: bool,
    /// `+AllowEagerSupertypeAccessibilityChecks`: a missing supertype found at a constructor call
    /// (or behind a dispatch receiver already reported) is an error rather than a warning.
    pub allow_eager_supertype_accessibility_checks: bool,
    /// `ForbidSamConstructorCallsWithMissingDependencySupertype` when the reference release has
    /// it. `None` on a release without the check. `Some(false)` warns at a SAM constructor or
    /// SAM conversion whose interface is missing a dependency supertype; `Some(true)` makes that
    /// an error.
    pub sam_constructor_missing_dependency: Option<bool>,
    /// Before Kotlin language level 2.4, a lambda implementation keeps the body's inferred result
    /// separately from the caller-facing function result. The checked FIR boundary records that
    /// semantic choice so a backend never needs its own language-version switch.
    pub lambda_implementation_uses_inferred_result: bool,
    /// Before Kotlin 2.5.0, a folded `KCallable.name` read still reads the bound value and discards
    /// it, unless that value is a `this` kotlinc names `<this>`. From 2.5.0 no plain read survives.
    pub name_read_keeps_bound_value_reads: bool,
    /// `+FullValueClasses` (boxed value classes with structural members) is enabled when this
    /// is `None`; otherwise it is the `UNSUPPORTED_FEATURE` such a declaration reports.
    pub unsupported_full_value_classes: Option<crate::diag::NamedMessage>,
    /// `+ExplicitInlineValueClassesSyntax`: `inline value class` declares an inline class.
    pub explicit_inline_value_classes: bool,
    /// `+AllowExpectValueClassesWithNoPrimaryConstructor`: an `expect value class` may omit its
    /// primary constructor; its `actual` fixes the representation.
    pub expect_value_classes_without_primary_constructor: bool,
    /// `+AllowSmartCastsOnValueClassUnderlyingProperties`: a value class's component declared in
    /// another module is a stable smart-cast subject.
    pub smart_cast_value_class_components: bool,
    /// `+ForbidValueClassRecursionViaTypeParameters`: a value class whose underlying type reaches
    /// itself through a type parameter's bound is an error rather than a deprecation warning.
    pub forbid_value_class_recursion_via_type_parameters: bool,
    /// The exact deprecation message selected by this compilation's reference release. Releases
    /// before the warning/error split leave this absent and report the construct as a plain error.
    pub value_class_recursion_via_type_parameters_warning: Option<String>,
    /// `ReportSubclassCantCallCompanionProtectedNonStaticWithGenerics`: a protected non-static
    /// member of a generic superclass's companion. `None` on a release without the feature, which
    /// does not report it.
    pub subclass_companion_protected_with_generics: Option<FeatureDeprecation>,
    /// `ForbidJvmSerializableLambdaOnInlinedFunctionLiterals`: `@JvmSerializableLambda` on an
    /// inlined function literal. `None` on a release or target without the feature.
    pub jvm_serializable_lambda_on_inlined_literals: Option<FeatureDeprecation>,
    /// Deprecation migrations selected at the language-feature boundary.
    pub deprecation_migrations: crate::features::DeprecationMigrations,
    /// `+ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects`: a non-overriding `operator fun
    /// equals` in an enum entry or anonymous object is an error rather than a deprecation warning.
    pub forbid_operator_equals_in_enum_entries_and_anonymous_objects: bool,
    /// `CheckOptInOnPureEnumEntries`: an enum entry without a written constructor call reports the
    /// opt-in requirement of the constructor it selects as an error rather than a warning.
    pub check_opt_in_on_pure_enum_entries: bool,
    /// Exact per-compilation warning text for that transition. Releases before the diagnostic split
    /// leave this absent and report the construct as an ordinary error.
    pub inapplicable_operator_modifier_warning: Option<String>,
    /// `+ForbidNonTopLevelEagerInitialization`: invalid uses of `@EagerInitialization` are errors.
    pub forbid_non_top_level_eager_initialization: bool,
    /// The migration warning for invalid uses, when it exists in the selected release.
    pub inapplicable_eager_initialization_warning: Option<String>,
    /// `+NormalizeNaNValuesInConstContext`: every NaN a compile-time constant evaluates to is the
    /// canonical NaN of its type, whatever sign and payload the arithmetic produced.
    pub normalize_nan_in_const_context: bool,
    /// `+NoWhenBranchMatchedExceptionWithMessage`: an exhaustive subject `when` without an `else`
    /// fails through `kotlin.internal.throwNoWhenBranchMatchedException(subject)`.
    pub no_when_branch_matched_with_subject: bool,
    /// `+IntrinsicConstEvaluation`: a constant context (an annotation argument, a `const val`)
    /// also evaluates the intrinsic-const reads it otherwise rejects, such as an entry's `name`.
    pub intrinsic_const_evaluation: bool,
    /// The return value checker mode in effect (`-Xreturn-value-checker`, else the language
    /// version's default).
    pub return_value_checker: crate::features::ReturnValueCheckerMode,
    /// `+ReturnValueCheckerIsStable`: the ignorability annotations are accepted whatever the
    /// checker mode, as the checker is no longer experimental.
    pub return_value_checker_is_stable: bool,
    /// `+StrictEquals`: recognize a declared equality bound in this source's checker.
    pub strict_equality: bool,
    /// `+StrictEqualsForStructuralClasses`: warn about incompatible structural operands.
    pub strict_equality_for_structural_classes: bool,
    /// The reference's feature diagnostic for using `@EqualityBound` without `StrictEquals`.
    pub unsupported_strict_equality: Option<crate::diag::NamedMessage>,
    /// `+StrictEquals` on a release with strict equality for structural classes: the generated
    /// `equals` of a data or value class is bound to its own class, so an equality that holds
    /// proves the other operand has that class.
    pub structural_equality_bound: bool,
    /// The separate `CompanionBlocks` feature checks properties of a companion block as static.
    /// The earlier combined feature checks them as members of the surrounding classifier.
    pub companion_blocks_use_static_members: bool,
    /// Whether a collection literal can resolve `of` in its classifier's associated scope.
    pub companion_blocks: bool,
    /// `+CompanionExtensions` (or the combined `+CompanionBlocksAndExtensions`): a written
    /// `companion fun/val C.name` is named through `C`. A file that turned the feature off cannot
    /// name one, whichever file or dependency declared it.
    pub companion_extensions: bool,
    /// `+CustomEqualsInValueClasses`: permit the typed `equals(Self)` convention in a value class
    /// whose selected representation is inline rather than full/boxed.
    pub custom_equals_in_value_classes: bool,
    /// `+ForbidUpperBoundsViolationOnTypeOperatorAndParameterBounds`: the outermost application of
    /// a type operator's target and of a callable's type-parameter bound is bound-checked too.
    pub forbid_upper_bounds_violation_on_type_operator_and_parameter_bounds: bool,
    /// `DontIgnoreUpperBoundViolatedOnImplicitArguments`: bound violations in nested alias
    /// expansions whose argument has no written source are errors.
    pub enforce_implicit_argument_upper_bounds: bool,
    /// `+ForbidUselessTypeArgumentsIn25`: type arguments that select nothing (on a qualifier reaching
    /// a static member, …) are errors rather than deprecation warnings.
    pub forbid_useless_type_arguments: bool,
    /// Release-owned warning formatting for class-literal diagnostics whose declaration-specific
    /// leading message is known only after classifier selection.
    pub useless_type_arguments_warning_format: Option<crate::features::DeprecationWarningFormat>,
    /// `+ForbidAnnotationsTypeArgumentsAndParenthesesForPackageQualifier`: an annotated or
    /// type-argument segment cannot name a package, and a parenthesized package qualifier is an
    /// error rather than a deprecation warning.
    pub forbid_package_qualifier_forms: bool,
    /// Exact warning text for a parenthesized package qualifier before that transition; `None` for
    /// a release without it.
    pub parenthesized_package_qualifier_warning: Option<String>,
    /// Exact warning text for type arguments on an earlier package segment before that
    /// transition; `None` for a release without it.
    pub package_qualifier_type_arguments_warning: Option<String>,
    /// Exact per-compilation warning text for the useless-type-argument transition.
    pub type_arguments_not_allowed_warning: Option<String>,
    /// Exact warning text when the same transition applies to a standalone singleton value.
    pub explicit_type_arguments_in_property_access_warning: Option<String>,
    /// `+ForbidJavaClassPropertyReferences`: a reference to the stdlib `javaClass` extension
    /// property is an error rather than a deprecation warning.
    pub forbid_java_class_property_references: bool,
    /// Exact warning text for that reference before the transition; `None` for a release that
    /// predates the diagnostic, which reports nothing.
    pub java_class_property_reference_warning: Option<String>,
    /// `+ErrorAboutDataClassCopyVisibilityChange`: a `data class` whose generated `copy()` exposes its
    /// non-public primary constructor, and a use of that `copy()`, are errors rather than warnings.
    pub error_about_data_class_copy_visibility_change: bool,
    /// Exact per-compilation deprecation text for the non-public-constructor declaration warning.
    pub data_class_copy_visibility_change_warning: Option<String>,
    /// Exact per-compilation deprecation text for an inaccessible generated `copy()` usage warning.
    pub data_class_invisible_copy_usage_warning: Option<String>,
    /// `+ReportTypeVarianceConflictsInDnnAndFlexible`: the class variance checker also walks a
    /// definitely-non-null type and a flexible (platform) type. Without it those types are skipped.
    pub report_type_variance_conflicts_in_dnn_and_flexible: bool,
    /// The language features deciding which reified type arguments are reported, and how.
    pub reified_type_arguments: crate::features::ReifiedTypeArgumentFeatures,
    /// `+JvmSupportRecursiveTypeOf`: permit reflective descriptions of non-reified type
    /// parameters whose declared upper bounds contain a cycle.
    pub recursive_type_of: bool,
    /// `+ForbidExposingLessVisibleTypesInInline`: a private class reaching a non-private inline
    /// body through a private inline one is an error rather than a warning.
    pub forbid_private_type_exposed_by_inline: bool,
    /// The release's formatting for that warning.
    pub private_type_exposed_by_inline_warning_format:
        Option<crate::features::DeprecationWarningFormat>,
    /// `-api-version`: a declaration whose `@SinceKotlin` is newer is reported at each use.
    pub api_version: crate::language_version::LanguageVersion,
    /// Opt-in markers accepted module-wide (`-opt-in`), as dotted fully qualified names.
    pub opted_in_markers: Vec<String>,
}

/// One construct a language feature turns from a warning into an error: the feature's state in
/// this compilation and the warning text its release selects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureDeprecation {
    /// The feature is on, so the construct is an error.
    pub forbidden: bool,
    /// The warning's text, with kotlinc's migration suffix; `None` when the release predates the
    /// split diagnostic and reports a plain error.
    pub warning: Option<String>,
}
