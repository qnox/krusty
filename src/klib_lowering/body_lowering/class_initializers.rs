//! Ordered field stores and anonymous initializer effects in their real constructor frame.

use super::super::class_initialization::{ClassInitialization, InitializationStep};
use super::*;
use crate::ir::ClassId;

impl<'a> BodyLowering<'a> {
    pub(in super::super) fn initialize_class(
        mut self,
        class: ClassId,
        plan: &'a ClassInitialization<'a, 'a>,
    ) -> Lowered<ExprId> {
        self.instance_storage = Some(super::instance_storage::InstanceStorageFrame::initializer(
            class, plan,
        ));
        let outer =
            plan.header
                .outer
                .map(|outer| super::super::same_library_class::OuterInstance {
                    symbol: outer.this,
                    field: u32::try_from(plan.field_declarations.len())
                        .expect("a field list fits u32"),
                });
        self = self.reading_outer_instance(class, outer);
        // The superclass constructor's arguments read the constructor's own parameters, which the
        // initialization frame numbers as the constructor does.
        if let Some(superclass) = &plan.superclass {
            let mut arguments = Vec::with_capacity(superclass.arguments.len());
            let mut omitted = Vec::new();
            // The temporaries a reordered delegation evaluates its arguments into run first.
            let mut prelude = Vec::with_capacity(superclass.temporaries.len());
            for temporary in &superclass.temporaries {
                prelude.push(self.statement(temporary)?);
            }
            for (ordinal, (argument, &ty)) in superclass
                .arguments
                .iter()
                .zip(&superclass.params)
                .enumerate()
            {
                arguments.push(match *argument {
                    Some(argument) => self.expression(argument)?,
                    None => self.omitted_argument(ordinal, ty, &mut omitted),
                });
            }
            let classifier = self.ir.classes[class as usize].fq_name_id();
            let declaration = &mut self.ir.classes[class as usize];
            if plan.primary {
                declaration.super_args = arguments;
                declaration.super_arg_prelude = prelude;
                if !omitted.is_empty() {
                    self.ir
                        .super_constructor_default_arguments
                        .insert(classifier, omitted);
                }
            } else {
                // The secondary constructor this initialization is for declares exactly its
                // parameters; Kotlin declares no two constructors of a class with the same ones.
                let params = self.header.params();
                let secondary = declaration
                    .secondary_ctors
                    .iter_mut()
                    .find(|secondary| secondary.params == params)
                    .ok_or_else(|| {
                        mismatch("a secondary constructor's initialization has no constructor")
                    })?;
                secondary.delegate_args = arguments;
                secondary.delegate_prelude = prelude;
                secondary.default_parameters = omitted;
            }
        }
        let stmts = self.initialization_statements(&plan.steps, |lowering, index, value| {
            let receiver = lowering.read(
                &plan
                    .header
                    .class
                    .this_receiver
                    .as_ref()
                    .expect("the plan authenticated its instance receiver")
                    .base
                    .symbol,
            )?;
            lowering.initializer_store(
                &plan.field_declarations[index as usize].base.symbol,
                receiver,
                value,
            )
        })?;
        let body = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.callable_scopes.insert(body);
        Ok(body)
    }

