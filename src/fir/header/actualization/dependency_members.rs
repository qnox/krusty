//! Members an actual classifier inherits from a dependency supertype.
//!
//! The header matcher pairs an `expect` member with a member of the actual classifier's whole
//! scope. Source supertypes contribute their headers to that scope; a supertype from a dependency
//! has none, so the resolver that binds the classifier identities also publishes the members the
//! classifier inherits from its dependency supertypes. Those are the members the shared member
//! hierarchy selects (inheritance, overriding and specialization decided once, by the same
//! traversal calls use), normalized to the evidence an `expect` declaration states: kind, name,
//! input types, result type and mutability. An `expect` member that no source member implements is
//! implemented by the one inherited dependency member that agrees on all of it, as kotlinc's fake
//! override (or a delegated member through `A by impl`) is.

use super::super::*;
use crate::types::{Ty, TyKind};

mod type_shapes;
use type_shapes::DependencyTypes;

/// One member function or property the shared member hierarchy selects for a classifier's
/// dependency supertypes.
#[derive(Clone, Debug)]
pub struct InheritedDependencyMember {
    pub(crate) kind: DeclarationKind,
    pub(crate) name: String,
    pub(crate) actual_target: Option<crate::source::ActualizedAliasCallable>,
    /// The value parameters of a function; empty for a property.
    pub(crate) parameters: Box<[Ty]>,
    /// The names of those parameters, as the declaring class wrote them. Empty when the provider
    /// published none.
    pub(crate) parameter_names: Box<[String]>,
    /// The declared result of a function, or the type of a property.
    pub(crate) result: Ty,
    /// A property declared `var`; always false for a function.
    pub(crate) mutable: bool,
    /// A function declared `operator`, `infix` or `inline`. kotlinc requires an implementation to
    /// state each of these its `expect` member states, and lets it state more.
    pub(crate) operator: bool,
    pub(crate) infix: bool,
    pub(crate) inline: bool,
    /// A Java field. kotlinc lists one beside the members of its name but never matches it against
    /// a property (KT-63667).
    pub(crate) java_field: bool,
    /// A constructor of an annotation class, with whether every one of its value parameters has a
    /// default (a Java annotation's elements, each with or without a `default`). kotlinc lets such
    /// a constructor implement an `expect` annotation's constructor that declares no parameters.
    pub(crate) annotation_constructor: Option<AnnotationConstructorDefaults>,
    /// A dependency constructor's declared class parameters and value vararg position.
    pub(crate) constructor_class_formals: Box<[String]>,
    pub(crate) constructor_vararg: Option<usize>,
    pub(crate) constructor_context_count: usize,
}

/// Which value parameters of a dependency annotation's constructor have a default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationConstructorDefaults {
    pub(crate) defaulted: Box<[bool]>,
}

impl AnnotationConstructorDefaults {
    /// Whether every value parameter has a default.
    pub(crate) fn every_parameter_defaulted(&self) -> bool {
        self.defaulted.iter().all(|defaulted| *defaulted)
    }
}

/// What the inherited members of one name prove about an `expect` member.
#[derive(Clone, Copy, Debug)]
pub(super) enum Discharge<'a> {
    /// Exactly one inherited member implements it.
    Implemented(&'a InheritedDependencyMember),
    /// Several inherited members implement it: every one is compatible, so none can be chosen.
    Ambiguous,
    /// No inherited member implements it, and every one was compared in full.
    Owed,
    /// No inherited member implements it, but one of them states a shape the record cannot
    /// compare (a type with arguments or a type parameter, an inferred result, a modifier the
    /// record does not carry, a `vararg`). That is not evidence the member is missing.
    Unprovable,
}

/// Why a same-named member of the actual scope does not implement an `expect` member, as the
/// reference compiler groups the candidates it lists.
///
/// Only the reasons measured against it are named; any other disagreement is `Unmeasured`, which
/// the report refuses to render rather than guess a sentence for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IncompatibilityReason {
    /// The same number of value parameters, at least one of a different type.
    ParameterTypes,
    ValueParameterCount,
    /// An `expect` function answered by a property.
    FunctionVersusProperty,
    /// An `expect` property whose only answer of its name is a Java field.
    JavaField,
    Unmeasured,
}

