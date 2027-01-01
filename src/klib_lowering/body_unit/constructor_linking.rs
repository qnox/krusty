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
        // The module being compiled keeps the signature of a class it redeclares: the program
        // constructs the module's class, as the module's own files do.
        let redeclared = self
            .sources
            .callees
            .constructor(&identity, self.sources.bodies)?
            .filter(|declaration| self.program.redeclares(declaration.classifier));
        if let Some(declaration) = redeclared {
            let program = self
                .program
                .constructor(declaration.classifier, declaration.declared_parameters())
                .ok_or_else(|| {
                    KlibBodyDeclineReason::SignatureMismatch(
                        "the module's redeclaration of a class has no constructor of the signature"
                            .to_owned(),
                    )
                })?;
            ir.module_constructions
                .records
                .insert(program.declaration, program.record.clone());
            return Ok(LinkedConstructor {
                target: ConstructorTarget::Program(program.declaration),
                declaration,
                materialized: None,
                body: None,
            });
        }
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
                target: ConstructorTarget::External(initializer.target()),
                declaration,
                materialized: None,
                body: None,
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
        if selected
            .class_contract()
            .is_some_and(crate::libraries::KlibBodyClassContract::has_unit_box)
        {
            if role != ConstructorRole::Allocation {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a value class allocating constructor cannot initialize a subclass".to_owned(),
                ));
            }
            // The selected constructor either has a frozen allocating export or this unit
            // owns its exact entry, as it would if the constructor were a root.
            let body = if allocating {
                None
            } else {
                Some(self.materialize_value_constructor(ir, selected)?)
            };
            return Ok(LinkedConstructor {
                target: ConstructorTarget::External(target),
                declaration,
                materialized: None,
                body,
            });
        }
        let body = self.runtime_owned_constructor(ir, &identity, selected, function, role)?;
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
            target: ConstructorTarget::External(target),
            declaration,
            materialized,
            body,
        })
    }

    /// The function an allocation of a class the target lays out itself runs, when the selected
    /// constructor delegates to another constructor of the class and then runs statements of its
    /// own, as the stdlib's `HashMap(original) = this(original.size); putAll(original)` does. Its
    /// body builds the instance the delegation names, runs those statements on it and returns it;
    /// each caller in the unit expands it, as a source construction expands the same template.
    /// A constructor that only delegates, or delegates to a superclass, is the construction the
    /// target realizes.
    fn runtime_owned_constructor(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        selected: KlibBodyCallable<'s>,
        function: &'s KlibIrFunction,
        role: ConstructorRole,
    ) -> Result<Option<FunId>, KlibBodyDeclineReason> {
        use super::super::class_initialization::{
            linked_constructor_expansion, ConstructorExpansionTarget,
        };
        let callees = self.sources.callees;
        let represents = |classifier| callees.target_represents(classifier);
        let target = ConstructorExpansionTarget::dependency_unit(&represents);
        let Some(delegation) =
            linked_constructor_expansion(selected, self.sources.bodies, target, role)?
        else {
            return Ok(None);
        };
        if let Some(&declared) = self.functions.get(identity) {
            return Ok(Some(declared));
        }
        let class = &delegation.header;
        let this = &class
            .class
            .this_receiver
            .as_ref()
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "a constructor's class has no instance receiver".to_owned(),
                )
            })?
            .base
            .symbol;
        let header = super::super::function_lowering::constructor_template_header(class)?;
        let declared = super::super::inline_templates::declare_constructor_template(ir, &header);
        self.sign_constructor_template(ir, declared, class)?;
        self.functions.insert(identity.clone(), declared);
        self.pending.push_back(PendingBody {
            identity: identity.clone(),
            arena: class.arena,
            symbol: &function.base.symbol,
            statements: delegation.statements,
            header,
            function: declared,
            initialization: None,
            value_member: None,
            local_body: None,
            static_initialization: None,
            constructor_instance: Some(this),
            abstract_slot: false,
        });
        Ok(Some(declared))
    }

    /// Signs the constructor template with the formals of the class it constructs, so a call that
    /// expands it binds them to the construction's type arguments as a call of an inline function
    /// binds its own: an expansion otherwise leaves the class's formals in the caller's frame.
    fn sign_constructor_template(
        &self,
        ir: &mut IrFile,
        template: FunId,
        class: &super::super::class_headers::ClassMemberHeader<'_, '_>,
    ) -> Result<(), KlibBodyDeclineReason> {
        if class.formals.is_empty() {
            return Ok(());
        }
        if class.class.type_parameters.len() != class.formals.len() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a constructor's class formals are not parallel to its serialized type parameters"
                    .to_owned(),
            ));
        }
        let mut type_params = Vec::with_capacity(class.formals.len());
        for (name, serialized) in class.formals.iter().zip(&class.class.type_parameters) {
            let mut bounds = Vec::new();
            for &bound in class.types.declared_bounds(name).unwrap_or_default() {
                // A bound naming another type parameter names no classifier.
                let interface = match bound.non_null().kotlin_class_internal() {
                    Some(classifier) => self.is_interface(classifier)?,
                    None => false,
                };
                bounds.push((bound, interface));
            }
            let erased_upper_bound = crate::ir::erased_upper_bound(&bounds);
            type_params.push(crate::ir::IrTypeParameter {
                name: serialized.name.clone(),
                semantic_name: name.clone(),
                bounds,
                variance: class.types.declared_variance(name),
                reified: false,
                captured_from_enclosing: false,
                erased_upper_bound,
            });
        }
        let declared = &ir.functions[template as usize];
        let signature = crate::ir::IrGenericSig {
            type_params,
            params: declared.params.clone(),
            ret: Some(declared.ret),
            supers: Vec::new(),
        };
        ir.signatures.insert(template, signature);
        Ok(())
    }
}
