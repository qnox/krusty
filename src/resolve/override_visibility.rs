//! `CANNOT_WEAKEN_ACCESS_PRIVILEGE` and `CANNOT_CHANGE_ACCESS_PRIVILEGE`: an override may not be
//! less visible than a member it overrides.
//!
//! kotlinc compares the overriding declaration's visibility with each member it overrides
//! (`Visibilities.compare`). A visibility that is neither more nor less permissive, `protected`
//! against `internal`, cannot be changed to; a less permissive one is weakened. One override gets
//! one report: an incomparable overridden member takes precedence over a more visible one, and
//! within a kind the first overridden member in supertype order is named.
//!
//! A function is checked once, at its visibility modifier. A property is checked per accessor, each
//! against the same accessor of the overridden member: an accessor that wrote its own modifier is
//! reported at it, one written without is reported at its `get`/`set` keyword, and a default one at
//! the property's modifier, so a default getter and setter of one property share one report. A
//! property is named `accessor` in the message, whatever its own name.

use super::Checker;
use crate::ast::{
    AnnotationRef, ClassDecl, DeclId, ExprId, FunDecl, ModifierKeyword, PropDecl, PropParam,
};
use crate::diag::{DiagnosticName, Span};
use crate::libraries::{FunctionInfo, PropKind, PropertyInfo};
use crate::types::{Ty, TypeName, Visibility};

/// What the weakened override is reported for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Weakening {
    /// Less permissive than an overridden member.
    Weaker,
    /// Neither more nor less permissive than an overridden member.
    Incomparable,
}

impl Weakening {
    fn name(self) -> DiagnosticName {
        match self {
            Weakening::Weaker => crate::diag::names::CANNOT_WEAKEN_ACCESS_PRIVILEGE,
            Weakening::Incomparable => crate::diag::names::CANNOT_CHANGE_ACCESS_PRIVILEGE,
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Weakening::Weaker => "weaken",
            Weakening::Incomparable => "change",
        }
    }
}

/// The overridden member `own` fails against, in `overridden`'s order: the first incomparable one,
/// else the most permissive of the less permissive ones (the first of equals).
pub(super) fn weakened_against(
    own: Visibility,
    overridden: &[Visibility],
) -> Option<(Weakening, usize)> {
    let compared = |visibility: &Visibility| own.compare_permissiveness(visibility.normalized());
    overridden
        .iter()
        .position(|visibility| compared(visibility).is_none())
        .map(|index| (Weakening::Incomparable, index))
        .or_else(|| {
            let mut widest: Option<usize> = None;
            for (index, visibility) in overridden.iter().enumerate() {
                if compared(visibility) != Some(std::cmp::Ordering::Less) {
                    continue;
                }
                let wider = widest.is_none_or(|current| {
                    overridden[current]
                        .normalized()
                        .compare_permissiveness(visibility.normalized())
                        == Some(std::cmp::Ordering::Less)
                });
                if wider {
                    widest = Some(index);
                }
            }
            widest.map(|index| (Weakening::Weaker, index))
        })
}

/// One accessor of an overriding property.
struct Accessor {
    visibility: Visibility,
    /// Where the accessor is reported.
    span: Span,
}