/// A member of the actual scope that shares an `expect` member's name and implements it by none of
/// its facts. `member` is absent for one the resolver could not project into a record: it is in
/// the scope, but its shape is not stated, so its reason is always `Unmeasured`.
#[derive(Clone, Debug)]
pub struct IncompatibleCandidate {
    pub reason: IncompatibilityReason,
    pub member: Option<InheritedDependencyMember>,
}

/// The members, in the order the hierarchy published them, that carry `expect`'s name but do not
/// implement it, each with why, followed by one unmeasured entry when the scope also holds a
/// same-named member the resolver could not project (`unprojected`).
pub(super) fn incompatible_candidates<'a>(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    actualized_aliases: &[(crate::types::TypeName, HeaderTypeId, SourceFileId)],
    expect: &DeclarationStub,
    name: &str,
    members: impl Iterator<Item = &'a InheritedDependencyMember>,
    unprojected: bool,
) -> Vec<IncompatibleCandidate> {
    let mut candidates = members
        .filter(|member| {
            let same_kind = if expect.kind == DeclarationKind::Constructor {
                member.kind == DeclarationKind::Constructor
            } else {
                member.kind != DeclarationKind::Constructor && member.name == name
            };
            same_kind
                && implements(headers, bindings, actualized_aliases, expect, name, member)
                    != Some(true)
        })
        .map(|member| IncompatibleCandidate {
            reason: reason(headers, bindings, actualized_aliases, expect, member),
            member: Some(member.clone()),
        })
        .collect::<Vec<_>>();
    if unprojected {
        candidates.push(IncompatibleCandidate {
            reason: IncompatibilityReason::Unmeasured,
            member: None,
        });
    }
    candidates
}

fn reason(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    actualized_aliases: &[(crate::types::TypeName, HeaderTypeId, SourceFileId)],
    expect: &DeclarationStub,
    member: &InheritedDependencyMember,
) -> IncompatibilityReason {
    use IncompatibilityReason::{
        FunctionVersusProperty, JavaField, ParameterTypes, Unmeasured, ValueParameterCount,
    };
    if member.java_field {
        return if expect.kind == DeclarationKind::Property && !carries_unprojected_modifier(expect)
        {
            JavaField
        } else {
            Unmeasured
        };
    }
    let parameters = match headers
        .syntax
        .declaration(expect.id)
        .map(|value| value.kind)
    {
        Some(HeaderDeclarationKind::Callable {
            receiver: None,
            parameters,
            type_parameters,
            context_count: 0,
            ..
        }) if headers.syntax.type_parameters(type_parameters).is_empty() => {
            headers.syntax.parameters(parameters)
        }
        Some(HeaderDeclarationKind::Constructor {
            context_parameters,
            parameters,
        }) if headers.syntax.parameters(context_parameters).is_empty() => {
            headers.syntax.parameters(parameters)
        }
        _ => return Unmeasured,
    };
    if carries_unprojected_modifier(expect) {
        return Unmeasured;
    }
    match (expect.kind, member.kind) {
        (DeclarationKind::Function, DeclarationKind::Property) => FunctionVersusProperty,
        (DeclarationKind::Function, DeclarationKind::Function)
        | (DeclarationKind::Constructor, DeclarationKind::Constructor) => {
            if parameters.len() != member.parameters.len() {
                return ValueParameterCount;
            }
            let compared = parameters
                .iter()
                .zip(&member.parameters)
                .map(|(parameter, inherited)| {
                    if parameter.flags.is_vararg() {
                        return None;
                    }
                    DependencyTypes::new(headers, bindings, actualized_aliases, expect, member)
                        .matches(parameter.ty, *inherited)
                })
                .collect::<Option<Vec<_>>>();
            match compared {
                Some(compared) if compared.contains(&false) => ParameterTypes,
                _ => Unmeasured,
            }
        }
        _ => Unmeasured,
    }
}

