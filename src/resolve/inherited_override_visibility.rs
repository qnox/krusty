//! The visibility of a member a class inherits without overriding it.
//!
//! A class that inherits one implementation (`class E : C(), T` with `protected fun foo()` in `C`
//! and `fun foo()` in `T`) gets a fake override that is that implementation, so it is exactly as
//! visible as the implementation, and kotlinc compares it with the other declarations it
//! implements like an explicit override, at the class name.

use super::override_visibility::weakened_against;
use super::Checker;
use crate::ast::{ClassDecl, DeclId};
use crate::libraries::{FunctionInfo, PropertyInfo};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName, Visibility};

impl Checker<'_> {
    /// Report a class whose inherited implementation of a function is less visible than an
    /// abstract declaration it implements. Functions the class declares itself are checked at
    /// their own declaration, and a function inherited with several implementations is another
    /// diagnostic.
    pub(super) fn check_inherited_function_visibility(
        &mut self,
        class: (DeclId, TypeName),
        declaration: &ClassDecl,
        receiver: Ty,
    ) {
        if declaration.is_interface() {
            return;
        }
        let source = self.fed_source();
        let hierarchy = crate::symbol_resolver::applied_hierarchy(&source, receiver);
        let mut names = hierarchy
            .iter()
            .filter_map(|(owner, _, _)| source.classifier(*owner))
            .flat_map(|classifier| {
                classifier
                    .declared_callables
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .filter(|name| {
                !declaration
                    .methods
                    .iter()
                    .any(|method| &method.name == name)
            })
            .collect::<Vec<_>>();
        names.sort();
        names.dedup();
        let mut reports = Vec::new();
        for name in names {
            // Each classifier's own declarations as that classifier sees them through the
            // applied hierarchy; the merged member view hides an abstract declaration behind the
            // implementation that satisfies it.
            let functions = hierarchy
                .iter()
                .flat_map(|(_, applied, _)| {
                    crate::symbol_resolver::declared_member_declarations(&source, *applied, &name)
                        .into_parts()
                        .0
                        .overloads
                })
                .collect::<Vec<_>>();
            let supertypes_of = |function: &FunctionInfo| {
                crate::symbol_resolver::applied_hierarchy(
                    &source,
                    Ty::obj_name(declaring_owner(function)),
                )
                .into_iter()
                .map(|(owner, _, _)| owner)
                .collect::<Vec<_>>()
            };
            let implementations = functions
                .iter()
                .filter(|function| {
                    !function.flags.is_abstract && function.visibility != Visibility::Private
                })
                .collect::<Vec<_>>();
            let specific = implementations
                .iter()
                .filter(|implementation| {
                    // Any declaration of a subtype that matches overrides this one, even one that
                    // re-abstracts it.
                    !functions.iter().any(|other| {
                        other.visibility != Visibility::Private
                            && declaring_owner(other) != declaring_owner(implementation)
                            && supertypes_of(other).contains(&declaring_owner(implementation))
                            && crate::symbol_resolver::function_override_input_slots_match(
                                &source,
                                implementation,
                                other,
                            )
                    })
                })
                .collect::<Vec<_>>();
            let [implementation] = specific.as_slice() else {
                continue;
            };
            let own_supertypes = supertypes_of(implementation);
            let overridden = functions
                .iter()
                .filter(|function| {
                    function.flags.is_abstract
                        && function.visibility != Visibility::Private
                        && !own_supertypes.contains(&declaring_owner(function))
                        && crate::symbol_resolver::function_override_input_slots_match(
                            &source,
                            function,
                            implementation,
                        )
                })
                .collect::<Vec<_>>();
            let visibilities = overridden
                .iter()
                .map(|function| function.visibility)
                .collect::<Vec<_>>();
            if let Some((weakening, index)) =
                weakened_against(implementation.visibility, &visibilities)
            {
                reports.push((
                    weakening,
                    implementation.visibility,
                    name,
                    declaring_owner(overridden[index]),
                ));
            }
        }
        drop(source);
        let span = self.inherited_report_span(class, declaration);
        for (weakening, visibility, name, declaring) in reports {
            let owner = self.member_owner_name(class, declaring);
            self.report_weakened(weakening, visibility, (&name, owner), span);
        }
    }

    /// Report a class whose inherited implementation of a property is less visible than an
    /// abstract property it implements. Only the getter is compared: kotlinc compares no setter of
    /// an inherited intersection.
    pub(super) fn check_inherited_property_visibility(
        &mut self,
        class: (DeclId, TypeName),
        declaration: &ClassDecl,
        receiver: Ty,
    ) {
        if declaration.is_interface() {
            return;
        }
        let source = self.fed_source();
        let hierarchy = crate::symbol_resolver::applied_hierarchy(&source, receiver);
        let own = |name: &String| {
            declaration
                .body_props
                .iter()
                .any(|property| &property.name == name)
                || declaration
                    .props
                    .iter()
                    .any(|parameter| parameter.is_property && &parameter.name == name)
        };
        let mut names = hierarchy
            .iter()
            .filter_map(|(owner, _, _)| source.classifier(*owner))
            .flat_map(|classifier| {
                classifier
                    .declared_callables
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .filter(|name| !own(name))
            .collect::<Vec<_>>();
        names.sort();
        names.dedup();
        let mut reports = Vec::new();
        for name in names {
            let properties = hierarchy
                .iter()
                .flat_map(|(_, applied, _)| {
                    crate::symbol_resolver::declared_member_declarations(&source, *applied, &name)
                        .into_parts()
                        .1
                        .overloads
                })
                .filter(|property| {
                    property.kind == crate::libraries::PropKind::Member
                        && property.visibility != Visibility::Private
                })
                .collect::<Vec<_>>();
            let supertypes_of = |property: &PropertyInfo| {
                crate::symbol_resolver::applied_hierarchy(&source, Ty::obj_name(property.owner))
                    .into_iter()
                    .map(|(owner, _, _)| owner)
                    .collect::<Vec<_>>()
            };
            let implementations = properties
                .iter()
                .filter(|property| !property.getter.is_abstract)
                .collect::<Vec<_>>();
            let specific = implementations
                .iter()
                .filter(|implementation| {
                    // Any property of a subtype overrides this one, even one that re-abstracts it.
                    !properties.iter().any(|other| {
                        other.owner != implementation.owner
                            && supertypes_of(other).contains(&implementation.owner)
                    })
                })
                .collect::<Vec<_>>();
            let [implementation] = specific.as_slice() else {
                continue;
            };
            let own_supertypes = supertypes_of(implementation);
            let overridden = properties
                .iter()
                .filter(|property| {
                    property.getter.is_abstract && !own_supertypes.contains(&property.owner)
                })
                .collect::<Vec<_>>();
            let visibilities = overridden
                .iter()
                .map(|property| property.visibility)
                .collect::<Vec<_>>();
            if let Some((weakening, index)) =
                weakened_against(implementation.visibility, &visibilities)
            {
                reports.push((
                    weakening,
                    implementation.visibility,
                    overridden[index].owner,
                ));
            }
        }
        drop(source);
        let span = self.inherited_report_span(class, declaration);
        for (weakening, visibility, declaring) in reports {
            let owner = self.member_owner_name(class, declaring);
            self.report_weakened(weakening, visibility, ("accessor", owner), span);
        }
    }

    /// Where kotlinc reports an inherited member: the class name, or the whole object expression.
    fn inherited_report_span(
        &self,
        class: (DeclId, TypeName),
        declaration: &ClassDecl,
    ) -> crate::diag::Span {
        if self.file.is_anonymous_object_class(class.0) {
            declaration.span
        } else {
            declaration.name_span
        }
    }
}

fn declaring_owner(function: &FunctionInfo) -> TypeName {
    function
        .callable
        .declaration_owner
        .map_or(function.callable.owner, |owner| owner.name())
}
