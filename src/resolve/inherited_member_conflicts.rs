//! `CONFLICTING_INHERITED_MEMBERS`: inherited declarations the class cannot reconcile.
//!
//! kotlinc reports it in two situations, both over the members a class inherits:
//!
//! - **Suspension mismatch.** Override equivalence ignores `suspend`, so a regular and a suspending
//!   function of one signature occupy one inherited slot. When the declarations a member directly
//!   overrides, or an implicit intersection override merges, include both kinds, the member
//!   conflicts: at an `override` declaration's name, or at the class when no member is declared.
//! - **Type-parameter count.** Two inherited callables with identical context, receiver and value
//!   parameter types that differ in how many type parameters they declare are not one slot, and
//!   neither overrides the other. The class names them both unless one is its own declaration
//!   (that clash is a conflicting-overloads error at the declaration instead).

use super::abstract_obligations::property_key;
use super::{class_declaration_label, declaration_rendering, Checker};
use crate::ast::{ClassDecl, Decl, DeclId, FunDecl};
use crate::diag::Span;
use crate::libraries::{FnKind, FunctionInfo, PropertyInfo};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName, Visibility};

/// The `CONFLICTING_INHERITED_MEMBERS` errors of one class. They are reported apart because
/// kotlinc's checkers order them around the unimplemented-members error.
#[derive(Default)]
pub(super) struct InheritedMemberConflicts {
    /// A merged intersection override whose members mix regular and suspending functions.
    pub(super) mixed_suspension: Vec<(Span, String)>,
    /// Inherited callables that differ in their type-parameter count only.
    pub(super) type_parameter_counts: Vec<(Span, String)>,
}

/// An inherited callable as the class's member scope holds it.
#[derive(Clone, Copy)]
enum Inherited<'a> {
    Function(&'a FunctionInfo),
    Property(&'a PropertyInfo),
}

impl Inherited<'_> {
    fn declaring_owner(self) -> TypeName {
        match self {
            Self::Function(function) => function_declaring_owner(function),
            Self::Property(property) => property
                .getter
                .declaration_owner
                .map_or(property.owner, crate::types::SemanticCallableOwner::name),
        }
    }

    fn formal_count(self) -> usize {
        match self {
            Self::Function(function) => function
                .generic_sig
                .as_ref()
                .map_or(0, |signature| signature.formals.len()),
            Self::Property(property) => property.formals.len(),
        }
    }

    fn render(self, source: &dyn SymbolSource) -> String {
        match self {
            Self::Function(function) => declaration_rendering::declared_function(source, function),
            Self::Property(property) => declaration_rendering::declared_property(source, property),
        }
    }
}

/// The callable names `classifier` declares, in source order, then any a provider lists unordered.
fn declared_names(classifier: &crate::libraries::LibraryType) -> Vec<String> {
    let mut names = classifier.declared_callable_order.clone();
    let mut unordered = classifier
        .declared_callables
        .keys()
        .chain(
            classifier
                .members
                .iter()
                .filter(|member| member.is_member_extension())
                .map(|member| &member.name),
        )
        .filter(|name| !names.contains(name))
        .cloned()
        .collect::<Vec<_>>();
    unordered.sort();
    unordered.dedup();
    names.extend(unordered);
    names
}

fn function_declaring_owner(function: &FunctionInfo) -> TypeName {
    function
        .callable
        .declaration_owner
        .map_or(function.callable.owner, |owner| owner.name())
}

/// The parameter-side identity kotlinc groups inherited callables by: context parameter types,
/// extension receiver and value parameter types; `None` value parameters mark a property. A type
/// that mentions the callable's own type parameters is a distinct symbol for each callable, so such
/// a callable never shares a group.
#[derive(Clone, PartialEq, Eq, Hash)]
enum ArgumentGroup {
    Own(usize),
    Shared {
        context: Vec<Ty>,
        receiver: Option<Ty>,
        parameters: Option<Vec<Ty>>,
    },
}