/// How the inherited members, of the one name `name`, answer for `expect`.
///
/// An implementation needs the same kind and name, no receiver and no context parameters on either
/// side, value parameters, result and (for a property) mutability that agree, and nothing else for
/// it to be confused with: the member is accepted only when exactly one inherited member
/// qualifies. A type that names a type parameter or carries type arguments has no classifier
/// identity to compare, so a candidate that needs one neither implements nor disproves the member.
pub(super) fn implementations<'a>(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    actualized_aliases: &[(crate::types::TypeName, HeaderTypeId, SourceFileId)],
    expect: &DeclarationStub,
    name: &str,
    members: impl Iterator<Item = &'a InheritedDependencyMember>,
) -> Discharge<'a> {
    let mut implementing = None;
    let mut unprovable = false;
    for member in members {
        match implements(headers, bindings, actualized_aliases, expect, name, member) {
            Some(true) => {
                if implementing.replace(member).is_some() {
                    return Discharge::Ambiguous;
                }
            }
            Some(false) => {}
            None => unprovable = true,
        }
    }
    match (implementing, unprovable) {
        (Some(member), _) => Discharge::Implemented(member),
        (None, true) => Discharge::Unprovable,
        _ => Discharge::Owed,
    }
}

/// Whether one of `members`, the target's own declarations, has the shape of `inherited`, a source
/// member the target reaches through a supertype, and so overrides it.
pub(super) fn hides<'a>(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    actualized_aliases: &[(crate::types::TypeName, HeaderTypeId, SourceFileId)],
    inherited: &DeclarationStub,
    name: &str,
    mut members: impl Iterator<Item = &'a InheritedDependencyMember>,
) -> bool {
    members.any(|member| {
        implements(
            headers,
            bindings,
            actualized_aliases,
            inherited,
            name,
            member,
        ) == Some(true)
    })
}