    /// The statements of initialization `steps`, in order: an anonymous initializer lowers as its
    /// statement list, and a field's initializer as the store `store` makes of it into field
    /// `index`. A class and an object literal share this one lowering of their steps.
    pub(in super::super) fn initialization_statements(
        &mut self,
        steps: &[InitializationStep<'a>],
        mut store: impl FnMut(&mut Self, u32, KlibIrExprId) -> Lowered<ExprId>,
    ) -> Lowered<Vec<ExprId>> {
        let mut stmts = Vec::with_capacity(steps.len());
        for step in steps {
            stmts.push(match step {
                InitializationStep::Field { index, value } => store(self, *index, *value)?,
                InitializationStep::Block(statements) => {
                    // The block declares the `var`s its closures may capture.
                    self.capturing_nested_reads_of(statements);
                    self.block(statements)?
                }
            });
        }
        Ok(stmts)
    }

    /// The arguments of each constant of the materialized enum `class`, in declaration order,
    /// lowered in this frame, the enum's static initialization. Each becomes its constant's own:
    /// the shared enum realization evaluates a constant's arguments in its initializer right
    /// before constructing the constant, so every constant's run in declaration order.
    pub(in super::super) fn enum_entry_arguments(
        mut self,
        class: ClassId,
        entries: &[(crate::ir::IrConstructorTarget, &[Option<KlibIrExprId>])],
    ) -> Lowered<()> {
        if entries.len() != self.ir.classes[class as usize].enum_entries.len() {
            return Err(mismatch(
                "an enum's entry frame disagrees with its materialized constants",
            ));
        }
        for (ordinal, &(constructor, arguments)) in entries.iter().enumerate() {
            let owner = &self.ir.classes[class as usize];
            let parameters: Vec<Ty> = if constructor.primary() {
                owner
                    .ctor_args
                    .iter()
                    .map(|parameter| parameter.ty)
                    .collect()
            } else {
                owner.secondary_ctors[constructor.ordinal as usize - 1]
                    .params
                    .clone()
            };
            if arguments.len() != parameters.len() {
                return Err(mismatch(
                    "an enum constant passes another number of arguments than its constructor takes",
                ));
            }
            let mut lowered = Vec::with_capacity(arguments.len());
            let mut default_parameters = Vec::new();
            for (index, (&argument, &ty)) in arguments.iter().zip(&parameters).enumerate() {
                match argument {
                    Some(argument) => lowered.push(self.operand(argument, ty)?),
                    None => default_parameters
                        .push(u32::try_from(index).expect("a parameter ordinal fits u32")),
                }
            }
            let entry = &mut self.ir.classes[class as usize].enum_entries[ordinal];
            entry.args = lowered;
            entry.constructor = constructor;
            entry.constructor_parameter_types = parameters;
            entry.default_parameters = default_parameters;
        }
        Ok(())
    }

    /// A secondary constructor of the materialized `class` delegating to another of its
    /// constructors: the delegation's arguments become the arguments of the class's secondary
    /// constructor `secondary`, then its own statements run as a member of the class does,
    /// reading and writing the receiver's `fields`.
    pub(in super::super) fn delegate_within_class(
        mut self,
        class: ClassId,
        secondary: usize,
        member: &super::super::body_unit::MemberClass<'a>,
        arguments: &[Option<crate::metadata::klib_ir::tree::KlibIrExprId>],
        temporaries: &'a [KlibIrStatement],
        statements: &'a [KlibIrStatement],
    ) -> Lowered<ExprId> {
        let declared = &self.ir.classes[class as usize];
        let receiver = super::super::class_headers::declared_receiver(member.contract);
        let storage = member
            .fields
            .iter()
            .zip(&declared.fields)
            .map(|(field, declared)| (&field.base.symbol, declared.ty, declared.is_final()))
            .collect::<Vec<_>>();
        self.instance_storage = Some(super::instance_storage::InstanceStorageFrame::member(
            class,
            member.declaring,
            storage,
            member.properties.clone(),
            Some(receiver),
            false,
        ));
        self = self.reading_outer_instance(class, member.outer);
        self.lower_own_delegation(
            class,
            secondary,
            member.outer.is_some(),
            OwnDelegation {
                arguments,
                temporaries,
                initialization: None,
            },
            statements,
        )
    }

    pub(in super::super) fn delegate_within_local_class(
        mut self,
        secondary: &super::super::same_library_class::LocalSecondaryInitialize<'a>,
        statements: &'a [KlibIrStatement],
    ) -> Lowered<ExprId> {
        let fields = &secondary.fields;
        let Some(initialization) = &secondary.initialization else {
            return self.reading_local_fields(fields).lower_own_delegation(
                fields.class,
                secondary.index,
                fields.outer.is_some(),
                OwnDelegation {
                    arguments: &secondary.arguments,
                    temporaries: secondary.temporaries,
                    initialization: None,
                },
                statements,
            );
        };
        // A constructor that leaves the class stores the class's fields itself, as its initializer
        // does.
        self.instance_storage = Some(
            super::instance_storage::InstanceStorageFrame::local_initializer(
                fields.class,
                fields.declaring,
                fields.receiver,
                &initialization.fields,
                fields.value,
            ),
        );
        self = self.reading_outer_instance(fields.class, fields.outer);
        self.lower_own_delegation(
            fields.class,
            secondary.index,
            fields.outer.is_some(),
            OwnDelegation {
                arguments: &secondary.arguments,
                temporaries: secondary.temporaries,
                initialization: Some(initialization),
            },
            statements,
        )
    }

    fn lower_own_delegation(
        mut self,
        class: ClassId,
        secondary: usize,
        inner: bool,
        delegation: OwnDelegation<'a, '_>,
        statements: &'a [KlibIrStatement],
    ) -> Lowered<ExprId> {
        let OwnDelegation {
            arguments,
            temporaries,
            initialization,
        } = delegation;
        let (target, prefix) =
            match &self.ir.classes[class as usize].secondary_ctors[secondary].delegate {
                // The target's parameters follow the constructor prefix, the outer instance an inner
                // class's delegation reaches with, which the constructor passes on unchanged.
                crate::ir::CtorDelegateTarget::This { target_params, .. } => {
                    (target_params.clone(), usize::from(inner))
                }
                // A superclass constructor takes none of this class's prefix.
                crate::ir::CtorDelegateTarget::Super { target_params, .. } => {
                    (target_params.clone(), 0)
                }
                crate::ir::CtorDelegateTarget::ImplicitEnumBase => {
                    return Err(mismatch(
                        "a delegation within the class reaches another class's constructor",
                    ))
                }
            };
        let arguments = arguments
            .get(prefix..)
            .ok_or_else(|| mismatch("an inner class's delegation passes no outer instance"))?;
        if target.len() != arguments.len() {
            return Err(mismatch(
                "a delegation within the class passes another number of arguments",
            ));
        }
        // The temporaries a reordered delegation evaluates its arguments into run first, whatever
        // arguments it leaves to their defaults.
        let mut prelude = Vec::with_capacity(temporaries.len());
        for temporary in temporaries {
            prelude.push(self.statement(temporary)?);
        }
        // The arguments read the constructor's own parameters, which this frame numbers as the
        // constructor does.
        let mut lowered = Vec::with_capacity(arguments.len());
        let mut omitted = Vec::new();
        for (ordinal, (argument, ty)) in arguments.iter().zip(target).enumerate() {
            lowered.push(match *argument {
                Some(argument) => self.operand(argument, ty)?,
                None => self.omitted_argument(ordinal, ty, &mut omitted),
            });
        }
        let delegating = &mut self.ir.classes[class as usize].secondary_ctors[secondary];
        delegating.delegate_prelude = prelude;
        delegating.delegate_args = lowered;
        delegating.default_parameters = omitted;
        let Some(initialization) = initialization else {
            return self.body(statements);
        };
        let mut stmts = self.initialization_steps(
            &initialization.steps,
            initialization.receiver_symbol,
            &initialization.fields,
        )?;
        self.capturing_nested_reads_of(statements);
        let own = self.block(statements)?;
        stmts.push(own);
        let body = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.callable_scopes.insert(own);
        self.ir.callable_scopes.insert(body);
        Ok(body)
    }

    /// The statements of a class's instance initializer, in member order.
    fn initialization_steps(
        &mut self,
        steps: &[InitializationStep<'a>],
        receiver_symbol: &KlibIrSymbol,
        fields: &[super::super::same_library_class::LocalStoredField<'a>],
    ) -> Lowered<Vec<ExprId>> {
        let mut stmts = Vec::new();
        for step in steps {
            let statement = match step {
                InitializationStep::Field { index, value } => {
                    let receiver = self.read(receiver_symbol)?;
                    self.initializer_store(fields[*index as usize].symbol, receiver, *value)?
                }
                InitializationStep::Block(statements) => self.block(statements)?,
            };
            stmts.push(statement);
        }
        Ok(stmts)
    }

    /// The operand of a delegation's parameter `ordinal` of type `ty` it leaves to the
    /// constructor's default, recorded among the `omitted` ordinals: the delegation is rewritten
    /// to reach the constructor's default-argument entry, which fills it.
    fn omitted_argument(&mut self, ordinal: usize, ty: Ty, omitted: &mut Vec<u32>) -> ExprId {
        omitted.push(u32::try_from(ordinal).expect("a parameter ordinal fits u32"));
        let absent = self.ir.add_expr(IrExpr::AbsentArgument { ty });
        self.ir.set_logical_type(absent, ty);
        absent
    }

    /// Field stores and anonymous initializers of a same-library file-local class, in member order.
    pub(in super::super) fn initialize_local(
        mut self,
        plan: &super::super::same_library_class::LocalInitialize<'a>,
    ) -> Lowered<ExprId> {
        self.instance_storage = Some(
            super::instance_storage::InstanceStorageFrame::local_initializer(
                plan.class,
                plan.declaring,
                plan.receiver_ty,
                &plan.fields,
                plan.value,
            ),
        );
        self = self.reading_outer_instance(plan.class, plan.outer);
        // The superclass constructor's arguments read the constructor's values, which this
        // initialization's frame numbers as the constructor does.
        if !plan.superclass_arguments.is_empty() {
            let params = self.ir.classes[plan.class as usize]
                .super_ctor_params
                .clone();
            let mut arguments = Vec::with_capacity(plan.superclass_arguments.len());
            let mut omitted = Vec::new();
            for (ordinal, (argument, &ty)) in
                plan.superclass_arguments.iter().zip(&params).enumerate()
            {
                arguments.push(match *argument {
                    Some(argument) => self.expression(argument)?,
                    None => self.omitted_argument(ordinal, ty, &mut omitted),
                });
            }
            let classifier = self.ir.classes[plan.class as usize].fq_name_id();
            self.ir.classes[plan.class as usize].super_args = arguments;
            if !omitted.is_empty() {
                self.ir
                    .super_constructor_default_arguments
                    .insert(classifier, omitted);
            }
        }
        let mut stmts = Vec::new();
        for step in &plan.steps {
            let statement = match step {
                // A value class's box stores the value its construction receives: only its
                // initializer blocks run.
                InitializationStep::Field { .. } if plan.value => continue,
                InitializationStep::Field { index, value } => {
                    let receiver = self.read(plan.receiver_symbol)?;
                    self.initializer_store(plan.fields[*index as usize].symbol, receiver, *value)?
                }
                InitializationStep::Block(statements) => {
                    // The block declares the `var`s its closures may capture.
                    self.capturing_nested_reads_of(statements);
                    self.block(statements)?
                }
            };
            stmts.push(statement);
        }
        let body = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.callable_scopes.insert(body);
        Ok(body)
    }

    /// A member of a same-library file-local class, reading and writing that class's fields.
    pub(in super::super) fn reading_local_fields(
        mut self,
        member: &super::super::same_library_class::LocalMemberFields<'a>,
    ) -> Self {
        self.instance_storage = Some(super::instance_storage::InstanceStorageFrame::local_member(
            member.class,
            member.declaring,
            member.receiver,
            &member.fields,
            member.properties.clone(),
            member.value,
        ));
        self.reading_outer_instance(member.class, member.outer)
            .designating_within(member.enclosing.clone())
    }

    /// The enclosing receiver a member of an inner class hands to a closure or an object literal
    /// when it captures `symbol`, the outer class's `this`, which the member reads from its
    /// outer-instance field: that field's type and the receiver it captures as. `None` when
    /// `symbol` is not that outer instance.
    pub(in super::super) fn outer_instance_capture(
        &self,
        symbol: &KlibIrSymbol,
    ) -> Lowered<Option<(Ty, crate::ir::IrCapturedReceiver)>> {
        let Some(field) = self
            .captures
            .get(symbol)
            .copied()
            .filter(|field| field.outer_instance)
        else {
            return Ok(None);
        };
        let ty = self.ir.classes[field.class as usize].fields[field.index as usize].ty;
        let classifier = ty
            .kotlin_class_internal()
            .ok_or_else(|| mismatch("an outer instance has no declared classifier"))?;
        Ok(Some((
            ty,
            crate::ir::IrCapturedReceiver::Enclosing {
                owner: None,
                classifier,
            },
        )))
    }

    /// An inner class's bodies read the outer class's `this` from the field its constructor
    /// stores the outer instance in.
    pub(in super::super) fn reading_outer_instance(
        mut self,
        class: crate::ir::ClassId,
        outer: Option<super::super::same_library_class::OuterInstance<'a>>,
    ) -> Self {
        if let Some(outer) = outer {
            let class_name = self.ir.classes[class as usize].fq_name_id();
            self.captures.insert(
                outer.symbol.clone(),
                super::object_literals::CaptureField {
                    class,
                    index: outer.field,
                    class_name,
                    outer_instance: true,
                    cell: None,
                },
            );
        }
        self
    }
}

/// What a secondary constructor's delegation to another constructor of its own class carries: the
/// arguments it passes, the temporaries a reordered delegation evaluates them into, and the
/// initializer a constructor that leaves the class runs after it.
struct OwnDelegation<'a, 'b> {
    arguments: &'b [Option<crate::metadata::klib_ir::tree::KlibIrExprId>],
    temporaries: &'a [KlibIrStatement],
    initialization: Option<&'b super::super::same_library_class::LocalInstanceInitialization<'a>>,
}
