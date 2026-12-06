//! Every type-parameter declaration record a file's common IR carries.
//!
//! A type-parameter occurrence names its declaration by semantic identity. The declaration's
//! complete written bounds travel separately: with the file's own generic functions and classes,
//! with the formals a body captures, and with each module declaration the file calls, copied from
//! the declaring source. A backend that needs those bounds for an occurrence finds them here.

use super::{IrFile, Ty};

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
}
