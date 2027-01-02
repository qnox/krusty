//! Diagnostic text that Kotlin reference releases have spelled differently.
//!
//! A user comparing krusty with their own kotlinc must see that kotlinc's words. A call site asks
//! this module rather than writing the text inline, so a reference release that rewords one of
//! these diagnostics changes one function here, not strings across the resolver.
//!
//! Each function names the kotlinc diagnostic it renders: kotlinc's CLI rendering, the message
//! template with its first letter lowered.

use crate::diag::{names, NamedMessage};
use crate::kotlin_version::{KotlinVersion, ReferenceProfile};

/// The message shared by the warning and error for an invalid initialization annotation.
pub(crate) const INAPPLICABLE_EAGER_INITIALIZATION: &str =
    "'@EagerInitialization' is only applicable to a top-level property with an initializer.";

/// The platform as the module names of `NO_ACTUAL_FOR_EXPECT` and `AMBIGUOUS_ACTUALS` spell it.
/// Kotlin 2.5 uses one display name for both Wasm targets.
fn platform_display(
    names_origin: bool,
    target: crate::compilation_target::CompilationTarget,
) -> &'static str {
    use crate::compilation_target::CompilationTarget;

    match target {
        CompilationTarget::Jvm => "JVM",
        CompilationTarget::Js => "JS",
        CompilationTarget::Native => "Native",
        CompilationTarget::WasmJs | CompilationTarget::WasmWasi if names_origin => "Wasm",
        CompilationTarget::WasmJs => "wasm-js",
        CompilationTarget::WasmWasi => "wasm-wasi",
    }
}

/// Why an `expect` classifier and its `actual` are incompatible when they declare a different number
/// of type parameters.
pub(crate) const CLASS_TYPE_PARAMETER_COUNT_REASON: &str =
    "the number of type parameters is different";

/// One side of an expect/actual pair as kotlinc's IR actualizer names it: Kotlin 2.5 qualifies the
/// declaration and says which module it comes from, Kotlin 2.4 names the declaration alone.
fn actualizer_symbol(
    role: &str,
    name: &str,
    package: Option<crate::types::TypeName>,
    module: &str,
    reference: ReferenceProfile,
    target: crate::compilation_target::CompilationTarget,
) -> String {
    if !reference.at_least(KotlinVersion::V2_5_0) {
        return format!("'{role}' declaration '{name}'");
    }
    let platform = platform_display(true, target);
    let qualified = package
        .filter(|&package| package != crate::types::TypeName::ROOT)
        .map_or(std::borrow::Cow::Borrowed(name), |package| {
            std::borrow::Cow::Owned(format!("{}.{name}", package.render().replace('/', ".")))
        });
    format!("'{role}' declaration '{qualified}' from '<{module}> for {platform}'")
}

/// The two declarations `EXPECT_ACTUAL_IR_INCOMPATIBILITY` is about, with the modules each is in.
pub(crate) struct IrIncompatiblePair<'a> {
    pub(crate) name: &'a str,
    pub(crate) package: Option<crate::types::TypeName>,
    pub(crate) expect_module: &'a str,
    pub(crate) actual_module: &'a str,
}

/// `EXPECT_ACTUAL_IR_INCOMPATIBILITY`, which kotlinc's IR actualizer reports for an `expect` whose
/// `actual` it rejects. The text follows the actualizer's own template, with each declaration
/// rendered as it renders the symbols of `NO_ACTUAL_FOR_EXPECT`.
pub(crate) fn expect_actual_ir_incompatibility(
    reference: ReferenceProfile,
    pair: &IrIncompatiblePair<'_>,
    reason: &str,
    target: crate::compilation_target::CompilationTarget,
) -> String {
    let render =
        |role, module| actualizer_symbol(role, pair.name, pair.package, module, reference, target);
    format!(
        "The following declarations are incompatible.\n  {}\n  {}\n  reason: {reason}",
        render("expect", pair.expect_module),
        render("actual", pair.actual_module),
    )
}

/// Why an `expect` classifier and its `actual` are incompatible when the `actual` leaves some
/// `expect` member without an implementation.
pub(crate) const CLASS_SCOPES_REASON: &str = "some 'expect' members have no 'actual' ones";