impl Checker<'_> {
    /// Report an overriding function whose visibility is below that of a member it overrides.
    pub(super) fn check_function_override_visibility(
        &mut self,
        class: (DeclId, TypeName),
        function: &FunDecl,
        implementation: &FunctionInfo,
        candidates: &[FunctionInfo],
    ) {
        let source = self.fed_source();
        let overridden = candidates
            .iter()
            .filter(|candidate| {
                candidate.visibility != Visibility::Private
                    && crate::symbol_resolver::function_override_input_slots_match(
                        &source,
                        candidate,
                        implementation,
                    )
            })
            .collect::<Vec<_>>();
        self.report_function_weakening(class, function, implementation.visibility, &overridden);
    }

    /// Report `function` when `own` is below the visibility of a member in `overridden`.
    fn report_function_weakening(
        &mut self,
        class: (DeclId, TypeName),
        function: &FunDecl,
        own: Visibility,
        overridden: &[&FunctionInfo],
    ) {
        let visibilities = overridden
            .iter()
            .map(|candidate| candidate.visibility)
            .collect::<Vec<_>>();
        let Some((weakening, index)) = weakened_against(own, &visibilities) else {
            return;
        };
        let candidate = overridden[index];
        let declaring = candidate
            .callable
            .declaration_owner
            .map_or(candidate.callable.owner, |owner| owner.name());
        let span = self
            .visibility_modifier_span(function.span)
            .unwrap_or(function.name_span);
        let owner = self.member_owner_name(class, declaring);
        let policies = self.push_declaration_policies(
            &super::CheckerScope::root(),
            &function.annotations,
            &function.annotation_args,
        );
        self.report_weakened(weakening, own, (&function.name, owner), span);
        self.active_lexical_policies.truncate(policies);
    }

    /// Report an enum entry's method whose written visibility is below that of the enum member it
    /// overrides. The entry body is a subclass of the enum, so its candidates are the enum's own
    /// members and those of the enum's supertypes. The entry is no classifier of the source, so
    /// the overridden member is the one with the method's own parameter types; a method without
    /// a written visibility inherits one and is never weaker.
    pub(super) fn check_enum_entry_override_visibility(
        &mut self,
        class: (DeclId, TypeName),
        enum_receiver: Ty,
        function: &FunDecl,
        signature: &super::Signature,
    ) {
        if !function.is_override() || self.visibility_modifier_span(function.span).is_none() {
            return;
        }
        let direct_supertypes = crate::assignable::with_implicit_any(class.1, vec![enum_receiver]);
        let candidates = self.override_candidates(&direct_supertypes, &function.name);
        let overridden = candidates
            .iter()
            .filter(|candidate| {
                candidate.visibility != Visibility::Private
                    && candidate.semantic_params().as_ref() == signature.params.as_slice()
            })
            .collect::<Vec<_>>();
        self.report_function_weakening(class, function, function.visibility, &overridden);
    }

    /// Report each accessor of an overriding property whose visibility is below that of the same
    /// accessor of a member it overrides.
    pub(super) fn check_property_override_visibility(
        &mut self,
        class: (DeclId, TypeName),
        declaration: &ClassDecl,
        receiver: Ty,
        direct_supertypes: &[Ty],
    ) {
        for parameter in declaration
            .props
            .iter()
            .filter(|parameter| parameter.is_property && parameter.is_override)
        {
            self.check_property_accessors(
                class,
                receiver,
                direct_supertypes,
                &parameter.name,
                (&parameter.annotations, &parameter.annotation_args),
                |checker, implementation| checker.parameter_accessors(parameter, implementation),
            );
        }
        for property in declaration
            .body_props
            .iter()
            .filter(|property| property.override_span.is_some() && property.receiver.is_none())
        {
            self.check_property_accessors(
                class,
                receiver,
                direct_supertypes,
                &property.name,
                (&property.annotations, &property.annotation_args),
                |checker, implementation| checker.declared_accessors(property, implementation),
            );
        }
    }

    fn check_property_accessors(
        &mut self,
        class: (DeclId, TypeName),
        receiver: Ty,
        direct_supertypes: &[Ty],
        name: &str,
        annotations: (&[AnnotationRef], &[Vec<ExprId>]),
        accessors: impl FnOnce(&Self, &PropertyInfo) -> (Accessor, Option<Accessor>),
    ) {
        let source = self.fed_source();
        let is_member = |candidate: &PropertyInfo| candidate.kind == PropKind::Member;
        let Some(implementation) =
            crate::symbol_resolver::declared_member_declarations(&source, receiver, name)
                .into_parts()
                .1
                .overloads
                .into_iter()
                .find(is_member)
        else {
            return;
        };
        let overridden = direct_supertypes
            .iter()
            .flat_map(|supertype| {
                crate::symbol_resolver::member_declarations_in_hierarchy(&source, *supertype, name)
                    .into_parts()
                    .1
                    .overloads
            })
            .filter(|candidate| is_member(candidate) && candidate.visibility != Visibility::Private)
            .collect::<Vec<_>>();
        let (getter, setter) = accessors(self, &implementation);
        let mut reported: Vec<(Span, String)> = Vec::new();
        let mut check = |checker: &mut Self,
                         accessor: Accessor,
                         of: fn(&PropertyInfo) -> Option<Visibility>| {
            let members = overridden
                .iter()
                .filter_map(|candidate| of(candidate).map(|visibility| (candidate, visibility)))
                .collect::<Vec<_>>();
            let visibilities = members
                .iter()
                .map(|(_, visibility)| *visibility)
                .collect::<Vec<_>>();
            let Some((weakening, index)) = weakened_against(accessor.visibility, &visibilities)
            else {
                return;
            };
            let declaring = members[index].0.owner;
            let owner = checker.member_owner_name(class, declaring);
            let message = weakened_message(weakening, accessor.visibility, "accessor", &owner);
            if reported.contains(&(accessor.span, message.clone())) {
                return;
            }
            reported.push((accessor.span, message));
            checker.report_weakened(
                weakening,
                accessor.visibility,
                ("accessor", owner),
                accessor.span,
            );
        };
        let policies = self.push_declaration_policies(
            &super::CheckerScope::root(),
            annotations.0,
            annotations.1,
        );
        check(self, getter, |candidate| Some(candidate.visibility));
        if let Some(setter) = setter {
            check(self, setter, |candidate| {
                candidate
                    .setter
                    .is_some()
                    .then_some(candidate.setter_visibility)
            });
        }
        self.active_lexical_policies.truncate(policies);
    }

    /// The accessors of a body property, each with the visibility it has and the place it is
    /// reported at.
    fn declared_accessors(
        &self,
        property: &PropDecl,
        implementation: &PropertyInfo,
    ) -> (Accessor, Option<Accessor>) {
        let modifier = self.visibility_modifier_span(property.span);
        let default_site = modifier.unwrap_or(property.name_span);
        let getter = Accessor {
            visibility: property
                .getter_visibility
                .unwrap_or(implementation.visibility),
            span: property
                .getter_visibility_span
                .or(property.getter_span)
                .unwrap_or(default_site),
        };
        let setter = (implementation.setter.is_some() && property.is_var).then(|| Accessor {
            visibility: implementation.setter_visibility,
            span: property.setter.as_ref().map_or(default_site, |setter| {
                setter.visibility_span.unwrap_or(setter.span)
            }),
        });
        (getter, setter)
    }

    /// The accessors of a primary-constructor property, which are always the default ones.
    fn parameter_accessors(
        &self,
        parameter: &PropParam,
        implementation: &PropertyInfo,
    ) -> (Accessor, Option<Accessor>) {
        let site = self
            .visibility_modifier_span(parameter.declaration_span)
            .unwrap_or(parameter.declaration_span);
        let getter = Accessor {
            visibility: implementation.visibility,
            span: site,
        };
        let setter = (implementation.setter.is_some() && parameter.is_var).then_some(Accessor {
            visibility: implementation.setter_visibility,
            span: site,
        });
        (getter, setter)
    }

    /// The name kotlinc prints for the owner of `declaring`'s member as `class` sees it: the plain
    /// declared name of the classifier that owns the member or applies its substitution.
    pub(super) fn member_owner_name(
        &self,
        class: (DeclId, TypeName),
        declaring: TypeName,
    ) -> String {
        let (owner, _) = self.member_owner_classifier(class, declaring);
        self.resolved_index
            .and_then(|index| {
                let declaration = index.classifier_declaration(owner)?;
                index
                    .declaration_name(declaration)
                    .map(|name| name.rsplit('.').next().unwrap_or(name).to_string())
            })
            .unwrap_or_else(|| owner.nested_segment_ref().to_string())
    }

    /// The visibility keyword written in the modifier list that `declaration` starts.
    fn visibility_modifier_span(&self, declaration: Span) -> Option<Span> {
        let prefixes = &self.file.declaration_prefixes;
        let prefix = prefixes.at(declaration.lo)?;
        prefixes
            .keywords(prefix)
            .iter()
            .find_map(|&(keyword, span)| {
                matches!(
                    keyword,
                    ModifierKeyword::Public
                        | ModifierKeyword::Protected
                        | ModifierKeyword::Internal
                        | ModifierKeyword::Private
                )
                .then_some(span)
            })
    }

    pub(super) fn report_weakened(
        &mut self,
        weakening: Weakening,
        visibility: Visibility,
        (name, owner): (&str, String),
        span: Span,
    ) {
        let diagnostic = weakening.name();
        if self.suppresses_diagnostic(diagnostic.as_str()) {
            return;
        }
        self.diags.error_named(
            span,
            diagnostic,
            weakened_message(weakening, visibility, name, &owner),
        );
    }
}

