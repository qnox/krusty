//! Realize the checked callable-reference identity without inspecting its invocation adapter.

use crate::callable_references::{Declaration, ReferenceKind};
use krusty::ir::{IrCallableReference, IrCallableReferenceTarget as Target, IrReferencedProperty};

use super::*;

/// The classifier-owned callables a reference may name, by the operation that tells them apart.
const ENUM_VALUE_OF: u8 = 0;
const SAM_CONSTRUCTOR: u8 = 1;
const ENUM_ENTRIES: u8 = 2;
const ARRAY_CONSTRUCTOR: u8 = 3;
/// A function value converted to a functional interface, which is equal to another conversion to
/// the same interface of an equal function value.
const SAM_CONVERSION: u8 = 4;

impl Body<'_> {
    /// What `==` compares of a functional interface's conversion of the function value it
    /// captures first: the interface, and that value. Only a conversion of a function VALUE has
    /// one; a lambda converted in place stays equal only to itself.
    pub(super) fn sam_conversion_equality(
        &mut self,
        target: &krusty::ir::IrSamTarget,
        captures: usize,
    ) -> Result<super::function_values::FunctionEquality, Unsupported> {
        if !target.compares_wrapped_value(captures) {
            return Ok(super::function_values::FunctionEquality::Identity);
        }
        let kind = self.runtime.callable_references.kind(ReferenceKind {
            declaration: Declaration::Classifier {
                classifier: target.classifier,
                operation: SAM_CONVERSION,
            },
            bound: true,
            reflection_owner: None,
            arity: target.parameters.len(),
            adapted: false,
            adaptation_flags: 0,
        })?;
        Ok(super::function_values::FunctionEquality::Declaration {
            kind,
            receiver: Some(0),
            contexts: 0,
        })
    }

    pub(super) fn callable_reference_kind(
        &mut self,
        reference: &IrCallableReference,
    ) -> Result<i32, Unsupported> {
        let declaration = match &reference.target {
            Target::Module(callable) => Declaration::Source {
                module: self.module_name.to_owned(),
                callable: *callable,
            },
            Target::External { declaration, .. } => {
                let fact = self.callables.callable(*declaration);
                // A function value's `invoke` is the one semantic operation `Target::FunctionInvoke`
                // names; the compiler declares it on the builtin function classifier, so no
                // library serializes a dependency identity for it.
                if fact.and_then(|fact| fact.semantic_role)
                    == Some(krusty::types::SemanticCallRole::KotlinFunctionInvoke)
                {
                    Declaration::Invoke {
                        arity: reference.declaration_parameters.len(),
                        suspend: reference.declaration_suspend,
                    }
                } else {
                    let identity = fact
                        .and_then(|fact| fact.dependency_callable.as_ref())
                        .ok_or(
                            "a callable reference without its module-qualified dependency identity",
                        )?;
                    Declaration::Dependency(identity.clone())
                }
            }
            Target::Local { function, .. } => Declaration::Local {
                file: self.reference_file,
                function: *function,
            },
            Target::Constructor { classifier, .. } => Declaration::Constructor {
                classifier: *classifier,
                parameters: reference.declaration_parameters.clone(),
                result: reference.declaration_result,
            },
            Target::FunctionValueConversion { ordinal } => Declaration::Conversion {
                ordinal: *ordinal,
                parameters: reference.declaration_parameters.clone(),
                result: reference.declaration_result,
                suspend: reference.declaration_suspend,
            },
            // A property read as a function value is the property reference, equal to every other
            // reference to the same property. Its adapter only performs the read.
            Target::Property(property) => match property.referenced_property() {
                Some(IrReferencedProperty::Module(property)) => Declaration::Property {
                    module: self.module_name.to_owned(),
                    property,
                },
                Some(IrReferencedProperty::External(property)) => {
                    let identity = self
                        .callables
                        .property(property)
                        .and_then(|fact| self.callables.callable(fact.getter))
                        .and_then(|fact| fact.dependency_callable.as_ref())
                        .ok_or(
                            "a property reference without its module-qualified dependency identity",
                        )?;
                    Declaration::Dependency(identity.clone())
                }
                None => match &property.target {
                    // A property a plugin emits is read through its generated getter, which this
                    // file declares.
                    krusty::fir::FirPropertyReferenceTarget::Emitted { getter, .. } => {
                        Declaration::Local {
                            file: self.reference_file,
                            function: *getter,
                        }
                    }
                    krusty::fir::FirPropertyReferenceTarget::Classifier {
                        owner,
                        property: krusty::fir::FirClassifierProperty::EnumEntries,
                        ..
                    } => Declaration::Classifier {
                        classifier: *owner,
                        operation: ENUM_ENTRIES,
                    },
                    _ => {
                        return Err(
                            "a property read as a function value without its property declaration"
                                .into(),
                        );
                    }
                },
            },
            Target::FunctionInvoke => Declaration::Invoke {
                arity: reference.declaration_parameters.len(),
                suspend: reference.declaration_suspend,
            },
            Target::Classifier {
                classifier,
                operation,
            } => Declaration::Classifier {
                classifier: *classifier,
                operation: match operation {
                    krusty::ir::IrClassifierCallable::EnumValueOf => ENUM_VALUE_OF,
                    krusty::ir::IrClassifierCallable::SamConstructor => SAM_CONSTRUCTOR,
                    krusty::ir::IrClassifierCallable::ArrayConstructor => ARRAY_CONSTRUCTOR,
                },
            },
        };
        let TyKind::Fun(function) = reference.function_type.non_null().kind() else {
            return Err("a callable reference without its checked function type".into());
        };
        self.runtime.callable_references.kind(ReferenceKind {
            declaration,
            bound: reference.bound_receiver.is_some(),
            reflection_owner: reference.reflection_owner,
            arity: function.params.len(),
            adapted: reference.is_adapted(),
            adaptation_flags: reference.adaptation_flags(self.ir.reference),
        })
    }
}
