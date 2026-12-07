//! Classifier-associated declarations: `companion { … }` block members, written
//! `companion fun/val C.name` declarations, and the receiver-less properties a platform associates
//! with a classifier (a Java static field, a companion `@JvmField`).
//!
//! Such a declaration is named through a classifier coordinate and has no value operand. Providers
//! publish it in the classifier's namespace as a receiver-less candidate carrying
//! `associated_classifier`. A dependency's written `companion fun/val C.name` is published with its
//! package instead and joins them once this file's scope brings that name in. These queries
//! collect those candidates for the two ways Kotlin names them. A qualified `C.name` sees only `C`'s own declarations, while the static scope opened by a
//! class body or a companion-associated declaration also sees those of `C`'s supertypes, the nearer
//! classifier shadowing the farther one through each candidate's `receiver_rank`.

use crate::assignable::{is_subtype, TyCtx};
use crate::libraries::{FunctionInfo, PropertyInfo};
use crate::symbol_source::{SymbolNamespace, SymbolSource as _};
use crate::types::{Ty, TypeName, Visibility};

use super::{direct_supertypes, SourceOracle, SymbolResolver};

impl SymbolResolver<'_> {
    /// The receiver-less property `internal.name` names: the one `internal`'s namespace record
    /// publishes as associated with it.
    pub fn associated_property(&self, internal: TypeName, name: &str) -> Option<PropertyInfo> {
        self.associated_property_where(internal, name, PropertyInfo::readable)
    }

    pub(crate) fn associated_property_for_write(
        &self,
        internal: TypeName,
        name: &str,
    ) -> Option<PropertyInfo> {
        self.associated_property_where(internal, name, PropertyInfo::write_selectable)
    }

    fn associated_property_where(
        &self,
        internal: TypeName,
        name: &str,
        available: impl Fn(&PropertyInfo) -> bool,
    ) -> Option<PropertyInfo> {
        self.associated_property_declarations(internal, name)
            .into_iter()
            .find(|property| available(property))
    }

    /// The properties associated with `classifier` under `name`: those its namespace publishes,
    /// then the written `companion val C.name` declarations this file's scope brings in.
    fn associated_property_declarations(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Vec<PropertyInfo> {
        let mut properties = self
            .src
            .symbols(SymbolNamespace::Classifier(classifier), name)
            .callables
            .properties()
            .iter()
            .filter(|property| property.associated_classifier == Some(classifier))
            .cloned()
            .collect::<Vec<_>>();
        properties.extend(self.scoped_companion_extensions(classifier, name).1);
        properties
    }

    /// Provider-normalized classifier property visible from this resolver's lexical access site.
    /// The declaration may be realized however the platform chooses; this operation deals only in
    /// Kotlin property shape and source visibility.
    pub(crate) fn accessible_classifier_associated_property(
        &self,
        internal: TypeName,
        name: &str,
    ) -> Option<PropertyInfo> {
        self.associated_property(internal, name)
            .filter(|property| self.associated_property_accessible(property))
    }

    /// Whether an associated property's declaration is visible from this resolver's lexical
    /// access site. A current-module declaration is in this module; a dependency's `internal` one
    /// is visible only through the provider's friend-module rule, and its `private` one never.
    pub(crate) fn associated_property_accessible(&self, property: &PropertyInfo) -> bool {
        if self.visibility_suppressed {
            return true;
        }
        let current_module = property.source_key.is_some() || property.stable_declaration.is_some();
        match property.visibility {
            Visibility::Public => true,
            Visibility::Internal => {
                current_module
                    || self
                        .module
                        .is_some_and(|module| module.classifier(property.owner).is_some())
                    || self
                        .lib
                        .dependency_access_policy()
                        .internal_callable_accessible_in(
                            self.access_file,
                            property.getter.external_identity,
                            property.owner,
                        )
            }
            Visibility::PackagePrivate => self.package_private_member_accessible(property.owner),
            Visibility::Private => property
                .associated_access_owner
                .map_or(current_module, |owner| self.lexically_inside(owner)),
            Visibility::Protected => property
                .associated_access_owner
                .filter(|&owner| property.associated_classifier == Some(owner))
                .map_or_else(
                    || self.in_protected_scope_of(property.owner),
                    |owner| self.protected_companion_block_member_accessible(owner),
                ),
        }
    }

    /// The associated functions `classifier.name(…)` names: `classifier`'s own, accessible here.
    pub(crate) fn classifier_associated_callables(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Vec<FunctionInfo> {
        self.associated_functions_of(classifier, name, 0)
    }

    /// The associated property `classifier.name` names, if `classifier` declares one.
    pub(crate) fn classifier_associated_properties(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Vec<PropertyInfo> {
        self.associated_properties_of(classifier, name, 0)
    }

    /// The functions named `name` in `classifier`'s static scope: the associated functions and the
    /// classifier statics (a Java static method) of `classifier` and its supertypes, each ranked by
    /// the supertype distance of its classifier.
    pub(crate) fn static_scope_associated_callables(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Vec<FunctionInfo> {
        self.static_scope_classifiers(classifier)
            .into_iter()
            .flat_map(|(owner, rank)| {
                let mut functions = self.associated_functions_of(owner, name, rank);
                functions.extend(self.classifier_statics_of(owner, name, rank));
                functions
            })
            .collect()
    }

    /// `owner`'s own classifier statics named `name` that are accessible here. A supertype's
    /// statics belong to a subclass's static scope only where the provider says they are
    /// inherited: a Java class's are, a Java interface's are not (`Facet.marker()` stays
    /// qualified).
    fn classifier_statics_of(&self, owner: TypeName, name: &str, rank: u32) -> Vec<FunctionInfo> {
        let Some(classifier) = self
            .src
            .classifier(owner)
            .filter(|_| rank == 0 || self.lib.inherits_classifier_callables(owner))
        else {
            return Vec::new();
        };
        classifier
            .classifier_callables(owner)
            .into_iter()
            .filter(|member| {
                member.name == name
                    && member.associated_classifier.is_none()
                    && member.is_classifier_static()
            })
            .map(|member| {
                let mut function =
                    FunctionInfo::classifier_member(super::FnKind::Member, owner, member);
                function.receiver_rank = rank;
                function
            })
            .filter(|function| self.classifier_static_accessible(function, owner))
            .collect()
    }

    fn classifier_static_accessible(&self, function: &FunctionInfo, owner: TypeName) -> bool {
        if self.visibility_suppressed {
            return true;
        }
        match function.visibility {
            Visibility::PackagePrivate => self.package_private_member_accessible(owner),
            Visibility::Protected => self.lexical_classes.iter().copied().any(|enclosing| {
                is_subtype(
                    &TyCtx::new(),
                    &SourceOracle(&self.src),
                    Ty::obj_name(enclosing),
                    Ty::obj_name(owner),
                )
            }),
            _ => self.non_member_callable_accessible(function),
        }
    }

    /// The associated properties named `name` in `classifier`'s static scope, nearest classifier
    /// first.
    pub(crate) fn static_scope_associated_properties(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Vec<PropertyInfo> {
        self.static_scope_classifiers(classifier)
            .into_iter()
            .flat_map(|(owner, rank)| self.associated_properties_of(owner, name, rank))
            .collect()
    }

    fn associated_functions_of(
        &self,
        classifier: TypeName,
        name: &str,
        rank: u32,
    ) -> Vec<FunctionInfo> {
        self.associated_function_declarations(classifier, name)
            .into_iter()
            .filter(|function| self.associated_function_accessible(function))
            .map(|mut function| {
                function.receiver_rank = rank;
                function
            })
            .collect()
    }

    /// All declarations on this exact classifier coordinate, before lexical access filtering.
    /// Callers use this only to preserve the selected declaration's access diagnostic after the
    /// accessible family is empty; applicability and overload selection never see these entries.
    pub(crate) fn associated_function_declarations(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Vec<FunctionInfo> {
        let mut functions = self
            .src
            .symbols(SymbolNamespace::Classifier(classifier), name)
            .callables
            .functions()
            .iter()
            .filter(|function| function.associated_classifier == Some(classifier))
            .cloned()
            .collect::<Vec<_>>();
        functions.extend(self.scoped_companion_extensions(classifier, name).0);
        functions
    }

    pub(crate) fn associated_function_accessible(&self, function: &FunctionInfo) -> bool {
        self.non_member_callable_accessible(function)
    }

    pub(super) fn block_member_accessible(
        &self,
        visibility: Visibility,
        owner: TypeName,
    ) -> Option<bool> {
        match visibility {
            Visibility::Private => Some(self.lexically_inside(owner)),
            Visibility::Protected => Some(self.protected_companion_block_member_accessible(owner)),
            _ => None,
        }
    }

    fn protected_companion_block_member_accessible(&self, owner: TypeName) -> bool {
        self.lexically_inside(owner)
            || (self.inherits_protected_companion_block_access && self.in_protected_scope_of(owner))
    }

    fn in_protected_scope_of(&self, owner: TypeName) -> bool {
        self.lexical_classes.iter().copied().any(|enclosing| {
            is_subtype(
                &TyCtx::new(),
                &SourceOracle(&self.src),
                Ty::obj_name(enclosing),
                Ty::obj_name(owner),
            )
        })
    }

    fn lexically_inside(&self, owner: TypeName) -> bool {
        self.lexical_classes
            .iter()
            .copied()
            .any(|enclosing| enclosing.same_or_nested_within(owner))
    }

    fn associated_properties_of(
        &self,
        classifier: TypeName,
        name: &str,
        rank: u32,
    ) -> Vec<PropertyInfo> {
        // An enum entry's static field is published too, but the entry is not a property.
        if self
            .src
            .classifier(classifier)
            .is_some_and(|shape| shape.is_enum_entry(name))
        {
            return Vec::new();
        }
        self.associated_property_declarations(classifier, name)
            .into_iter()
            .filter(|property| self.associated_property_accessible(property))
            .map(|mut property| {
                property.receiver_rank = rank;
                property
            })
            .collect()
    }

    /// `classifier` and its supertypes, breadth first, each with its supertype distance.
    fn static_scope_classifiers(&self, classifier: TypeName) -> Vec<(TypeName, u32)> {
        let mut seen = crate::fx_hash::HashSet::from_iter([classifier]);
        let mut classifiers = vec![(classifier, 0)];
        let mut frontier = vec![Ty::obj_name(classifier)];
        let mut rank = 1;
        while !frontier.is_empty() {
            let mut next = Vec::new();
            for supertype in frontier
                .into_iter()
                .flat_map(|current| direct_supertypes(&self.src, current))
            {
                let Some(owner) = supertype.kotlin_class_internal() else {
                    continue;
                };
                if seen.insert(owner) {
                    classifiers.push((owner, rank));
                    next.push(supertype);
                }
            }
            frontier = next;
            rank += 1;
        }
        classifiers
    }
}