/// The name and the reason text of a pair that differs only in a way kotlinc checks after pairing.
pub(crate) fn weak_incompatibility(
    reason: crate::fir::WeakIncompatibility,
) -> (crate::diag::DiagnosticName, String) {
    use crate::fir::WeakIncompatibility::{
        Modality, ParameterNames, PropertyKind, ReturnType, Visibility,
    };
    match reason {
        Modality { expect, actual } => {
            let word = |modality| match modality {
                crate::fir::CallableModality::Final => "final",
                crate::fir::CallableModality::Open => "open",
                crate::fir::CallableModality::Abstract => "abstract",
            };
            (
                crate::diag::names::EXPECT_ACTUAL_INCOMPATIBLE_MODALITY,
                format!(
                    "the modalities are different ('{}' vs '{}')",
                    word(expect),
                    word(actual)
                ),
            )
        }
        ParameterNames => (
            crate::diag::names::EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES,
            "the parameter names are different".to_string(),
        ),
        PropertyKind => (
            crate::diag::names::EXPECT_ACTUAL_INCOMPATIBLE_PROPERTY_KIND,
            "the property kinds are different (val vs var)".to_string(),
        ),
        ReturnType => (
            crate::diag::names::EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE,
            "the return types are different".to_string(),
        ),
        Visibility => (
            crate::diag::names::EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY,
            "the visibilities are different".to_string(),
        ),
    }
}

/// `EXPECT_ACTUAL_IR_MISMATCH`, which kotlinc's IR actualizer reports for an `expect` callable whose
/// same-named `actual` cannot be its counterpart at all. The text follows the actualizer's own
/// template, with each declaration rendered as it renders the symbols of `NO_ACTUAL_FOR_EXPECT`.
pub(crate) fn expect_actual_ir_mismatch(
    reference: ReferenceProfile,
    pair: &IrIncompatiblePair<'_>,
    reason: &str,
    target: crate::compilation_target::CompilationTarget,
) -> String {
    let render =
        |role, module| actualizer_symbol(role, pair.name, pair.package, module, reference, target);
    format!(
        "The {} doesn't match the {} because {reason}.",
        render("expect", pair.expect_module),
        render("actual", pair.actual_module),
    )
}

/// A member's name as the IR actualizer's diagnostics spell it: Kotlin 2.5 qualifies it by its owner
/// (the package is added where the message names it), Kotlin 2.4 names the member alone.
pub(crate) fn member_display(
    reference: ReferenceProfile,
    owner: Option<&str>,
    member: &str,
) -> String {
    match owner.filter(|_| reference.at_least(KotlinVersion::V2_5_0)) {
        Some(owner) => format!("{owner}.{member}"),
        None => member.to_string(),
    }
}

/// An `expect` member named the way kotlinc names it in `AMBIGUOUS_ACTUALS`.
pub(crate) struct AmbiguousExpectName<'a> {
    pub(crate) package: Option<crate::types::TypeName>,
    pub(crate) owner: Option<&'a str>,
    pub(crate) member: &'a str,
}

/// `AMBIGUOUS_ACTUALS` from IR actualization. Kotlin 2.5 qualifies the member from its package,
/// says where the `expect` is declared and lists the modules of the competing `actual`s; 2.4 names
/// the member alone and the module that declares the `expect`.
pub(crate) fn ambiguous_actuals(
    reference: ReferenceProfile,
    name: &AmbiguousExpectName<'_>,
    declaration_module: &str,
    actual_module: &str,
    target: crate::compilation_target::CompilationTarget,
) -> String {
    let names_origin = reference.at_least(KotlinVersion::V2_5_0);
    let platform = platform_display(names_origin, target);
    if names_origin {
        let mut qualified = String::new();
        if let Some(package) = name
            .package
            .filter(|&package| package != crate::types::TypeName::ROOT)
        {
            qualified.push_str(&package.render().replace('/', "."));
            qualified.push('.');
        }
        if let Some(owner) = name.owner {
            qualified.push_str(owner);
            qualified.push('.');
        }
        qualified.push_str(name.member);
        format!(
            "The 'expect' declaration '{qualified}' from '<{declaration_module}> for {platform}' \
             has several compatible 'actual' declarations in module(s): \
             <{actual_module}> for {platform}."
        )
    } else {
        format!(
            "The 'expect' declaration '{}' has several compatible 'actual' declarations in \
             module '<{declaration_module}> for {platform}'.",
            name.member
        )
    }
}

