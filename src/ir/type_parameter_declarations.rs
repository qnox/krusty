//! Every type-parameter declaration record a file's common IR carries.
//!
//! A type-parameter occurrence names its declaration by semantic identity. The declaration's
//! complete written bounds travel separately: with the file's own generic functions and classes,
//! with the formals a body captures, and with each module declaration the file calls, copied from
//! the declaring source. A backend that needs those bounds for an occurrence finds them here.

use super::type_reflection::type_parameters_named_by;
use super::{IrFile, Ty};
use crate::fx_hash::{HashMap, HashSet};
use crate::types::TyParamName;

/// Declaration metadata retained for a type-parameter occurrence in checked IR.
#[derive(Clone, Copy, Debug)]
pub struct TypeParameterDeclaration<'a> {
    pub name: &'a str,
    pub semantic_name: &'a str,
    pub bounds: &'a [(Ty, bool)],
    pub variance: crate::types::TypeVariance,
    pub reified: bool,
}

impl IrFile {
    /// Each declaration record this file holds, as its semantic identity and complete written
    /// bounds. One identity may be listed by more than one record; each copy carries the same
    /// checked bounds.
    pub fn type_parameter_declarations(&self) -> Vec<(&str, &[(Ty, bool)])> {
        self.type_parameter_records()
            .map(|record| (record.semantic_name, record.bounds))
            .collect()
    }

    /// The checked declaration an occurrence names, whether owned here or by a referenced unit.
    pub fn type_parameter_declaration(
        &self,
        identity: crate::types::TyParamName,
    ) -> Option<TypeParameterDeclaration<'_>> {
        self.type_parameter_records()
            .find(|record| record.semantic_name == identity.as_str())
    }

    /// The text naming the declaration that owns a type parameter, which `KTypeParameter`
    /// equality and hashing include: a referenced declaration or the class declaring it.
    pub fn type_parameter_container(
        &self,
        identity: TyParamName,
    ) -> Result<Option<String>, super::reflected_type_parameters::UnreflectableTypeParameters> {
        use super::reflected_type_parameters::{
            module_callable_type_parameters, module_property_type_parameters,
        };
        let declares = |parameters: &[super::IrCallableTypeParameter],
                        owner: &[super::IrCallableTypeParameter]| {
            parameters
                .iter()
                .chain(owner)
                .any(|parameter| parameter.semantic_name == identity.as_str())
        };
        for callable in self.referenced_module_callables.values() {
            if declares(&callable.type_parameters, &callable.owner_type_parameters) {
                let scope = module_callable_type_parameters(callable)?;
                return Ok(
                    scope.and_then(|scope| scope.container(identity.as_str()).map(str::to_owned))
                );
            }
        }
        for property in self.referenced_module_properties.values() {
            if declares(&property.type_parameters, &property.owner_type_parameters) {
                let scope = module_property_type_parameters(property)?;
                return Ok(
                    scope.and_then(|scope| scope.container(identity.as_str()).map(str::to_owned))
                );
            }
        }
        Ok(None)
    }

    fn type_parameter_records(&self) -> impl Iterator<Item = TypeParameterDeclaration<'_>> {
        let declared = self
            .signatures
            .values()
            .chain(self.class_signatures.values())
            .flat_map(|signature| &signature.type_params)
            .chain(self.callable_bound_type_parameters.values().flatten())
            .chain(self.type_reflection.type_parameter_declarations())
            .map(|parameter| TypeParameterDeclaration {
                name: &parameter.name,
                semantic_name: &parameter.semantic_name,
                bounds: &parameter.bounds,
                variance: parameter.variance,
                reified: parameter.reified,
            });
        let referenced = self
            .referenced_module_callables
            .values()
            .flat_map(|callable| {
                callable
                    .type_parameters
                    .iter()
                    .chain(&callable.owner_type_parameters)
            })
            .chain(
                self.referenced_module_properties
                    .values()
                    .flat_map(|property| {
                        property
                            .type_parameters
                            .iter()
                            .chain(&property.owner_type_parameters)
                    }),
            )
            .chain(
                self.module_constructions
                    .records
                    .values()
                    .flat_map(|constructor| &constructor.owner_type_parameters),
            )
            .map(|parameter| TypeParameterDeclaration {
                name: &parameter.name,
                semantic_name: &parameter.semantic_name,
                bounds: &parameter.bounds,
                variance: parameter.variance,
                reified: parameter.reified,
            });
        declared.chain(referenced)
    }

    /// Whether following this parameter's declared bounds reaches a cycle.
    pub fn type_parameter_has_recursive_bounds(&self, parameter: TyParamName) -> bool {
        self.search_type_parameter_bounds(parameter, None)
    }

    /// Whether following this parameter's declared bounds reaches the specified parameter.
    pub fn type_parameter_bounds_reach(&self, parameter: TyParamName, owner: TyParamName) -> bool {
        self.search_type_parameter_bounds(parameter, Some(owner))
    }

    fn search_type_parameter_bounds(
        &self,
        parameter: TyParamName,
        owner: Option<TyParamName>,
    ) -> bool {
        fn matches<'a>(
            name: &'a str,
            owner: Option<&str>,
            declarations: &HashMap<&'a str, &[(Ty, bool)]>,
            active: &mut HashSet<&'a str>,
            complete: &mut HashSet<&'a str>,
        ) -> bool {
            if complete.contains(name) {
                return false;
            }
            if !active.insert(name) {
                return owner.is_none();
            }
            let mut mentioned = Vec::new();
            for &(bound, _) in declarations.get(name).copied().unwrap_or(&[]) {
                type_parameters_named_by(bound, &mut mentioned);
            }
            if mentioned.into_iter().any(|name| {
                owner == Some(name) || matches(name, owner, declarations, active, complete)
            }) {
                return true;
            }
            active.remove(name);
            complete.insert(name);
            false
        }

        let declarations = self.type_parameter_declarations().into_iter().collect();
        matches(
            parameter.as_str(),
            owner.map(|name| name.as_str()),
            &declarations,
            &mut HashSet::default(),
            &mut HashSet::default(),
        )
    }
}