fn argument_group(member: Inherited<'_>, ordinal: usize) -> ArgumentGroup {
    let (formals, context, receiver, parameters) = match member {
        Inherited::Function(function) => {
            let parameters = function.semantic_params();
            let (context, values) =
                parameters.split_at(function.context_count.min(parameters.len()));
            (
                function
                    .generic_sig
                    .as_ref()
                    .map_or(&[][..], |signature| signature.formals.as_slice()),
                context.to_vec(),
                function
                    .is_extension()
                    .then(|| function.semantic_receiver())
                    .flatten(),
                Some(values.to_vec()),
            )
        }
        Inherited::Property(property) => (
            property.formals.as_slice(),
            property
                .getter
                .params
                .iter()
                .take(property.context_count)
                .copied()
                .collect(),
            (property.kind == crate::libraries::PropKind::MemberExtension)
                .then_some(property.receiver)
                .flatten(),
            None,
        ),
    };
    let mentions_own_formal = context
        .iter()
        .copied()
        .chain(receiver)
        .chain(parameters.iter().flatten().copied())
        .any(|ty| crate::types::ty_mentions_param(ty, formals));
    if mentions_own_formal {
        ArgumentGroup::Own(ordinal)
    } else {
        ArgumentGroup::Shared {
            context,
            receiver,
            parameters,
        }
    }
}