/// `NO_ACTUAL_FOR_EXPECT` from IR actualization. Kotlin 2.5 qualifies the declaration name,
/// names the two modules separately, and uses one display name for both Wasm targets.
pub fn no_actual_for_expect(
    reference: ReferenceProfile,
    name: &str,
    package: Option<crate::types::TypeName>,
    declaration_module: &str,
    compilation_module: &str,
    target: crate::compilation_target::CompilationTarget,
) -> String {
    let names_origin = reference.at_least(KotlinVersion::V2_5_0);
    let platform = platform_display(names_origin, target);
    if names_origin {
        let name = package
            .filter(|&package| package != crate::types::TypeName::ROOT)
            .map_or(std::borrow::Cow::Borrowed(name), |package| {
                std::borrow::Cow::Owned(format!("{}.{name}", package.render().replace('/', ".")))
            });
        format!(
            "The 'expect' declaration '{name}' from '<{declaration_module}> for {platform}' has no \
             'actual' declaration in module '<{compilation_module}> for {platform}'."
        )
    } else {
        format!(
            "The 'expect' declaration '{name}' has no 'actual' declaration in module \
             '<{declaration_module}> for {platform}'."
        )
    }
}

/// `ACTUAL_WITHOUT_EXPECT`, with its platform-incompatibility suffix already rendered by the
/// caller; `listing` is empty or starts with its own line break.
pub fn actual_without_expect(rendered: &str, listing: &str) -> String {
    format!("'{rendered}' has no corresponding 'expect' declaration{listing}")
}

/// The `EXPECT_ACTUAL_INCOMPATIBLE_*` family: an `expect` and an `actual` the reference compiler
/// considers counterparts that disagree. `reason` is the measured sentence for the disagreement.
pub fn expect_actual_incompatible(expect: &str, actual: &str, reason: &str) -> String {
    format!(
        "The 'expect' and the 'actual' declarations are incompatible.\n  \
         expect: {expect}\n  actual: {actual}\n  reason: {reason}"
    )
}

/// `NO_ACTUAL_CLASS_MEMBER_FOR_EXPECTED_CLASS`; `listing` starts with its own line break.
pub fn no_actual_class_members(rendered: &str, listing: &str) -> String {
    format!("'{rendered}' has no corresponding members for 'expect' class members:{listing}")
}

/// `EXPECTED_DECLARATION_WITH_BODY`.
pub fn expected_declaration_with_body() -> &'static str {
    "'expect' declaration cannot have a body."
}

/// `EXPECTED_PROPERTY_INITIALIZER`.
pub fn expected_property_initializer() -> &'static str {
    "'expect' property cannot have an initializer."
}

/// `EXPECTED_DELEGATED_PROPERTY`.
pub fn expected_delegated_property() -> &'static str {
    "'expect' property cannot be delegated."
}

/// The checked reason an application of `@JvmField` is invalid.
pub(crate) enum InapplicableJvmField {
    ValueClassType,
    InterfaceCompanion,
    MultifileTopLevelProperty,
}

/// `CONTRACT_NOT_ALLOWED`: `reason` says where a contract is not allowed.
pub(crate) fn contract_not_allowed(reason: &str) -> NamedMessage {
    NamedMessage {
        name: names::CONTRACT_NOT_ALLOWED,
        message: reason.to_string(),
    }
}

/// `ERROR_IN_CONTRACT_DESCRIPTION` for one finding of the description.
pub(crate) fn error_in_contract_description(finding: &str) -> NamedMessage {
    NamedMessage {
        name: names::ERROR_IN_CONTRACT_DESCRIPTION,
        message: format!("error in contract description: {finding}"),
    }
}

/// `NO_CONTEXT_ARGUMENT` for the context parameter written `parameter`.
pub(crate) fn no_context_argument(parameter: &str) -> NamedMessage {
    NamedMessage {
        name: names::NO_CONTEXT_ARGUMENT,
        message: format!("No context argument for '{parameter}' found."),
    }
}

/// `NOT_YET_SUPPORTED_IN_INLINE` for a function declared inside an `inline` body.
pub(crate) fn local_function_in_inline() -> NamedMessage {
    NamedMessage {
        name: names::NOT_YET_SUPPORTED_IN_INLINE,
        message: "Local functions are not yet supported in inline functions.".to_owned(),
    }
}

/// `NOT_YET_SUPPORTED_IN_INLINE` for a class declared inside an `inline` body.
pub(crate) fn local_class_in_inline() -> NamedMessage {
    NamedMessage {
        name: names::NOT_YET_SUPPORTED_IN_INLINE,
        message: "Local classes are not yet supported in inline functions.".to_owned(),
    }
}

