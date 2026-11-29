//! Linking a constructor call of a dependency class to the place this unit realizes it: an earlier
//! unit's retained initializer, a target-allocated class, or a class this unit materializes.

use super::*;

impl<'s> Linker<'_, 's> {
    /// Link the constructor `callee` names for a call of `role`, and for a class this unit
    /// materializes, the constructor's place in that class (its primary or nth secondary).
    pub(super) fn link_selected_constructor(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
        role: ConstructorRole,
    ) -> Result<LinkedConstructor, KlibBodyDeclineReason> {
        let identity = self.callee_identity(callee)?;
        let (_, function) = self.sources.bodies.function(&identity).ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "a constructor call has no serialized function header".to_owned(),
            )
        })?;
        super::super::constructor_calls::require_constructor_kind(function)?;
        if matches!(self.sources.callees.get(&identity), Some(KlibCalleeFact::Selected(callables))
            if callables[0].kind() != crate::libraries::ExternalCallableKind::Constructor)
        {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a constructor call selected a non-constructor provider declaration".to_owned(),
            ));
        }
        // An earlier unit's retained initializer runs on an instance a subclass allocated; it
        // never allocates its own class.
        let retained_initializer = self.sources.externals.get(&identity).filter(|external| {
            matches!(
                external.realization,
                DependencyExternalRealization::ConstructorInitializer
            )
        });
        if retained_initializer.is_some() && role == ConstructorRole::Allocation {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an initializer-only dependency does not permit class allocation".to_owned(),
            ));
        }
        let declaration = self
            .sources
            .callees
            .constructor(&identity, self.sources.bodies)?
            // Producer lookup above already proved the serialized declaration exists. Without
            // exact provider evidence this unit cannot realize construction; that is not a
            // missing declaration and must not invent a constructor handle.
            .ok_or_else(|| KlibBodyDeclineReason::UnsupportedCallee(Box::new(callee.clone())))?;
        if let Some(initializer) = retained_initializer {
            return Ok(LinkedConstructor {
                target: initializer.target(),
                declaration,
                materialized: None,
            });
        }
        let external = self
            .sources
            .externals
            .get(&identity)
            .filter(|external| external.is_constructor())
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "an authenticated constructor has no exact constructor external handle"
                        .to_owned(),
                )
            })?;
        let target = external.target();
        let allocating = matches!(
            external.realization,
            DependencyExternalRealization::AllocatingConstructor
        );
        let selected = match self.sources.callees.get(&identity) {
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            _ => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an authenticated constructor lost its provider declaration".to_owned(),
                ))
            }
        };
        let materialized = if allocating {
            None
        } else {
            self.materialize_class(ir, &identity, selected)?;
            self.constructors
                .get(&identity)
                .map(|constructor| crate::ir::IrConstructorTarget {
                    ordinal: constructor.secondary.map_or(0, |index| {
                        u32::try_from(index + 1).expect("too many constructors")
                    }),
                    access: super::super::same_library_class::constructor_access(function),
                })
        };
        Ok(LinkedConstructor {
            target,
            declaration,
            materialized,
        })
    }

    /// The inline template of the constructor `callee` names, declared once and queued with its
    /// body. A constructor of a class the target lays out itself that runs statements after
    /// delegating to another constructor has one; every other constructor stays the construction
    /// its target realizes.
    pub(super) fn link_constructor_template(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
        classifier: TypeName,
    ) -> Result<Option<super::super::body_lowering::ConstructorTemplate>, KlibBodyDeclineReason>
    {
        if !self.sources.callees.target_expands_constructors(classifier) {
            return Ok(None);
        }
        let identity = self.callee_identity(callee)?;
        let (arena, function) = self.sources.bodies.function(&identity).ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "a constructor call has no serialized function header".to_owned(),
            )
        })?;
        let statements = block_statements(function)?;
        if !function.constructor || statements.len() < 2 {
            return Ok(None);
        }
        // Only a constructor that delegates to another constructor of its own class expands: one
        // that delegates to its superclass initializes the instance the target allocates itself.
        let Some(crate::metadata::klib_ir::tree::KlibIrStatement::Expression(delegate)) =
            statements.first()
        else {
            return Ok(None);
        };
        let crate::metadata::klib_ir::tree::KlibIrExprKind::DelegatingConstructorCall(delegation) =
            &arena.expr(*delegate).kind
        else {
            return Ok(None);
        };
        let KlibIrSignature::Public(delegation) = &delegation.symbol.signature else {
            return Ok(None);
        };
        let delegated = self.callee_identity(delegation)?;
        let delegates_to_own_class = self
            .sources
            .declarations
            .external_callable_by_dependency(&delegated)
            .and_then(|(_, realization)| {
                Some(
                    realization
                        .klib_body_callable()?
                        .class_contract()?
                        .classifier,
                )
            })
            == Some(classifier);
        if !delegates_to_own_class {
            return Ok(None);
        }
        // A constructor the compiler implements itself keeps its construction.
        if self
            .sources
            .declarations
            .external_callable_by_dependency(&identity)
            .and_then(|(_, realization)| realization.callable.compiler_intrinsic)
            .is_some_and(crate::libraries::CompilerIntrinsic::replaces_its_body)
        {
            return Ok(None);
        }
        let selected = match self.sources.callees.get(&identity) {
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            _ => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an authenticated constructor lost its provider declaration".to_owned(),
                ))
            }
        };
        let class_type_parameters =
            super::super::function_lowering::class_type_parameter_names(selected)?;
        if let Some(&function) = self.functions.get(&identity) {
            return Ok(Some(super::super::body_lowering::ConstructorTemplate {
                function,
                class_type_parameters,
            }));
        }
        let class = super::super::class_headers::authenticate(selected, self.sources.bodies)?;
        let this = class
            .class
            .this_receiver
            .as_ref()
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "a constructor's class has no instance receiver".to_owned(),
                )
            })?
            .base
            .symbol
            .clone();
        let header = super::super::function_lowering::constructor_template_header(&class)?;
        let declared = super::super::function_lowering::declare_constructor_template(ir, &header);
        self.functions.insert(identity.clone(), declared);
        self.pending.push_back(PendingBody {
            identity,
            arena,
            symbol: &function.base.symbol,
            statements,
            header,
            function: declared,
            initialization: None,
            value_member: None,
            local_body: None,
            static_initialization: None,
            constructor_template: Some(this),
        });
        Ok(Some(super::super::body_lowering::ConstructorTemplate {
            function: declared,
            class_type_parameters,
        }))
    }
}
