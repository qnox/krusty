use crate::fx_hash::{HashMap, HashSet};

use crate::types::{Ty, TypeName};

use super::expression_copy::InheritedFacts;
use super::{ExprId, IrFile};

/// Target-neutral semantic facts captured before a backend erases value-class identities.
#[derive(Default)]
pub(super) struct ValueClassConstructorFacts {
    /// Classes whose primary constructor has a value-class-typed parameter.
    primary_owners: HashSet<TypeName>,
    /// Primary-constructor parameter types as declared, for Kotlin metadata.
    primary_declared_params: HashMap<TypeName, Vec<Ty>>,
    /// Exact selected constructions whose declared parameter list mentions a value class.
    parameter_constructions: HashSet<ExprId>,
    /// Constructor delegations whose selected target declares a value-class parameter, by the
    /// delegating class and constructor: `None` its primary's superclass call, `Some(n)` its
    /// `n`th secondary's `this(…)` or `super(…)`.
    parameter_delegations: HashSet<(TypeName, Option<u32>)>,
}

impl ValueClassConstructorFacts {
    pub(super) fn remap_classifier_identities(
        &mut self,
        names: &HashMap<TypeName, TypeName>,
        remap_ty: impl Fn(Ty) -> Ty,
    ) {
        self.parameter_delegations = std::mem::take(&mut self.parameter_delegations)
            .into_iter()
            .map(|(owner, ctor)| (names.get(&owner).copied().unwrap_or(owner), ctor))
            .collect();
        self.primary_owners = std::mem::take(&mut self.primary_owners)
            .into_iter()
            .map(|owner| names.get(&owner).copied().unwrap_or(owner))
            .collect();
        self.primary_declared_params = std::mem::take(&mut self.primary_declared_params)
            .into_iter()
            .map(|(owner, parameters)| {
                (
                    names.get(&owner).copied().unwrap_or(owner),
                    parameters.into_iter().map(&remap_ty).collect(),
                )
            })
            .collect();
    }
}

impl IrFile {
    pub fn mark_value_param_ctor(&mut self, internal: &str) {
        self.mark_value_param_ctor_name(crate::types::type_name(internal));
    }

    pub fn mark_value_param_ctor_name(&mut self, internal: TypeName) {
        self.value_class_constructor_facts
            .primary_owners
            .insert(internal);
    }

    pub fn has_value_param_ctor(&self, internal: &str) -> bool {
        self.value_class_constructor_facts
            .primary_owners
            .contains(&crate::types::type_name(internal))
    }

    /// [`Self::has_value_param_ctor`] for a class identity.
    pub fn has_value_param_ctor_of(&self, owner: crate::types::TypeName) -> bool {
        self.value_class_constructor_facts
            .primary_owners
            .contains(&owner)
    }

    pub fn mark_value_class_parameter_construction(&mut self, call: ExprId) {
        self.value_class_constructor_facts
            .parameter_constructions
            .insert(call);
    }

    pub fn has_value_class_parameter_construction(&self, call: ExprId) -> bool {
        self.value_class_constructor_facts
            .parameter_constructions
            .contains(&call)
    }

    pub fn mark_value_class_parameter_delegation(&mut self, class: TypeName, ctor: Option<u32>) {
        self.value_class_constructor_facts
            .parameter_delegations
            .insert((class, ctor));
    }

    pub fn has_value_class_parameter_delegation(&self, class: TypeName, ctor: Option<u32>) -> bool {
        self.value_class_constructor_facts
            .parameter_delegations
            .contains(&(class, ctor))
    }

    pub fn record_vc_ctor_declared_params(&mut self, internal: TypeName, declared: Vec<Ty>) {
        self.value_class_constructor_facts
            .primary_declared_params
            .insert(internal, declared);
    }

    pub fn vc_ctor_declared_params(&self, internal: TypeName) -> Option<&[Ty]> {
        self.value_class_constructor_facts
            .primary_declared_params
            .get(&internal)
            .map(Vec::as_slice)
    }

    pub(super) fn vc_ctor_declared_param_types(&self) -> impl Iterator<Item = Ty> + '_ {
        self.value_class_constructor_facts
            .primary_declared_params
            .values()
            .flatten()
            .copied()
    }
}

impl InheritedFacts for ValueClassConstructorFacts {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        // The primary-constructor facts belong to classes, not to expressions.
        let Self {
            primary_owners: _,
            primary_declared_params: _,
            parameter_delegations: _,
            parameter_constructions,
        } = self;
        parameter_constructions.inherit(source, target);
    }

    fn relocate(&mut self, source: ExprId, target: ExprId) {
        let Self {
            primary_owners: _,
            primary_declared_params: _,
            parameter_delegations: _,
            parameter_constructions,
        } = self;
        parameter_constructions.relocate(source, target);
    }

    fn truncate_from(&mut self, first: ExprId) {
        self.parameter_constructions.truncate_from(first);
    }
}