/// `INAPPLICABLE_JVM_FIELD`. Kotlin 2.5 quotes annotation names and rewords some reasons.
pub(crate) fn inapplicable_jvm_field(
    reference: ReferenceProfile,
    reason: InapplicableJvmField,
) -> NamedMessage {
    use InapplicableJvmField::{InterfaceCompanion, MultifileTopLevelProperty, ValueClassType};

    let message = match (reason, reference.at_least(KotlinVersion::V2_5_0)) {
        (ValueClassType, false) => {
            "JvmField cannot be applied to a property of a value class type."
        }
        (ValueClassType, true) => {
            "'@JvmField' cannot be applied to a property of a value class type."
        }
        (InterfaceCompanion, false) => {
            "JvmField could be applied only if all interface companion \
            properties are 'public final val' with '@JvmField' annotation."
        }
        (InterfaceCompanion, true) => {
            "'@JvmField' can only be applied if all interface companion \
            properties are 'public final val' annotated with '@JvmField'."
        }
        (MultifileTopLevelProperty, false) => {
            "JvmField cannot be applied to top level property of \
            a file annotated with JvmMultifileClass."
        }
        (MultifileTopLevelProperty, true) => {
            "'@JvmField' cannot be applied to a top level property \
            of a file annotated with 'JvmMultifileClass'."
        }
    };
    NamedMessage {
        name: names::INAPPLICABLE_JVM_FIELD,
        message: message.to_string(),
    }
}

/// `UNRESOLVED_REFERENCE_WRONG_RECEIVER`: a candidate rejected by its receiver type alone.
/// Kotlin 2.5 also names the actual receiver type.
pub fn unresolved_reference_wrong_receiver(
    reference: ReferenceProfile,
    candidate: &str,
    actual_receiver: &str,
) -> NamedMessage {
    let mut message =
        format!("Candidate '{candidate}' is inapplicable because of a receiver type mismatch.");
    if reference.at_least(KotlinVersion::V2_5_0) {
        use std::fmt::Write as _;
        let _ = write!(message, " Actual receiver type is '{actual_receiver}'.");
    }
    NamedMessage {
        name: names::UNRESOLVED_REFERENCE_WRONG_RECEIVER,
        message,
    }
}

/// `INAPPLICABLE_CANDIDATE`: the one candidate a call or reference selects, rejected by its
/// arguments or type arguments.
pub fn inapplicable_candidate(candidate: &str) -> NamedMessage {
    NamedMessage {
        name: names::INAPPLICABLE_CANDIDATE,
        message: format!("Inapplicable candidate(s): {candidate}"),
    }
}

/// Where kotlinc found a type argument outside its bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundViolationSite {
    Application,
    TypealiasExpansion,
    ImplicitTypealiasExpansionWarning,
}

/// `UPPER_BOUND_VIOLATED` or `UPPER_BOUND_VIOLATED_IN_TYPEALIAS_EXPANSION`: a type argument that
/// is not a subtype of its parameter's bound. `parameter` is the parameter with its owner,
/// `T (of class Box<T : Number>)`.
pub fn upper_bound_violated(
    site: BoundViolationSite,
    parameter: &str,
    bound: &str,
    actual: &str,
) -> NamedMessage {
    NamedMessage {
        name: match site {
            BoundViolationSite::Application => names::UPPER_BOUND_VIOLATED,
            BoundViolationSite::TypealiasExpansion => {
                names::UPPER_BOUND_VIOLATED_IN_TYPEALIAS_EXPANSION
            }
            BoundViolationSite::ImplicitTypealiasExpansionWarning => {
                names::UPPER_BOUND_VIOLATED_IN_TYPEALIAS_EXPANSION_DEPRECATION_WARNING
            }
        },
        message: format!(
            "Type argument is not within its bounds: type parameter '{parameter}' must be \
             subtype of '{bound}', but actual: '{actual}'.{}",
            if site == BoundViolationSite::ImplicitTypealiasExpansionWarning {
                " This will become an error in future releases."
            } else {
                ""
            }
        ),
    }
}

/// `FUNCTION_EXPECTED`: a zero-argument function used where a value is required.
pub fn function_invocation_expected(name: &str) -> NamedMessage {
    NamedMessage {
        name: names::FUNCTION_EXPECTED,
        message: format!("Function invocation '{name}()' expected."),
    }
}

