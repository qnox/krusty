//! Checked parameter types tested at an erased function value's entry.

use super::{FunId, IrCallableReferenceTarget, IrExpr, IrFile};
use crate::fx_hash::HashSet;
use crate::symbol_resolver::ReifiedDeclarations;
use crate::types::{Ty, TyKind};

/// Per-parameter entry check emitted at a dependency-override bridge before forwarding to the
/// override's slot or implementation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BridgeArgumentCheck {
    /// No check needed before converting to the implementation's parameter type.
    None,
    /// Ordinary cast check throwing `ClassCastException` on a mismatched operand.
    Cast(Ty),
    /// Collection special bridge guard returning the bridge's neutral value when an erased
    /// operand does not match `tested` (if narrower than declared) or is `null` when
    /// `rejects_null` is set.
    SpecialReject {
        tested: Option<Ty>,
        rejects_null: bool,
    },
}

/// What an override recorded in one file tests of the arguments a caller of the overridden member
/// passes: the file with the declarations its types name.
#[derive(Clone, Copy)]
pub struct OverrideOperandTests<'a> {
    pub ir: &'a IrFile,
    pub classifiers: &'a dyn crate::classifier_facts::BackendClassifierSource,
}

impl OverrideOperandTests<'_> {
    /// See [`IrFile::narrowed_operand`].
    pub fn narrowed(
        &self,
        function: Option<FunId>,
        declared: Ty,
        implementation: Ty,
    ) -> Option<Ty> {
        self.ir
            .narrowed_operand(self.classifiers, function, declared, implementation)
    }

    /// See [`IrFile::special_collection_bridge`].
    pub fn special_collection_bridge(&self, edge: &super::IrFunctionOverride) -> bool {
        IrFile::special_collection_bridge(self.classifiers, edge)
    }
}

impl IrFile {
    /// Freeze the bridge checks after common lowering has installed every function value adapter
    /// and completed its declaration signature. Targets only realize the selected tests.
    pub(crate) fn record_function_bridge_parameters(
        &mut self,
        classifiers: &dyn crate::classifier_facts::BackendClassifierSource,
    ) {
        let adapters = self.function_value_adapters();
        self.function_bridge_parameters = with_declarations(classifiers, |declarations| {
            adapters
                .into_iter()
                .map(|adapter| {
                    let parameters = self.functions[adapter as usize]
                        .params
                        .iter()
                        .map(|&parameter| {
                            parameter_test_type(self, declarations, Some(adapter), parameter)
                        })
                        .collect();
                    (adapter, parameters)
                })
                .collect()
        });
    }

    fn function_value_adapters(&self) -> HashSet<FunId> {
        let mut adapters = HashSet::default();
        for expression in &self.exprs {
            match expression {
                IrExpr::Lambda { impl_fn, .. } => {
                    adapters.insert(*impl_fn);
                }
                IrExpr::CallableReference(reference) => {
                    adapters.insert(reference.adapter);
                    if let IrCallableReferenceTarget::Property(property) = &reference.target {
                        if let Some(writer) = property.writer.filter(|_| property.reflective) {
                            adapters.insert(writer);
                        }
                    }
                }
                _ => {}
            }
        }
        adapters
    }

    /// The type a bridge to `function` checks its erased `parameter` against before it calls the
    /// override, as kotlinc's generated bridge casts to the override's erased parameter: the same
    /// test a function value's entry makes.
    fn override_entry_test(
        &self,
        classifiers: &dyn crate::classifier_facts::BackendClassifierSource,
        function: Option<FunId>,
        parameter: Ty,
    ) -> Option<Ty> {
        with_declarations(classifiers, |declarations| {
            parameter_test_type(self, declarations, function, parameter)
        })
    }

    fn erased_differs_from_declared(tested: Ty, declared: Ty) -> bool {
        match (tested.nominal_classifier(), declared.nominal_classifier()) {
            (Some(tested), Some(declared)) => tested != declared,
            _ => tested.non_null() != declared.non_null(),
        }
    }

