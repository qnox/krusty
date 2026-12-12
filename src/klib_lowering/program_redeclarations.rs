//! The classes of the module being compiled that redeclare a library's class.
//!
//! A platform module may redeclare a class one of its libraries declares, as a platform module's
//! `class Some` replaces a common module's. kotlinc links a program with one declaration per
//! signature, and the module being compiled keeps every signature it declares: a library body's
//! construction, type test or object read of the class reaches the module's own declaration, as
//! one of the module's own files does. A unit lowering such a body materializes none of the
//! library's class and names the module's declarations in the forms another file of the module
//! names them. The program links a member's signature to the module's member of the same class
//! with the same name and parameters, which is what the signature identifies.

use crate::fir::{CallableId, DeclarationId, PropertyId};
use crate::fx_hash::HashMap;
use crate::ir::{
    IrFile, IrModuleCallable, IrModuleClassifier, IrModuleConstructor, IrModuleProperty,
};
use crate::types::{Ty, TypeName};

/// The module's classes that redeclare a library class, each with the members the file declaring
/// it publishes.
#[derive(Clone, Debug, Default)]
pub struct ProgramRedeclarations {
    classes: HashMap<TypeName, Option<IrModuleClassifier>>,
    constructors: HashMap<TypeName, Vec<ProgramConstructor>>,
    properties: HashMap<TypeName, Vec<(PropertyId, IrModuleProperty)>>,
    functions: HashMap<TypeName, Vec<(CallableId, IrModuleCallable)>>,
}

/// One constructor of a redeclaring class: the module's checked declaration and the record every
/// file constructing it copies.
#[derive(Clone, Debug)]
pub(crate) struct ProgramConstructor {
    pub(crate) declaration: DeclarationId,
    pub(crate) record: IrModuleConstructor,
}

impl ProgramRedeclarations {
    /// The module redeclares `classes`.
    pub fn new(classes: impl IntoIterator<Item = TypeName>) -> Self {
        Self {
            classes: classes.into_iter().map(|class| (class, None)).collect(),
            ..Self::default()
        }
    }

    /// The members `ir`, a checked file of the module, declares of the classes the module
    /// redeclares: the file declaring such a class publishes the records of all of them.
    pub fn add_declared_members(&mut self, ir: &IrFile) {
        for class in ir.classes.iter().map(|class| class.fq_name) {
            if let Some(record) = self.classes.get_mut(&class) {
                *record = ir.referenced_module_classifiers.get(&class).copied();
            }
        }
        for &declaration in ir.checked_constructor_bodies.keys() {
            if let Some(record) = ir.module_constructions.records.get(&declaration) {
                if self.classes.contains_key(&record.owner) {
                    self.constructors
                        .entry(record.owner)
                        .or_default()
                        .push(ProgramConstructor {
                            declaration,
                            record: record.clone(),
                        });
                }
            }
        }
        for (&property, record) in &ir.referenced_module_properties {
            if let Some(owner) = record
                .owner
                .filter(|owner| self.classes.contains_key(owner))
            {
                if ir.checked_properties.contains_key(&property) {
                    self.properties
                        .entry(owner)
                        .or_default()
                        .push((property, record.clone()));
                }
            }
        }
        for (&callable, record) in &ir.referenced_module_callables {
            if let Some(owner) = record
                .owner
                .filter(|owner| self.classes.contains_key(owner))
            {
                if ir.checked_callable_functions.contains_key(&callable) {
                    self.functions
                        .entry(owner)
                        .or_default()
                        .push((callable, record.clone()));
                }
            }
        }
    }

    /// Whether the module redeclares `classifier`.
    pub(crate) fn redeclares(&self, classifier: TypeName) -> bool {
        self.classes.contains_key(&classifier)
    }

    /// The record of `classifier`, a class the module redeclares, which a library body reading
    /// it as an object's value or testing a value against it names.
    pub(crate) fn classifier(&self, classifier: TypeName) -> Option<IrModuleClassifier> {
        self.classes.get(&classifier).copied().flatten()
    }

    /// The module's property `name` of `classifier`, without an extension receiver or context
    /// parameters, which a library accessor of that class's property of that name links to.
    pub(crate) fn property(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Option<&(PropertyId, IrModuleProperty)> {
        self.properties
            .get(&classifier)?
            .iter()
            .find(|(_, record)| {
                record.name == name
                    && record.extension_receiver.is_none()
                    && record.context_parameters.is_empty()
            })
    }

    /// The module's member function `name` of `classifier` taking `parameters`, which a library
    /// member of that class with that name and those parameters links to.
    pub(crate) fn function(
        &self,
        classifier: TypeName,
        name: &str,
        parameters: &[Ty],
    ) -> Option<&(CallableId, IrModuleCallable)> {
        self.functions.get(&classifier)?.iter().find(|(_, record)| {
            &*record.name == name
                && &*record.parameters == parameters
                && !record.parameter_identities.iter().any(|parameter| {
                    matches!(
                        parameter.role,
                        crate::ir::IrParameterRole::ExtensionReceiver
                            | crate::ir::IrParameterRole::ContextValue
                            | crate::ir::IrParameterRole::AnonymousContextParameter { .. }
                            | crate::ir::IrParameterRole::ContextReceiver { .. }
                    )
                })
        })
    }

    /// The module's constructor of `classifier` taking `parameters`, which a library constructor
    /// of that class with those parameters links to.
    pub(crate) fn constructor(
        &self,
        classifier: TypeName,
        parameters: &[Ty],
    ) -> Option<&ProgramConstructor> {
        self.constructors
            .get(&classifier)?
            .iter()
            .find(|constructor| &*constructor.record.parameters == parameters)
    }
}