/// `UNRESOLVED_REFERENCE` for a name kotlinc resolves without a receiver type to report.
pub fn unresolved_reference(name: &str) -> NamedMessage {
    NamedMessage {
        name: names::UNRESOLVED_REFERENCE,
        message: format!("Unresolved reference '{name}'."),
    }
}

/// The name an `UNRESOLVED_REFERENCE` message reports, the inverse of [`unresolved_reference`] and
/// [`unresolved_reference_on`], which format it. kotlinc's rendering of the error type such a
/// reference leaves behind (`??? (Unresolved name: x)`) names it.
pub(crate) fn unresolved_reference_subject(message: &str) -> Option<&str> {
    let rest = message.strip_prefix("Unresolved reference '")?;
    rest.split_once('\'').map(|(name, _)| name)
}

/// The report for a type reference whose `segment` bound to no classifier: the `_` placeholder is
/// `PLACEHOLDER_PROJECTION_IN_TYPEREF` (inference has no meaning in a type reference), any other
/// spelling is `UNRESOLVED_REFERENCE`.
pub(crate) fn unresolved_type_reference(segment: &str) -> NamedMessage {
    if segment == "_" {
        return NamedMessage {
            name: names::PLACEHOLDER_PROJECTION_IN_TYPEREF,
            message: "Type argument inference is not supported in type references.".to_string(),
        };
    }
    unresolved_reference(segment)
}

/// `ARGUMENT_TYPE_MISMATCH`: an argument of type `actual` passed where `expected` is declared.
pub fn argument_type_mismatch(actual: &str, expected: &str) -> NamedMessage {
    NamedMessage {
        name: names::ARGUMENT_TYPE_MISMATCH,
        message: format!(
            "Argument type mismatch: actual type is '{actual}', but '{expected}' was expected."
        ),
    }
}

/// `CANNOT_INFER_PARAMETER_TYPE`: a call's type parameter that inference left without a type.
pub fn cannot_infer_parameter_type(type_parameter: &str) -> NamedMessage {
    NamedMessage {
        name: names::CANNOT_INFER_PARAMETER_TYPE,
        message: format!(
            "Cannot infer type for type parameter '{type_parameter}'. Specify it explicitly."
        ),
    }
}

/// `TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR`: an `@OnlyInputTypes` type parameter solved to a type
/// no input of the call has.
pub fn type_inference_only_input_types(type_parameter: &str) -> NamedMessage {
    NamedMessage {
        name: names::TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR,
        message: format!(
            "Type inference failed. The value of the type parameter '{type_parameter}' must be mentioned in input types (argument types, receiver type, or expected type). Try to specify it explicitly."
        ),
    }
}

/// `ABSTRACT_SUPER_CALL`: `super.f()` where every `f` on that supertype is abstract.
pub fn abstract_super_call() -> NamedMessage {
    NamedMessage {
        name: names::ABSTRACT_SUPER_CALL,
        message: "Abstract member cannot be accessed directly.".to_string(),
    }
}

/// `INTERFACE_CANT_CALL_DEFAULT_METHOD_VIA_SUPER`: a Kotlin interface's `super.f()` that selects a
/// JVM default member of a Java interface, with the language feature and `-jvm-default` mode that
/// would allow it both off.
pub(crate) fn interface_cant_call_default_method_via_super() -> NamedMessage {
    NamedMessage {
        name: names::INTERFACE_CANT_CALL_DEFAULT_METHOD_VIA_SUPER,
        message: "Calling JVM-default members via super is supported only in Kotlin 2.1 and later, or with -jvm-default=enable/no-compatibility.".to_string(),
    }
}

/// `DSL_SCOPE_VIOLATION`: a call or read that binds an implicit receiver a nearer receiver of the
/// same `@DslMarker` shadows. `symbol` is the rendered declaration it selected.
pub(crate) fn dsl_scope_violation(symbol: &str) -> NamedMessage {
    NamedMessage {
        name: names::DSL_SCOPE_VIOLATION,
        message: format!(
            "'{symbol}' cannot be called in this context with an implicit receiver. Use an explicit receiver if necessary."
        ),
    }
}

/// `INSTANCE_ACCESS_BEFORE_SUPER_CALL`: a read of `this`, or of a member through it, in a
/// constructor header before the supertype constructor has run.
pub(crate) fn instance_access_before_super_call() -> NamedMessage {
    NamedMessage {
        name: names::INSTANCE_ACCESS_BEFORE_SUPER_CALL,
        message: "Cannot access '<this>' before the instance has been initialized.".to_string(),
    }
}