    /// What an argument a caller passes as `declared`, the overridden member's own parameter,
    /// is tested against before `function` takes it as `implementation`: `None` where the two
    /// erase alike, so that every argument the caller may pass is one `function` takes.
    pub fn narrowed_operand(
        &self,
        classifiers: &dyn crate::classifier_facts::BackendClassifierSource,
        function: Option<FunId>,
        declared: Ty,
        implementation: Ty,
    ) -> Option<Ty> {
        self.override_entry_test(classifiers, function, implementation)
            .filter(|&tested| Self::erased_differs_from_declared(tested, declared))
    }

    /// The check a bridge entering `function`, which implements the member `edge` overrides,
    /// applies to each argument in the member's parameter order. kotlinc's bridge casts an argument
    /// only where the member declares the operand as a type that erases differently from the
    /// override's own parameter. Two types of one classifier erase alike whatever their arguments
    /// (`Result<T>` and `Result<Int>` of `Continuation.resumeWith`). A collection member's special
    /// bridge tests its arguments via `SpecialReject` and answers a foreign one with its neutral
    /// result instead of throwing.
    pub fn override_bridge_checks(
        &self,
        classifiers: &dyn crate::classifier_facts::BackendClassifierSource,
        edge: &super::IrFunctionOverride,
        function: Option<FunId>,
    ) -> Vec<BridgeArgumentCheck> {
        let special = Self::special_collection_bridge(classifiers, edge);
        edge.declared_parameters
            .iter()
            .zip(&edge.implementation_parameters)
            .map(|(&declared, &implementation)| {
                let tested = self.narrowed_operand(classifiers, function, declared, implementation);
                if special {
                    let rejects_null = !implementation.upper_bound_admits_null()
                        || self
                            .override_entry_test(classifiers, function, implementation)
                            .is_some_and(|ty| !ty.is_nullable());
                    if tested.is_none() && !rejects_null {
                        BridgeArgumentCheck::None
                    } else {
                        BridgeArgumentCheck::SpecialReject {
                            tested,
                            rejects_null,
                        }
                    }
                } else {
                    tested.map_or(BridgeArgumentCheck::None, BridgeArgumentCheck::Cast)
                }
            })
            .collect()
    }

    /// Whether the member `edge` overrides is entered through a collection's special bridge,
    /// which answers an argument of a foreign type with the member's neutral result (`false`,
    /// `null`, `-1`) instead of casting it: the edge's recorded collection barrier, or a member of
    /// a mapped collection classifier that has one.
    pub fn special_collection_bridge(
        classifiers: &dyn crate::classifier_facts::BackendClassifierSource,
        edge: &super::IrFunctionOverride,
    ) -> bool {
        edge.collection_barrier.is_some()
            || classifiers
                .classifier(edge.overridden_owner)
                .and_then(|fact| fact.role)
                .is_some_and(|role| {
                    matches!(
                        role,
                        crate::types::ClassifierRole::MappedCollection(collection)
                            if collection.has_special_bridge(&edge.name)
                    )
                })
    }

    pub fn function_bridge_parameters(&self, adapter: FunId) -> &[Option<Ty>] {
        self.function_bridge_parameters
            .get(&adapter)
            .map_or(&[], Box::as_ref)
    }
}

