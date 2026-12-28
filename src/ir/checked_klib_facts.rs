//! Immutable checked facts of the reached KLIB body graph.
//!
//! Resolution collects these records before backend entry. Consumers read the same semantic
//! snapshot; it contains no provider reference or lookup operation.

use super::checked_member_call_edge::CheckedMemberCallEdge;
use crate::assignable::TypeOracle;
use crate::fx_hash::HashMap;
use crate::libraries::LibraryType;
use crate::types::{Ty, TyKind, TypeName, TypeVariance};
use std::sync::Arc;

/// Declaration facts of one selected dependency graph, separate from executable body roots.
#[derive(Debug, Default)]
pub struct CheckedKlibDependencyFacts {
    builtin_implementations:
        HashMap<crate::fir::ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>>,
    member_edges: HashMap<crate::libraries::KlibDependencyCallable, CheckedMemberCallEdge>,
    type_hierarchy: Option<CheckedKlibTypeFacts>,
    sam_declarations: HashMap<super::KlibSamKey, super::CheckedKlibSamDeclaration>,
    /// The selected `kotlin.enums.enumEntries(Array)`: the checked edge of an enum's synthetic
    /// `entries` body, which Kotlin builds from the enum's `values()` on every target.
    enum_entries_factory: Option<crate::libraries::KlibDependencyCallable>,
    /// Owning tests observe exact constructor reachability without reimplementing the graph walk.
    #[cfg(any(test, feature = "test-support"))]
    reached_constructors: crate::fx_hash::HashSet<crate::libraries::KlibDependencyCallable>,
}

impl CheckedKlibDependencyFacts {
    pub fn new(
        builtin_implementations: HashMap<
            crate::fir::ExternalCallableId,
            Box<[crate::fir::BuiltinImplementation]>,
        >,
        member_edges: HashMap<crate::libraries::KlibDependencyCallable, CheckedMemberCallEdge>,
        type_hierarchy: Option<CheckedKlibTypeFacts>,
    ) -> Self {
        Self {
            builtin_implementations,
            member_edges,
            type_hierarchy,
            sam_declarations: HashMap::default(),
            enum_entries_factory: None,
            #[cfg(any(test, feature = "test-support"))]
            reached_constructors: crate::fx_hash::HashSet::default(),
        }
    }

    pub fn with_sam_declarations(
        mut self,
        declarations: HashMap<super::KlibSamKey, super::CheckedKlibSamDeclaration>,
    ) -> Self {
        self.sam_declarations = declarations;
        self
    }

    pub fn with_enum_entries_factory(
        mut self,
        factory: Option<crate::libraries::KlibDependencyCallable>,
    ) -> Self {
        self.enum_entries_factory = factory;
        self
    }

    pub fn enum_entries_factory(&self) -> Option<&crate::libraries::KlibDependencyCallable> {
        self.enum_entries_factory.as_ref()
    }

    pub fn sam_declarations(
        &self,
    ) -> &HashMap<super::KlibSamKey, super::CheckedKlibSamDeclaration> {
        &self.sam_declarations
    }

    pub fn builtin_implementations(
        &self,
    ) -> &HashMap<crate::fir::ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>> {
        &self.builtin_implementations
    }

    pub fn member_edges(
        &self,
    ) -> &HashMap<crate::libraries::KlibDependencyCallable, CheckedMemberCallEdge> {
        &self.member_edges
    }

    pub fn type_hierarchy(&self) -> Option<&CheckedKlibTypeFacts> {
        self.type_hierarchy.as_ref()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn record_reached_constructor(
        &mut self,
        identity: crate::libraries::KlibDependencyCallable,
    ) {
        self.reached_constructors.insert(identity);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reached_constructors(
        &self,
    ) -> &crate::fx_hash::HashSet<crate::libraries::KlibDependencyCallable> {
        &self.reached_constructors
    }
}

/// Provider-normalized class facts reachable from the serialized types a checker selected.
#[derive(Clone, Default)]
pub struct CheckedKlibTypeFacts {
    classifiers: HashMap<TypeName, Arc<LibraryType>>,
    actualized_expects: HashMap<TypeName, TypeName>,
    flexible_upper_bounds: HashMap<TypeName, TypeName>,
    type_variable_bounds: HashMap<String, Box<[Ty]>>,
}

impl CheckedKlibTypeFacts {
    pub fn from_records(
        classifiers: HashMap<TypeName, Arc<LibraryType>>,
        actualized_expects: HashMap<TypeName, TypeName>,
        flexible_upper_bounds: HashMap<TypeName, TypeName>,
        type_variable_bounds: HashMap<String, Box<[Ty]>>,
    ) -> Self {
        Self {
            classifiers,
            actualized_expects,
            flexible_upper_bounds,
            type_variable_bounds,
        }
    }

    fn classifier(&self, identity: TypeName) -> Option<&Arc<LibraryType>> {
        let identity = self
            .actualized_expects
            .get(&identity)
            .copied()
            .unwrap_or(identity);
        self.classifiers.get(&identity)
    }
}

impl std::fmt::Debug for CheckedKlibTypeFacts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CheckedKlibTypeFacts")
            .field("classifiers", &self.classifiers.len())
            .field("actualized_expects", &self.actualized_expects.len())
            .field("flexible_upper_bounds", &self.flexible_upper_bounds.len())
            .field("type_variable_bounds", &self.type_variable_bounds.len())
            .finish()
    }
}

impl TypeOracle for CheckedKlibTypeFacts {
    fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
        if let TyKind::Fun(_) = ty.non_null().kind() {
            return vec![
                crate::libraries::function_classifiers::supertype_classifier(ty.non_null()),
            ];
        }
        let Some(identity) = ty.kotlin_class_internal() else {
            return Vec::new();
        };
        let Some(classifier) = self.classifier(identity) else {
            return Vec::new();
        };
        crate::assignable::classifier_supertypes(classifier, ty, &|name| {
            self.classifier(name).map(|classifier| {
                (
                    classifier.type_params().clone(),
                    classifier.type_param_bounds().clone(),
                )
            })
        })
    }

    fn same_class_name(&self, left: TypeName, right: TypeName) -> bool {
        left == right
            || self.actualized_expects.get(&left).copied().unwrap_or(left)
                == self
                    .actualized_expects
                    .get(&right)
                    .copied()
                    .unwrap_or(right)
    }

    fn type_param_variance(&self, owner: TypeName, index: usize) -> TypeVariance {
        self.classifier(owner)
            .and_then(|classifier| classifier.type_param_variances().get(index).copied())
            .unwrap_or_default()
    }

    fn type_param_upper_bounds(&self, owner: TypeName, index: usize) -> Vec<Ty> {
        self.classifier(owner)
            .and_then(|classifier| classifier.type_param_bounds().get(index).cloned())
            .filter(|bounds| !bounds.is_empty())
            .unwrap_or_else(|| vec![Ty::nullable(Ty::obj("kotlin/Any"))])
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        let TyKind::Obj(owner, arguments) = lower.kind() else {
            return lower;
        };
        let Some(upper) = self.flexible_upper_bounds.get(&owner).copied() else {
            return lower;
        };
        Ty::obj_args_name(upper, arguments.as_slice())
    }

    fn type_variable_bounds(&self, name: &str) -> Vec<Ty> {
        self.type_variable_bounds
            .get(name)
            .map_or_else(Vec::new, |bounds| bounds.to_vec())
    }
}