/// `RETURN_NOT_ALLOWED`: a `return` that would leave a frame it may not, such as one from a lambda
/// that is not inlined into the function around it.
pub(crate) fn return_not_allowed() -> NamedMessage {
    NamedMessage {
        name: names::RETURN_NOT_ALLOWED,
        message: "'return' is prohibited here.".to_string(),
    }
}

/// `UNRESOLVED_LABEL`: a `return@label` or `this@label` whose label names no enclosing lambda or
/// receiver.
pub(crate) fn unresolved_label() -> NamedMessage {
    NamedMessage {
        name: names::UNRESOLVED_LABEL,
        message: "Unresolved label.".to_string(),
    }
}

/// `NO_TYPE_ARGUMENTS_ON_RHS`: a bare generic type on the right of `is` or `as` whose arguments the
/// operand's type does not give. `starred` is the type applied to star projections.
pub(crate) fn no_type_arguments_on_rhs(count: usize, starred: &str) -> NamedMessage {
    let expected = if count == 1 {
        "One type argument".to_string()
    } else {
        format!("{count} type arguments")
    };
    NamedMessage {
        name: names::NO_TYPE_ARGUMENTS_ON_RHS,
        message: format!(
            "{expected} expected. Use '{starred}' if you do not intend to pass type arguments."
        ),
    }
}

/// `RETURN_FOR_BUILT_IN_SUSPEND`: a `return@suspend` that leaves a lambda through the implicit label
/// of the built-in `suspend` call it is passed to.
pub(crate) fn return_for_built_in_suspend() -> NamedMessage {
    NamedMessage {
        name: names::RETURN_FOR_BUILT_IN_SUSPEND,
        message: "Using implicit label for this lambda is prohibited.".to_string(),
    }
}

/// `MODIFIER_FORM_FOR_NON_BUILT_IN_SUSPEND`: a call named `suspend` that is not the built-in one,
/// written as `suspend { … }`, which the modifier form takes over.
pub(crate) fn modifier_form_for_non_built_in_suspend() -> NamedMessage {
    NamedMessage {
        name: names::MODIFIER_FORM_FOR_NON_BUILT_IN_SUSPEND,
        message: "Calls in the form of 'suspend {}' are deprecated because 'suspend' in this \
                  context will have the meaning of a modifier. Surround the lambda with \
                  parentheses: 'suspend({ ... })'."
            .to_string(),
    }
}

/// `NON_MODIFIER_FORM_FOR_BUILT_IN_SUSPEND`: the built-in `suspend` written in any form but the
/// bare `suspend { … }`.
pub(crate) fn non_modifier_form_for_built_in_suspend() -> NamedMessage {
    NamedMessage {
        name: names::NON_MODIFIER_FORM_FOR_BUILT_IN_SUSPEND,
        message: "'suspend' function can only be called in the form of a modifier of a lambda: \
                  suspend { ... }."
            .to_string(),
    }
}

/// `UNDERSCORE_IS_RESERVED`: a declaration named with underscores only and without back-ticks.
pub(crate) fn underscore_is_reserved() -> NamedMessage {
    NamedMessage {
        name: names::UNDERSCORE_IS_RESERVED,
        message: "Names _, __, ___, ... are reserved in Kotlin.".to_string(),
    }
}

/// `UNDERSCORE_USAGE_WITHOUT_BACKTICKS`: a use of an underscore-only name written without back-ticks.
pub(crate) fn underscore_usage_without_backticks() -> NamedMessage {
    NamedMessage {
        name: names::UNDERSCORE_USAGE_WITHOUT_BACKTICKS,
        message: "Names _, __, ___, ... can only be used in back-ticks (`_`, `__`, `___`, ...)."
            .to_string(),
    }
}

/// `CANNOT_CHECK_FOR_ERASED`: a runtime type test whose target's arguments the operand's type does
/// not prove.
pub(crate) fn cannot_check_for_erased(rendered: &str) -> NamedMessage {
    NamedMessage {
        name: names::CANNOT_CHECK_FOR_ERASED,
        message: format!("Cannot check for instance of erased type '{rendered}'."),
    }
}