impl Checker<'_> {
    /// The inherited members of `owner` that kotlinc cannot reconcile, over the complete applied
    /// hierarchy. A body-local class's own methods are an overlay its walk publishes; they join the
    /// declarations that hide an inherited member.
    pub(super) fn inherited_member_conflicts(
        &self,
        class: (DeclId, &ClassDecl),
        owner: TypeName,
    ) -> InheritedMemberConflicts {
        let (declaration, class_decl) = class;
        let mut conflicts = InheritedMemberConflicts::default();
        let resolver = self.resolver();
        let root = resolver.classifier(owner).map_or_else(
            || Ty::obj_name(owner),
            |classifier| classifier.declared_self_type(owner),
        );
        let source = self.fed_source();
        let hierarchy = crate::symbol_resolver::applied_hierarchy(&source, root);
        let mut seen = crate::fx_hash::HashSet::default();
        let names = hierarchy
            .iter()
            .filter_map(|(owner, _, _)| source.classifier(*owner))
            .flat_map(|classifier| declared_names(&classifier))
            .filter(|name| seen.insert(name.clone()))
            .collect::<Vec<_>>();
        // Every classifier of the hierarchy contributes its own declarations as applied there.
        // The merged member family collapses siblings of one slot, which would hide a declaration
        // kotlinc lists.
        let families = names
            .iter()
            .map(|name| {
                hierarchy
                    .iter()
                    .map(|(_, applied, _)| {
                        crate::symbol_resolver::declared_member_declarations(
                            &source, *applied, name,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        // A dependency property accessor can also have a function facet: one declaration, so the
        // property is the member and its function facet is not a callable of its own.
        let accessor_facets = families
            .iter()
            .flatten()
            .flat_map(|rung| rung.properties())
            .flat_map(|property| {
                [
                    property.getter.external_identity,
                    property
                        .setter
                        .as_ref()
                        .and_then(|setter| setter.external_identity),
                ]
            })
            .flatten()
            .collect::<crate::fx_hash::HashSet<_>>();
        let local = |name: &str| {
            if self.checked_local_methods.contains_key(&owner) {
                self.body_local_declared_member_candidates_at(root, name).0
            } else {
                Vec::new()
            }
        };
        let label = if self.file.is_anonymous_object_class(declaration) {
            "<anonymous>"
        } else {
            class_declaration_label(&class_decl.name)
        };
        let span = if self.file.is_anonymous_object_class(declaration) {
            class_decl.span
        } else {
            self.classifier_signature_span(class_decl)
        };
        let enumeration = class_decl.is_enum();
        for (name, family) in names.iter().zip(&families) {
            let own = local(name);
            let functions = family
                .iter()
                .flat_map(|rung| rung.functions())
                .chain(own.iter())
                .filter(|function| {
                    matches!(function.kind, FnKind::Member | FnKind::Extension)
                        && !function.classifier_static
                        && function.associated_classifier.is_none()
                        && function
                            .callable
                            .external_identity
                            .is_none_or(|identity| !accessor_facets.contains(&identity))
                        && (function.visibility != Visibility::Private
                            || function_declaring_owner(function) == owner)
                })
                .collect::<Vec<_>>();
            let properties = family
                .iter()
                .flat_map(|rung| rung.properties())
                .filter(|property| {
                    property.associated_classifier.is_none()
                        && (property.visibility != Visibility::Private || property.owner == owner)
                })
                .collect::<Vec<_>>();
            // One declaration of a name cannot conflict with another.
            if functions.len() + properties.len() < 2 {
                continue;
            }
            let functions = non_subsumed_functions(&source, &functions);
            // An intersection override has no declaration of its own: it merges the non-subsumed
            // members of one slot, and its suspension is mixed when they disagree.
            for slot in function_slots(&source, &functions) {
                let [_, _, ..] = slot.as_slice() else {
                    continue;
                };
                if slot
                    .iter()
                    .any(|function| function_declaring_owner(function) == owner)
                {
                    continue;
                }
                if slot.iter().any(|function| function.flags.suspend)
                    && slot.iter().any(|function| !function.flags.suspend)
                {
                    let members = slot.iter().copied().map(Inherited::Function).collect();
                    conflicts.mixed_suspension.push((
                        span,
                        self.conflicting_members_message(
                            (declaration, owner),
                            label,
                            members,
                            &source,
                        ),
                    ));
                }
            }
            if enumeration {
                continue;
            }
            // A property in a merged slot is an intersection override, which kotlinc leaves out of
            // the callables it compares.
            let properties = single_slot_properties(&source, &properties);
            let callables = functions
                .iter()
                .copied()
                .map(Inherited::Function)
                .chain(properties.into_iter().map(Inherited::Property))
                .collect::<Vec<_>>();
            let mut groups = Vec::<(ArgumentGroup, Vec<Inherited<'_>>)>::new();
            for (ordinal, member) in callables.iter().copied().enumerate() {
                let group = argument_group(member, ordinal);
                match groups.iter_mut().find(|(existing, _)| *existing == group) {
                    Some((_, members)) => members.push(member),
                    None => groups.push((group, vec![member])),
                }
            }
            for (_, members) in groups {
                let Some(clash) = members
                    .windows(2)
                    .find(|pair| pair[0].formal_count() != pair[1].formal_count())
                else {
                    continue;
                };
                let (first, second) = (clash[0].declaring_owner(), clash[1].declaring_owner());
                // Both from one class: its own conflicting-overloads error covers the pair, or
                // kotlinc keeps K1's silence. A declaration of this class is that error instead.
                if first == second || first == owner || second == owner {
                    continue;
                }
                // kotlinc reports a class's type-parameter-count clash once: its checker drops a
                // second report of the same error at the same class.
                if !conflicts.type_parameter_counts.is_empty() {
                    continue;
                }
                conflicts.type_parameter_counts.push((
                    span,
                    self.conflicting_members_message(
                        (declaration, owner),
                        label,
                        clash.to_vec(),
                        &source,
                    ),
                ));
            }
        }
        conflicts
    }

    /// The conflict at an `override` declaration of `class`: the members it directly overrides
    /// include both regular and suspending functions.
    pub(super) fn check_mixed_suspension_override(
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
                    && crate::symbol_resolver::function_override_slots_match_regardless_of_suspension(
                        &source,
                        candidate,
                        implementation,
                    )
            })
            .collect::<Vec<_>>();
        let overridden = non_subsumed_functions(&source, &overridden);
        if overridden.iter().all(|function| function.flags.suspend)
            || overridden.iter().all(|function| !function.flags.suspend)
        {
            return;
        }
        let (declaration, _) = class;
        let Decl::Class(class_decl) = self.file.decl(declaration) else {
            return;
        };
        let label = if self.file.is_anonymous_object_class(declaration) {
            "<anonymous>"
        } else {
            class_declaration_label(&class_decl.name)
        };
        let members = overridden.into_iter().map(Inherited::Function).collect();
        let message = self.conflicting_members_message(class, label, members, &source);
        drop(source);
        self.diags.error(function.name_span, message);
    }

    fn conflicting_members_message(
        &self,
        class: (DeclId, TypeName),
        label: &str,
        members: Vec<Inherited<'_>>,
        source: &dyn SymbolSource,
    ) -> String {
        let listed = members
            .into_iter()
            .map(|member| {
                format!(
                    "'{}' defined in '{}'",
                    member.render(source),
                    self.substituted_member_owner(class, member.declaring_owner())
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("'{label}' inherits conflicting members: {listed}.")
    }
}

/// The functions no other function of the list overrides: a declaration in a strict subtype of
/// another's owner that shares its slot hides it. One declaration reached twice counts once.
fn non_subsumed_functions<'a>(
    source: &dyn SymbolSource,
    functions: &[&'a FunctionInfo],
) -> Vec<&'a FunctionInfo> {
    let mut kept = Vec::<&FunctionInfo>::new();
    for &function in functions {
        let owner = function_declaring_owner(function);
        let hidden = functions.iter().any(|&other| {
            let other_owner = function_declaring_owner(other);
            other_owner != owner
                && crate::symbol_resolver::resolution_subtype(
                    source,
                    Ty::obj_name(other_owner),
                    Ty::obj_name(owner),
                )
                && crate::symbol_resolver::function_override_slots_match_regardless_of_suspension(
                    source, function, other,
                )
        });
        let repeated = kept.iter().any(|existing| {
            function_declaring_owner(existing) == owner
                && declaration_rendering::same_function_declaration(existing, function)
        });
        if !hidden && !repeated {
            kept.push(function);
        }
    }
    kept
}

/// The functions grouped by override slot, in the order their first member appears.
fn function_slots<'a>(
    source: &dyn SymbolSource,
    functions: &[&'a FunctionInfo],
) -> Vec<Vec<&'a FunctionInfo>> {
    let mut slots = Vec::<Vec<&FunctionInfo>>::new();
    for &function in functions {
        match slots.iter_mut().find(|slot| {
            crate::symbol_resolver::function_override_slots_match_regardless_of_suspension(
                source, slot[0], function,
            )
        }) {
            Some(slot) => slot.push(function),
            None => slots.push(vec![function]),
        }
    }
    slots
}

/// The properties alone in their slot once the ones another property hides are set aside.
fn single_slot_properties<'a>(
    source: &dyn SymbolSource,
    properties: &[&'a PropertyInfo],
) -> Vec<&'a PropertyInfo> {
    let owner = |property: &PropertyInfo| Inherited::Property(property).declaring_owner();
    let mut visible = Vec::<&PropertyInfo>::new();
    for &property in properties {
        let declaring = owner(property);
        let key = property_key(property);
        let hidden = properties.iter().any(|&other| {
            owner(other) != declaring
                && crate::symbol_resolver::resolution_subtype(
                    source,
                    Ty::obj_name(owner(other)),
                    Ty::obj_name(declaring),
                )
                && property_key(other) == key
        });
        let repeated = visible
            .iter()
            .any(|existing| owner(existing) == declaring && property_key(existing) == key);
        if !hidden && !repeated {
            visible.push(property);
        }
    }
    let keys = visible
        .iter()
        .map(|property| property_key(property))
        .collect::<Vec<_>>();
    visible
        .iter()
        .enumerate()
        .filter(|(index, _)| keys.iter().filter(|key| **key == keys[*index]).count() == 1)
        .map(|(_, property)| *property)
        .collect()
}
