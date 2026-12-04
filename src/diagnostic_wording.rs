//! Diagnostic text that Kotlin reference releases have spelled differently.
//!
//! A user comparing krusty with their own kotlinc must see that kotlinc's words. A call site asks
//! this module rather than writing the text inline, so a reference release that rewords one of
//! these diagnostics changes one function here, not strings across the resolver.
//!
//! Each function names the kotlinc diagnostic it renders: kotlinc's CLI rendering, the message
//! template with its first letter lowered.

use crate::diag::{names, NamedMessage};
use crate::kotlin_version::KotlinVersion;

/// `NO_ACTUAL_FOR_EXPECT`, from IR actualization (`IrActualizationErrors`): it quotes the
/// declaration and the module and ends in a full stop.
pub fn no_actual_for_expect(name: &str, module_name: &str, target: &str) -> String {
    format!(
        "the 'expect' declaration '{name}' has no 'actual' declaration in module \
         '<{module_name}> for {target}'."
    )
}

/// `ACTUAL_WITHOUT_EXPECT`, with its platform-incompatibility suffix already rendered by the caller;
/// `listing` is empty or starts with its own line break.
pub fn actual_without_expect(rendered: &str, listing: &str) -> String {
    format!("'{rendered}' has no corresponding 'expect' declaration{listing}")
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

/// `UNRESOLVED_REFERENCE_WRONG_RECEIVER`: the one candidate a call or reference names, rejected
/// by its receiver type alone.
pub fn unresolved_reference_wrong_receiver(
    candidate: &str,
    actual_receiver: &str,
    release: KotlinVersion,
) -> NamedMessage {
    let mut message =
        format!("Candidate '{candidate}' is inapplicable because of a receiver type mismatch.");
    if release >= KotlinVersion::V2_5_0 {
        message.push_str(&format!(" Actual receiver type is '{actual_receiver}'."));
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

/// Where a type argument outside its bound was found. kotlinc reports the classifier an alias
/// expands to directly under its own name; every other application keeps the plain name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundViolationSite {
    Application,
    TypealiasExpansion,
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
        },
        message: format!(
            "Type argument is not within its bounds: type parameter '{parameter}' must be \
             subtype of '{bound}', but actual: '{actual}'."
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

/// `ABSTRACT_SUPER_CALL`: `super.f()` where every `f` on that supertype is abstract.
pub fn abstract_super_call() -> NamedMessage {
    NamedMessage {
        name: names::ABSTRACT_SUPER_CALL,
        message: "Abstract member cannot be accessed directly.".to_string(),
    }
}

/// `NO_VALUE_FOR_PARAMETER`: a call that passes no argument to a parameter without a default.
pub fn no_value_for_parameter(parameter: &str) -> NamedMessage {
    NamedMessage {
        name: names::NO_VALUE_FOR_PARAMETER,
        message: format!("No value passed for parameter '{parameter}'."),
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

/// `UNSAFE_CALL`: a member that exists only on the non-null type, called on a nullable receiver.
pub fn unsafe_call(receiver: &str, release: KotlinVersion) -> NamedMessage {
    let message = if release >= KotlinVersion::V2_5_0 {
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

/// `UNSAFE_IMPLICIT_INVOKE_CALL`: invoking a nullable function value without a null check.
pub fn unsafe_implicit_invoke_call(receiver: &str, release: KotlinVersion) -> NamedMessage {
    let message = if release >= KotlinVersion::V2_5_0 {
        format!(
            "Unsafe implicit 'invoke' call on receiver of nullable type '{receiver}'. Consider \
             using a safe call '?.invoke' or non-null asserted call '!!()'."
        )
    } else {
        format!(
            "Reference has a nullable type '{receiver}'. Use explicit '?.invoke' to make a \
             function-like call instead."
        )
    };
    NamedMessage {
        name: names::UNSAFE_IMPLICIT_INVOKE_CALL,
        message,
    }
}

#[test]
fn unsafe_call_wording_matches_each_supported_release() {
    let legacy = unsafe_call("String?", KotlinVersion::V2_4_21);
    let current = unsafe_call("String?", KotlinVersion::V2_5_0);
    assert_eq!(legacy.name, names::UNSAFE_CALL);
    assert_eq!(current.name, names::UNSAFE_CALL);
    assert_eq!(
        legacy.message,
        "Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'String?'."
    );
    assert_eq!(
        current.message,
        "Unsafe call on receiver of nullable type 'String?'. Consider using a safe call '?.' or non-null asserted call '!!.'."
    );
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