fn weakened_message(
    weakening: Weakening,
    visibility: Visibility,
    name: &str,
    owner: &str,
) -> String {
    format!(
        "Cannot {} access privilege {} for '{name}' in '{owner}'.",
        weakening.verb(),
        visibility_keyword(visibility),
    )
}

fn visibility_keyword(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public",
        Visibility::Internal => "internal",
        Visibility::Protected => "protected",
        Visibility::Private => "private",
        Visibility::PackagePrivate => "package-private",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Visibility::{Internal, PackagePrivate, Private, Protected, Public};

    #[test]
    fn an_equal_or_wider_override_is_fine() {
        assert_eq!(
            weakened_against(Public, &[Public, Protected, Internal]),
            None
        );
        assert_eq!(weakened_against(Protected, &[Protected]), None);
        assert_eq!(weakened_against(Internal, &[Internal, Private]), None);
    }

    #[test]
    fn a_narrower_override_is_weakened_at_the_widest_member_it_falls_below() {
        assert_eq!(
            weakened_against(Internal, &[Internal, Public, Public]),
            Some((Weakening::Weaker, 1))
        );
        assert_eq!(
            weakened_against(Private, &[Protected]),
            Some((Weakening::Weaker, 0))
        );
        assert_eq!(
            weakened_against(Private, &[Protected, Public, Public]),
            Some((Weakening::Weaker, 1))
        );
        assert_eq!(
            weakened_against(Private, &[Public, Internal]),
            Some((Weakening::Weaker, 0))
        );
    }

    #[test]
    fn protected_and_internal_are_changed_not_weakened() {
        assert_eq!(
            weakened_against(Protected, &[Internal]),
            Some((Weakening::Incomparable, 0))
        );
        assert_eq!(
            weakened_against(Internal, &[Protected]),
            Some((Weakening::Incomparable, 0))
        );
    }

    #[test]
    fn an_incomparable_member_is_named_before_a_wider_one_whatever_the_order() {
        assert_eq!(
            weakened_against(Protected, &[Public, Internal]),
            Some((Weakening::Incomparable, 1))
        );
        assert_eq!(
            weakened_against(Protected, &[Internal, Public]),
            Some((Weakening::Incomparable, 0))
        );
    }

    #[test]
    fn a_package_private_member_reads_as_protected() {
        assert_eq!(weakened_against(Protected, &[PackagePrivate]), None);
        assert_eq!(weakened_against(Public, &[PackagePrivate]), None);
        assert_eq!(
            weakened_against(Private, &[PackagePrivate]),
            Some((Weakening::Weaker, 0))
        );
    }
}