/// `NO_VALUE_FOR_PARAMETER`: a call that passes no argument to a parameter without a default.
pub fn no_value_for_parameter(parameter: &str) -> NamedMessage {
    NamedMessage {
        name: names::NO_VALUE_FOR_PARAMETER,
        message: format!("No value passed for parameter '{parameter}'."),
    }
}

/// `TOO_MANY_ARGUMENTS`: a call with more arguments than the callee `declaration` declares.
pub fn too_many_arguments(declaration: &str) -> NamedMessage {
    NamedMessage {
        name: names::TOO_MANY_ARGUMENTS,
        message: format!("Too many arguments for '{declaration}'."),
    }
}

/// `NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY`: a block-body function with a result type whose body
/// can reach its end.
pub(crate) fn no_return_in_function_with_block_body() -> NamedMessage {
    NamedMessage {
        name: names::NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY,
        message: "Missing return statement.".to_string(),
    }
}

/// `NO_ELSE_IN_WHEN`: a `when` used as a value that no branch set covers. `missing` lists the
/// branches the subject's type still needs, or is empty or absent where only `else` can cover it.
pub(crate) fn no_else_in_when(missing: Option<Vec<String>>) -> NamedMessage {
    let message = match missing.filter(|branches| !branches.is_empty()) {
        None => "'when' expression must be exhaustive. Add an 'else' branch.".to_string(),
        Some(missing) => {
            let branches = missing
                .iter()
                .map(|branch| format!("'{branch}'"))
                .collect::<Vec<_>>()
                .join(", ");
            let noun = if missing.len() == 1 {
                "branch"
            } else {
                "branches"
            };
            format!(
                "'when' expression must be exhaustive. Add the {branches} {noun} or an 'else' branch."
            )
        }
    };
    NamedMessage {
        name: names::NO_ELSE_IN_WHEN,
        message,
    }
}

/// `UNINITIALIZED_VARIABLE`: a read of a local that no path has definitely assigned yet.
pub fn uninitialized_variable(name: &str) -> NamedMessage {
    NamedMessage {
        name: names::UNINITIALIZED_VARIABLE,
        message: format!("Variable '{name}' must be initialized."),
    }
}

/// `OVERLOAD_RESOLUTION_AMBIGUITY`: equally specific candidates, each rendered on its own line in
/// candidate order.
pub fn overload_resolution_ambiguity<S: AsRef<str>>(
    candidates: impl IntoIterator<Item = S>,
) -> NamedMessage {
    let mut message = String::from("Overload resolution ambiguity between candidates:");
    for candidate in candidates {
        message.push('\n');
        message.push_str(candidate.as_ref());
    }
    NamedMessage {
        name: names::OVERLOAD_RESOLUTION_AMBIGUITY,
        message,
    }
}

/// The header of kotlinc's `CONFLICTING_OVERLOADS` message, before its declaration lines.
pub const CONFLICTING_OVERLOADS_HEADER: &str = "Conflicting overloads:";

/// `CONFLICTING_OVERLOADS`: a declaration whose identity other declarations share, each rendered
/// on its own line.
pub fn conflicting_overloads<S: AsRef<str>>(
    declarations: impl IntoIterator<Item = S>,
) -> NamedMessage {
    let mut message = String::from(CONFLICTING_OVERLOADS_HEADER);
    for declaration in declarations {
        message.push('\n');
        message.push_str(declaration.as_ref());
    }
    NamedMessage {
        name: names::CONFLICTING_OVERLOADS,
        message,
    }
}

/// `REDECLARATION`: kotlinc's `renderMessage()`, listing each declaration of the group on its own
/// line.
pub fn redeclaration<S: AsRef<str>>(declarations: impl IntoIterator<Item = S>) -> String {
    let mut message = String::from("Conflicting declarations:");
    for declaration in declarations {
        message.push('\n');
        message.push_str(declaration.as_ref());
    }
    message
}

/// `UNSAFE_CALL`: a member that exists only on the non-null type, called on a nullable receiver.
/// Kotlin 2.5 rewords it.
pub fn unsafe_call(reference: ReferenceProfile, receiver: &str) -> NamedMessage {
    let message = if reference.at_least(KotlinVersion::V2_5_0) {
        format!(
            "Unsafe call on receiver of nullable type '{receiver}'. Consider using a safe call \
             '?.' or non-null asserted call '!!.'."
        )
    } else {
        format!(
            "Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver \
             of type '{receiver}'."
        )
    };
    NamedMessage {
        name: names::UNSAFE_CALL,
        message,
    }
}