fn with_declarations<R>(
    classifiers: &dyn crate::classifier_facts::BackendClassifierSource,
    use_declarations: impl FnOnce(&ReifiedDeclarations<'_>) -> R,
) -> R {
    let declarations = ReifiedDeclarations {
        direct_supertypes: &|name| Some(classifiers.classifier(name)?.supertypes.to_vec()),
        variance_at: &|name, index| {
            classifiers
                .classifier(name)?
                .type_param_variances
                .get(index)
                .copied()
        },
    };
    use_declarations(&declarations)
}

/// The runtime type checked when an erased function value receives a typed argument.
fn parameter_test_type(
    ir: &IrFile,
    declarations: &ReifiedDeclarations<'_>,
    function: Option<FunId>,
    parameter: Ty,
) -> Option<Ty> {
    // A function this file does not declare has no signature here to read a type parameter's
    // erasure from, so the bound its occurrence carries answers.
    if let (None, TyKind::TyParam(_, bound) | TyKind::Var(_, bound)) =
        (function, parameter.non_null().kind())
    {
        let tested = parameter_test_type(ir, declarations, None, bound)?;
        return Some(if parameter.is_nullable() {
            Ty::nullable(tested)
        } else {
            tested
        });
    }
    let tested = if let TyKind::DefinitelyNotNull(inner) = parameter.kind() {
        ir.declared_parameter_erasure(inner, function, None)?
            .non_null()
    } else if parameter.non_null().is_ty_param() {
        let erased = ir.declared_parameter_erasure(parameter, function, None)?;
        if parameter.is_nullable() {
            Ty::nullable(erased)
        } else {
            erased
        }
    } else {
        parameter
    };
    // An inferred intersection constrains source uses inside the body. Its erased entry
    // receives one shared classifier, the same approximation used for reified runtime types.
    let tested = if matches!(tested.non_null().kind(), TyKind::Intersection(_)) {
        let erased = crate::symbol_resolver::reified_runtime_type(tested, declarations);
        if matches!(erased.non_null().kind(), TyKind::Intersection(_)) {
            let any = Ty::obj_name(crate::types::wk::any());
            if erased.is_nullable() {
                Ty::nullable(any)
            } else {
                any
            }
        } else {
            erased
        }
    } else {
        tested
    };
    (!(tested.is_nullable() && tested.is_semantic_top())).then_some(tested)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::classifier_facts::{BackendClassifierFact, BackendClassifierSource};
    use crate::fir::{ResolvedFunctionOverrideTarget, ResolvedParameterIdentity};
    use crate::ir::{IrFunction, IrFunctionOverride};
    use crate::libraries::{CollectionBarrier, CollectionBarrierOutcome};
    use crate::types::{type_name, ClassifierRole, CollectionKind, MappedCollection};

    struct StubClassifiers;

    impl BackendClassifierSource for StubClassifiers {
        fn classifier(
            &self,
            classifier: crate::types::TypeName,
        ) -> Option<Arc<BackendClassifierFact>> {
            let role = (classifier == type_name("kotlin/collections/MutableCollection")).then_some(
                ClassifierRole::MappedCollection(MappedCollection {
                    kind: CollectionKind::Collection,
                    mutable: true,
                }),
            );
            role.map(|role| {
                Arc::new(BackendClassifierFact {
                    klib_identity: None,
                    runtime_exception: None,
                    declaration_name: None,
                    access: crate::libraries::ClassifierAccess::Public,
                    is_kotlin: true,
                    mapped_builtin: false,
                    source: false,
                    outer_instance: None,
                    kind: crate::libraries::TypeKind::Interface,
                    is_abstract: true,
                    is_extensible: true,
                    supertypes: Box::default(),
                    annotations: Box::default(),
                    own_type_parameter_count: 1,
                    type_param_variances: vec![crate::types::TypeVariance::Invariant]
                        .into_boxed_slice(),
                    own_type_parameter_names: Box::default(),
                    value_underlying: None,
                    value_declaration: None,
                    role: Some(role),
                    companion: None,
                    enum_entries_accessor: None,
                    creator_field_type: None,
                    annotation_constructor: None,
                })
            })
        }
    }

    fn override_edge(
        owner: &str,
        name: &str,
        barrier: Option<CollectionBarrier>,
        declared_parameters: Vec<Ty>,
        implementation_parameters: Vec<Ty>,
    ) -> IrFunctionOverride {
        let impl_owner = type_name("sample/Impl");
        let overridden_owner = type_name(owner);
        let external = crate::fir::ExternalCallableId::from_raw(1);
        IrFunctionOverride {
            implementation: ResolvedFunctionOverrideTarget::External(
                crate::fir::ExternalCallableId::from_raw(2),
            ),
            implementation_function: None,
            implementation_owner: impl_owner,
            overridden: ResolvedFunctionOverrideTarget::External(external),
            overridden_owner,
            overridden_semantic_role: None,
            collection_barrier: barrier,
            overridden_is_interface: true,
            name: name.to_string(),
            overridden_parameter_identities: (0..declared_parameters.len())
                .map(|ordinal| {
                    ResolvedParameterIdentity::declared(
                        ordinal as u32,
                        "element",
                        crate::types::ContextParameterKind::None,
                    )
                })
                .collect(),
            declared_parameters,
            declared_result: Ty::Boolean,
            applied_parameters: Vec::new(),
            applied_result: Ty::Boolean,
            implementation_parameters: implementation_parameters.clone(),
            implementation_parameter_identities: (0..implementation_parameters.len())
                .map(|ordinal| {
                    ResolvedParameterIdentity::declared(
                        ordinal as u32,
                        "element",
                        crate::types::ContextParameterKind::None,
                    )
                })
                .collect(),
            implementation_result: Ty::Boolean,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 0,
        }
    }

    fn stub_function() -> IrFunction {
        IrFunction {
            name: "f".to_string(),
            params: Vec::new(),
            ret: Ty::Boolean,
            body: None,
            is_static: false,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        }
    }

    #[test]
    fn special_bridge_argument_checks_record_type_and_nullability_guards() {
        let mut ir = IrFile::default();
        let function = ir.functions.len() as FunId;
        ir.functions.push(stub_function());
        let any_nullable = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let any_non_null = Ty::obj_name(crate::types::wk::any());
        let contains_barrier = CollectionBarrier {
            checked_parameters: &[0],
            outcome: CollectionBarrierOutcome::False,
        };

        let narrowed_non_null = override_edge(
            "kotlin/collections/MutableCollection",
            "remove",
            None,
            vec![any_nullable],
            vec![Ty::Long],
        );
        assert_eq!(
            ir.override_bridge_checks(&StubClassifiers, &narrowed_non_null, Some(function)),
            vec![BridgeArgumentCheck::SpecialReject {
                tested: Some(Ty::Long),
                rejects_null: true,
            }]
        );

        let narrowed_nullable = override_edge(
            "kotlin/collections/MutableCollection",
            "remove",
            Some(contains_barrier),
            vec![any_nullable],
            vec![Ty::nullable(Ty::String)],
        );
        assert_eq!(
            ir.override_bridge_checks(&StubClassifiers, &narrowed_nullable, Some(function)),
            vec![BridgeArgumentCheck::SpecialReject {
                tested: Some(Ty::nullable(Ty::String)),
                rejects_null: false,
            }]
        );

        let nothing_param = override_edge(
            "kotlin/collections/List",
            "contains",
            Some(contains_barrier),
            vec![any_nullable],
            vec![Ty::Nothing],
        );
        assert_eq!(
            ir.override_bridge_checks(&StubClassifiers, &nothing_param, Some(function)),
            vec![BridgeArgumentCheck::SpecialReject {
                tested: Some(Ty::Nothing),
                rejects_null: true,
            }]
        );

        let same_non_null = override_edge(
            "kotlin/collections/MutableCollection",
            "contains",
            Some(contains_barrier),
            vec![any_nullable],
            vec![any_non_null],
        );
        assert_eq!(
            ir.override_bridge_checks(&StubClassifiers, &same_non_null, Some(function)),
            vec![BridgeArgumentCheck::SpecialReject {
                tested: None,
                rejects_null: true,
            }]
        );

        let same_nullable = override_edge(
            "kotlin/collections/MutableCollection",
            "contains",
            Some(contains_barrier),
            vec![any_nullable],
            vec![any_nullable],
        );
        assert_eq!(
            ir.override_bridge_checks(&StubClassifiers, &same_nullable, Some(function)),
            vec![BridgeArgumentCheck::None]
        );
    }

    #[test]
    fn ordinary_override_bridge_checks_record_cast_when_erasure_narrows() {
        let mut ir = IrFile::default();
        let function = ir.functions.len() as FunId;
        ir.functions.push(stub_function());
        let any_non_null = Ty::obj_name(crate::types::wk::any());
        let ordinary = override_edge(
            "sample/Custom",
            "accept",
            None,
            vec![any_non_null, Ty::String],
            vec![Ty::String, Ty::String],
        );
        assert_eq!(
            ir.override_bridge_checks(&StubClassifiers, &ordinary, Some(function)),
            vec![
                BridgeArgumentCheck::Cast(Ty::String),
                BridgeArgumentCheck::None,
            ]
        );
    }

    #[test]
    fn a_member_of_another_file_is_tested_against_the_bound_its_type_carries() {
        let ir = IrFile::default();
        let top = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let bounded = Ty::ty_param("B", Ty::String);
        assert_eq!(
            ir.narrowed_operand(&StubClassifiers, None, Ty::ty_param("T", top), bounded),
            Some(Ty::String)
        );
        assert_eq!(
            ir.narrowed_operand(
                &StubClassifiers,
                None,
                Ty::ty_param("T", top),
                Ty::ty_param("A", top)
            ),
            None
        );
    }
}