/// Whether `member` implements `expect`: `None` when the two have the same kind and name but a
/// shape the record cannot compare.
fn implements(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    actualized_aliases: &[(crate::types::TypeName, HeaderTypeId, SourceFileId)],
    expect: &DeclarationStub,
    name: &str,
    member: &InheritedDependencyMember,
) -> Option<bool> {
    // A constructor is named by its class, not by a member name the record keeps.
    let named_alike = expect.kind == DeclarationKind::Constructor || member.name == name;
    if member.kind != expect.kind || !named_alike || member.java_field {
        return Some(false);
    }
    if carries_unprojected_modifier(expect) {
        return None;
    }
    if !states_expected_modifiers(expect, member) {
        return Some(false);
    }
    let shape = DependencyTypes::new(headers, bindings, actualized_aliases, expect, member);
    let types = |written: HeaderTypeId, inherited: Ty| shape.matches(written, inherited);
    let all = |answers: &mut dyn Iterator<Item = Option<bool>>| {
        let mut unprovable = false;
        for answer in answers {
            match answer {
                Some(false) => return Some(false),
                None => unprovable = true,
                Some(true) => {}
            }
        }
        (!unprovable).then_some(true)
    };
    let parameters_match = |parameters: &[crate::fir::HeaderParameter]| {
        let counts_compatible = super::value_parameter_counts_compatible(
            parameters.len(),
            expect.kind == DeclarationKind::Constructor
                && super::annotation_constructor(headers, expect.id),
            super::ActualParameterCount {
                count: member.parameters.len(),
                annotation_constructor: member.annotation_constructor.is_some(),
                every_parameter_defaulted: member
                    .annotation_constructor
                    .as_ref()
                    .is_some_and(|defaults| defaults.every_parameter_defaulted()),
            },
        );
        if !counts_compatible {
            return Some(false);
        }
        all(&mut parameters
            .iter()
            .zip(&member.parameters)
            .map(|(parameter, inherited)| {
                if parameter.flags.is_vararg() {
                    None
                } else {
                    types(parameter.ty, *inherited)
                }
            }))
    };
    match headers
        .syntax
        .declaration(expect.id)
        .map(|value| value.kind)
    {
        Some(HeaderDeclarationKind::Callable {
            receiver: None,
            parameters,
            result,
            type_parameters,
            context_count: 0,
            ..
        }) => {
            if !headers.syntax.type_parameters(type_parameters).is_empty() {
                return None;
            }
            if member.mutable {
                return Some(false);
            }
            let result = match result {
                HeaderResultType::Explicit(written) => types(written, member.result),
                HeaderResultType::ImplicitUnit => Some(member.result.kind() == TyKind::Unit),
                // An inferred result states no type to compare.
                HeaderResultType::Inferred => None,
            };
            all(&mut [
                parameters_match(headers.syntax.parameters(parameters)),
                result,
            ]
            .into_iter())
        }
        Some(HeaderDeclarationKind::Constructor {
            context_parameters,
            parameters,
        }) => {
            let (contexts, values) = member
                .parameters
                .split_at_checked(member.constructor_context_count)?;
            let expected_contexts = headers.syntax.parameters(context_parameters);
            if expected_contexts.len() != contexts.len() {
                return Some(false);
            }
            for (written, actual) in expected_contexts.iter().zip(contexts) {
                if !types(written.ty, *actual)? {
                    return Some(false);
                }
            }
            super::constructor_parameters_match(
                headers.syntax.parameters(parameters),
                super::annotation_constructor(headers, expect.id),
                super::ActualParameterCount {
                    count: values.len(),
                    annotation_constructor: member.annotation_constructor.is_some(),
                    every_parameter_defaulted: member
                        .annotation_constructor
                        .as_ref()
                        .is_some_and(AnnotationConstructorDefaults::every_parameter_defaulted),
                },
                |index, parameter| {
                    let vararg = member.constructor_vararg == Some(index + contexts.len());
                    if parameter.flags.is_vararg() != vararg {
                        return Some(false);
                    }
                    let actual = values[index];
                    types(
                        parameter.ty,
                        if vararg {
                            actual.array_read_elem()?
                        } else {
                            actual
                        },
                    )
                },
            )
        }
        Some(HeaderDeclarationKind::Property {
            receiver: None,
            context_parameters,
            declared_type: Some(written),
            type_parameters,
            mutable,
            ..
        }) => {
            if !headers.syntax.parameters(context_parameters).is_empty()
                || !headers.syntax.type_parameters(type_parameters).is_empty()
            {
                return None;
            }
            if !member.parameters.is_empty() || mutable != member.mutable {
                return Some(false);
            }
            types(written, member.result)
        }
        _ => None,
    }
}

/// Whether `member` states every function modifier `expect` states that kotlinc requires the
/// implementation to state too (its `FunctionModifiersNotSubset` check). The rule is one-directional:
/// `Int.plus` is `operator`, and implements an `expect fun plus` that is not.
fn states_expected_modifiers(expect: &DeclarationStub, member: &InheritedDependencyMember) -> bool {
    [
        (DeclarationFlags::OPERATOR, member.operator),
        (DeclarationFlags::INFIX, member.infix),
        (DeclarationFlags::INLINE, member.inline),
    ]
    .into_iter()
    .all(|(flag, stated)| stated || !expect.flags.has(flag))
}

/// A declaration modifier the inherited-member record does not carry. The record cannot prove the
/// two sides agree on it, so an `expect` member that states one is never discharged by an
/// inherited member, whatever else matches; the dependency side refuses the same forms.
fn carries_unprojected_modifier(expect: &DeclarationStub) -> bool {
    [
        DeclarationFlags::SUSPEND,
        DeclarationFlags::EXTERNAL,
        DeclarationFlags::TAILREC,
        DeclarationFlags::LATEINIT,
        DeclarationFlags::CONST,
    ]
    .into_iter()
    .any(|flag| expect.flags.has(flag))
}
