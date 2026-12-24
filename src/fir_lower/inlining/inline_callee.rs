//! The declaration an inline expansion copies its body from.
//!
//! A same-module inline function is a checked declaration of this compilation: its frames are
//! opened under its checked name, its copies keep its source file for a target's source maps, and
//! its call's substitutions name its module type parameters. An inline dependency function is
//! expanded from its template in this file ([`super::super::DependencyInlineTemplate`]): the
//! template states its source name and type parameter identities, its call's substitutions name
//! those parameters by ordinal, and its source is not part of this compilation.

use super::super::DependencyInlineTemplate;
use crate::fir::{
    CallableId, ExternalCallableId, FirTypeParameterRef, FirTypeSubstitution, TypeParameterId,
};
use crate::fx_hash::HashMap;
use crate::ir::{ExprId, FunId, IrFile};
use crate::types::{Ty, TypeName};

use crate::fir::ResolvedModuleIndex;

pub(in super::super) enum InlineCallee {
    Module(CallableId),
    Dependency {
        target: ExternalCallableId,
        template: DependencyInlineTemplate,
        /// The type arguments of the call's dispatch receiver, which bind the template's class
        /// type parameters in order. Empty for a callee outside a generic class.
        class_arguments: Vec<Ty>,
    },
}

/// What an expansion records about its callee.
pub(in super::super) struct InlineFrame {
    /// The name the expansion's frames are opened under.
    pub(super) name: String,
    /// The declaration whose body is copied. A call-site specialization of a lambda or an
    /// anonymous class the body declares records it.
    pub(super) callee: crate::ir::IrInlineCallee,
    /// The copied declaration's owner and source file, for a same-module callee.
    source: Option<(Option<TypeName>, crate::fir::SourceFileId)>,
    label: String,
}

impl InlineCallee {
    pub(super) fn frame(&self, index: &ResolvedModuleIndex) -> Option<InlineFrame> {
        Some(match self {
            Self::Module(target) => {
                let callable = index.callable(*target)?;
                let owner = index
                    .enclosing_classifier(callable.declaration)
                    .map(|classifier| classifier.classifier);
                InlineFrame {
                    name: index.callable_name(*target)?.to_owned(),
                    callee: crate::ir::IrInlineCallee::Module(*target),
                    source: Some((
                        owner,
                        index.declaration_anchor(callable.declaration)?.source,
                    )),
                    label: format!("$fir_inline${}", target.raw()),
                }
            }
            Self::Dependency {
                target, template, ..
            } => InlineFrame {
                name: template.name.clone(),
                callee: crate::ir::IrInlineCallee::Dependency(*target),
                source: None,
                label: format!("$fir_dependency_inline${}", target.raw()),
            },
        })
    }

    /// The semantic bindings of the call's recorded substitutions, by the template's type
    /// parameter identities, and the reified ones' run-time types. A substitution of a parameter
    /// the callee does not declare declines.
    ///
    /// Declaration headers are intentionally not accepted here. Whether a substitution may drive a
    /// reified operation was decided while checking the call and travels on that exact
    /// substitution; common lowering only resolves the parameter to its template name.
    pub(in super::super) fn substitution_bindings<'a>(
        &'a self,
        substitutions: &[FirTypeSubstitution],
        mut module_parameter_name: impl FnMut(TypeParameterId) -> Option<&'a str>,
    ) -> Option<(HashMap<String, Ty>, HashMap<String, Ty>)> {
        let mut bindings = HashMap::default();
        let mut reified = HashMap::default();
        if let Self::Dependency {
            template,
            class_arguments,
            ..
        } = self
        {
            // A member of a generic class reads the class's parameters; the dispatch receiver's
            // type arguments bind them, one for each.
            if template.class_type_parameters.len() != class_arguments.len() {
                return None;
            }
            bindings.extend(
                template
                    .class_type_parameters
                    .iter()
                    .map(|parameter| parameter.as_str().to_owned())
                    .zip(class_arguments.iter().copied()),
            );
        }
        for substitution in substitutions {
            let name = match (self, substitution.parameter) {
                // A substitution of a parameter that has no module name binds nothing in the
                // template, as for a same-module callee it never has.
                (Self::Module(_), FirTypeParameterRef::Module(parameter)) => {
                    match module_parameter_name(parameter) {
                        Some(name) => name,
                        None => continue,
                    }
                }
                (Self::Module(_), FirTypeParameterRef::External { .. }) => continue,
                (
                    Self::Dependency {
                        target, template, ..
                    },
                    FirTypeParameterRef::External { callable, ordinal },
                ) if callable == *target => {
                    template.type_parameters.get(ordinal as usize)?.as_str()
                }
                (Self::Dependency { .. }, _) => return None,
            };
            bindings.insert(name.to_owned(), substitution.value.get());
            if substitution.reified {
                reified.insert(name.to_owned(), substitution.reified_runtime.get());
            }
        }
        Some((bindings, reified))
    }
}

impl InlineFrame {
    /// Record `copy` as copied from `function`'s body.
    pub(super) fn record_copy(&self, ir: &mut IrFile, copy: ExprId, function: FunId) {
        match self.source {
            Some((owner, source)) => ir.record_inline_copy_owner(copy, function, owner, source),
            None => ir.mark_inline_copy(copy),
        }
    }