/// `UNRESOLVED_IMPORT`: an import path segment that names nothing. kotlinc renders it as it renders
/// `UNRESOLVED_REFERENCE`.
pub fn unresolved_import(segment: &str) -> NamedMessage {
    NamedMessage {
        name: names::UNRESOLVED_IMPORT,
        ..unresolved_reference(segment)
    }
}

/// `UNRESOLVED_REFERENCE` for a name looked up on an explicit receiver expression. kotlinc appends
/// the receiver's type (`FOR_OPTIONAL_RECEIVER`) when it is a class-like type without errors;
/// `receiver` is that rendered type, or `None` when kotlinc would omit it.
pub fn unresolved_reference_on(name: &str, receiver: Option<&str>) -> NamedMessage {
    let message = match receiver {
        Some(receiver) => {
            format!("Unresolved reference '{name}' on receiver of type '{receiver}'.")
        }
        _ => return unresolved_reference(name),
    };
    NamedMessage {
        name: names::UNRESOLVED_REFERENCE,
        message,
    }
}

/// `UNRESOLVED_REFERENCE` for an operator convention looked up on a receiver. kotlinc appends the receiver's type just as it does for an ordinary explicit-receiver lookup.
pub fn unresolved_operator_reference_on(
    name: &str,
    operator: &str,
    receiver: Option<&str>,
) -> NamedMessage {
    let message = match receiver {
        Some(receiver) => format!(
            "Unresolved reference '{name}' for operator '{operator}' on receiver of type \
             '{receiver}'."
        ),
        _ => format!("Unresolved reference '{name}' for operator '{operator}'."),
    };
    NamedMessage {
        name: names::UNRESOLVED_REFERENCE,
        message,
    }
}

/// `JAVA_FIELD_SHADOWED_BY_KOTLIN_PROPERTY` (KT-56386): a variable access that resolves to a Java
/// field while a Kotlin property of the same name hides it; `property` is that property's
/// `val name: Type` signature.
pub fn java_field_shadowed_by_kotlin_property(property: &str) -> NamedMessage {
    NamedMessage {
        name: names::JAVA_FIELD_SHADOWED_BY_KOTLIN_PROPERTY,
        message: format!(
            "this variable access is resolved to Java field, but it is clashed with Kotlin \
             property '{property}' with backing field which leads to the incorrect bytecode \
             generation and failure at runtime. So such calls are prohibited until corresponding \
             bug will be fixed. See https://youtrack.jetbrains.com/issue/KT-56386 for more details."
        ),
    }
}

/// kotlinc's text of the diagnostic `ReportSubclassCantCallCompanionProtectedNonStaticWithGenerics`
/// turns from a warning into an error.
pub const SUBCLASS_COMPANION_PROTECTED_MESSAGE: &str = "Using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.";

/// kotlinc's text of `JVM_SERIALIZABLE_LAMBDA_ON_INLINED_FUNCTION_LITERALS`: a lambda or anonymous
/// function written for an inlined parameter has no class to serialize.
pub const JVM_SERIALIZABLE_LAMBDA_ON_INLINED_MESSAGE: &str =
    "'@JvmSerializableLambda' is not applicable to inlined function literals.";

/// `===`/`!==` on operands kotlinc refuses to compare by identity (`FORBIDDEN_IDENTITY_EQUALS`).
pub fn forbidden_identity_equals(left: &str, right: &str) -> NamedMessage {
    NamedMessage {
        name: names::FORBIDDEN_IDENTITY_EQUALS,
        message: format!(
            "identity equality for arguments of types '{left}' and '{right}' is prohibited."
        ),
    }
}

/// A collection literal no factory can build (`UNRESOLVED_COLLECTION_LITERAL`); `detail` says why.
pub fn unresolved_collection_literal(detail: impl Into<String>) -> NamedMessage {
    NamedMessage {
        name: names::UNRESOLVED_COLLECTION_LITERAL,
        message: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_call_is_reworded_from_kotlin_2_5() {
        let before = ReferenceProfile::of_release(KotlinVersion::V2_4_21);
        let after = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        assert_eq!(
            unsafe_call(before, "String?").message,
            "Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'String?'."
        );
        assert_eq!(
            unsafe_call(after, "String?").message,
            "Unsafe call on receiver of nullable type 'String?'. Consider using a safe call '?.' or non-null asserted call '!!.'."
        );
    }
}