    /// The copied module declaration's owner and source file.
    pub(super) fn source(&self) -> Option<(Option<TypeName>, crate::fir::SourceFileId)> {
        self.source
    }

    /// The label of the loop an expansion's returns leave, unique by the next free slot.
    pub(super) fn return_label(&self, next_temporary: u32) -> String {
        format!("{}_{next_temporary}", self.label)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::DependencyInlineTemplate;
    use super::InlineCallee;
    use crate::fir::{
        CallableId, ExternalCallableId, FirTypeParameterRef, FirTypeSubstitution, ResolvedTy,
        TypeParameterId,
    };
    use crate::types::Ty;

    fn substitution(
        parameter: FirTypeParameterRef,
        reified: bool,
        value: Ty,
    ) -> FirTypeSubstitution {
        FirTypeSubstitution {
            parameter,
            reified,
            value: ResolvedTy::new(value).unwrap(),
            reified_runtime: ResolvedTy::new(value).unwrap(),
            additional_bounds: Box::new([]),
        }
    }

    #[test]
    fn checked_substitution_flag_alone_selects_reified_bindings() {
        let ordinary = TypeParameterId::from_raw(3);
        let reified = TypeParameterId::from_raw(7);
        let substitutions = [
            substitution(FirTypeParameterRef::Module(ordinary), false, Ty::String),
            substitution(FirTypeParameterRef::Module(reified), true, Ty::Int),
        ];
        let callee = InlineCallee::Module(CallableId::from_raw(0));
        let (bindings, reified_bindings) = callee
            .substitution_bindings(&substitutions, |parameter| {
                if parameter == ordinary {
                    Some("T")
                } else if parameter == reified {
                    Some("R")
                } else {
                    None
                }
            })
            .expect("module substitutions bind");
        assert_eq!(
            bindings,
            [("T".into(), Ty::String), ("R".into(), Ty::Int)]
                .into_iter()
                .collect()
        );
        assert_eq!(
            reified_bindings,
            [("R".into(), Ty::Int)].into_iter().collect()
        );
    }

    fn dependency(target: ExternalCallableId) -> InlineCallee {
        InlineCallee::Dependency {
            target,
            template: DependencyInlineTemplate {
                function: 0,
                name: "scope".to_owned(),
                type_parameters: vec![
                    crate::types::TyParamName::new("opaque-T"),
                    crate::types::TyParamName::new("opaque-R"),
                ],
                class_type_parameters: Vec::new(),
            },
            class_arguments: Vec::new(),
        }
    }

    #[test]
    fn a_dependency_substitution_binds_the_template_parameter_of_its_ordinal() {
        let target = ExternalCallableId::from_raw(5);
        let substitutions = [
            substitution(
                FirTypeParameterRef::External {
                    callable: target,
                    ordinal: 1,
                },
                false,
                Ty::String,
            ),
            substitution(
                FirTypeParameterRef::External {
                    callable: target,
                    ordinal: 0,
                },
                false,
                Ty::Int,
            ),
        ];
        let callee = dependency(target);
        let (bindings, reified) = callee
            .substitution_bindings(&substitutions, |_| None)
            .expect("the callee's own substitutions bind");
        assert_eq!(
            bindings,
            [
                ("opaque-R".into(), Ty::String),
                ("opaque-T".into(), Ty::Int)
            ]
            .into_iter()
            .collect()
        );
        assert!(reified.is_empty());
    }

    #[test]
    fn a_dependency_substitution_of_another_parameter_declines() {
        let target = ExternalCallableId::from_raw(5);
        let callee = dependency(target);
        for parameter in [
            FirTypeParameterRef::External {
                callable: target,
                ordinal: 2,
            },
            FirTypeParameterRef::External {
                callable: ExternalCallableId::from_raw(6),
                ordinal: 0,
            },
            FirTypeParameterRef::Module(TypeParameterId::from_raw(0)),
        ] {
            let substitutions = [substitution(parameter, false, Ty::Int)];
            assert!(callee
                .substitution_bindings(&substitutions, |_| Some("T"))
                .is_none());
        }
    }

    fn member_of_generic_class(class_arguments: Vec<Ty>) -> InlineCallee {
        InlineCallee::Dependency {
            target: ExternalCallableId::from_raw(5),
            template: DependencyInlineTemplate {
                function: 0,
                name: "getOrNull".to_owned(),
                type_parameters: Vec::new(),
                class_type_parameters: vec![crate::types::TyParamName::new("opaque-class-T")],
            },
            class_arguments,
        }
    }

    #[test]
    fn a_dispatch_receiver_type_argument_binds_its_class_type_parameter() {
        let (bindings, reified) = member_of_generic_class(vec![Ty::Int])
            .substitution_bindings(&[], |_| None)
            .expect("the receiver's argument binds the class parameter");
        assert_eq!(
            bindings,
            [("opaque-class-T".into(), Ty::Int)].into_iter().collect()
        );
        assert!(reified.is_empty());
    }

    #[test]
    fn a_dispatch_receiver_without_one_argument_per_class_parameter_declines() {
        for arguments in [Vec::new(), vec![Ty::Int, Ty::String]] {
            assert!(member_of_generic_class(arguments)
                .substitution_bindings(&[], |_| None)
                .is_none());
        }
    }
}
