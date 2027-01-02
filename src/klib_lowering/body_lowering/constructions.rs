//! Calls of dependency constructors and reads of dependency singletons and enum constants.
//!
//! A constructor call lowers as checked FIR lowers the source construction of a dependency class:
//! one construction of the class by the provider's constructor identity, with its supplied operands
//! in declaration order and the ordinals of the parameters it leaves to their defaults. An object
//! value lowers as the source reference of the singleton: its classifier's singleton value. An enum
//! entry lowers as the source reference of the constant, of the enum class the linker realized.

use super::{mismatch, unsupported, BodyLowering, Lowered};
use crate::ir::{Callee, ExprId, IrExpr};
use crate::metadata::klib_ir::tree::KlibIrMemberAccess;
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::{Ty, TyKind};

pub(super) struct ConstructorOperands {
    pub(super) declaration: super::super::constructor_calls::ConstructorDeclaration,
    pub(super) external_target: Option<crate::fir::ExternalCallableId>,
    /// The constructor of the module being compiled the call constructs through, for a class the
    /// module redeclares.
    pub(super) program: Option<crate::fir::DeclarationId>,
    pub(super) local_target: Option<crate::ir::IrConstructorTarget>,
    /// The constructor of the class this unit materializes that a dependency constructor call
    /// selects.
    pub(super) materialized: Option<crate::ir::IrConstructorTarget>,
    /// The function this unit runs as the allocation, for a class the target lays out itself.
    pub(super) body: Option<crate::ir::FunId>,
    pub(super) params: Vec<Ty>,
    pub(super) args: Vec<ExprId>,
    pub(super) defaults: Vec<u32>,
}

impl BodyLowering<'_> {
    /// The value of the dependency object `symbol`, typed `ty`: the object's own class type.
    pub(super) fn object_value(&mut self, symbol: &KlibIrSymbol, ty: Ty) -> Lowered<ExprId> {
        if symbol.kind != KlibIrSymbolKind::Class {
            return Err(mismatch("an object value's symbol is not a class"));
        }
        // An object private to this body's library is installed in the unit, as a construction of
        // a private class is; any other object is the singleton its provider declares.
        let local = self.linker.local_class(&symbol.signature)?;
        let classifier = match (local, &symbol.signature) {
            (Some(classifier), _) => classifier,
            (None, KlibIrSignature::Public(object)) => {
                super::super::klib_types::classifier_name(object)?
            }
            (None, _) => return unsupported("a file-private object value"),
        };
        let object = crate::types::builtin_semantic(classifier).unwrap_or(Ty::obj_name(classifier));
        if ty != object {
            return Err(mismatch("an object value is typed apart from its object"));
        }
        if local.is_some() {
            self.linker.link_local_object(self.ir, &symbol.signature)?;
        } else {
            self.linker.singleton(self.ir, classifier)?;
        }
        // Recorded as checked FIR lowering records the source reference: `Unit` is its builtin
        // type rather than its class.
        let value = self.ir.add_expr(IrExpr::SingletonValue { classifier });
        self.ir.set_logical_type(value, object);
        Ok(value)
    }

    pub(super) fn enum_entry_value(&mut self, symbol: &KlibIrSymbol, ty: Ty) -> Lowered<ExprId> {
        if symbol.kind != KlibIrSymbolKind::EnumEntry {
            return Err(mismatch("an enum entry read's symbol is not an enum entry"));
        }
        let KlibIrSignature::Public(entry) = &symbol.signature else {
            return unsupported("a file-private enum entry");
        };
        let (classifier, name) = self.linker.enum_entry(self.ir, entry)?;
        if ty != Ty::obj_name(classifier) {
            return Err(mismatch("an enum entry read is typed apart from its enum"));
        }
        let value = self.ir.add_expr(IrExpr::EnumEntry {
            classifier,
            name: name.into(),
            self_receiver: None,
        });
        self.ir.set_logical_type(value, ty);
        Ok(value)
    }

    /// The constructor a call selects, with its supplied operands lowered in declaration order
    /// against the parameters the construction of `ty` instantiates, and the ordinals it leaves to
    /// their defaults. A construction and a delegation to a superclass constructor share it.
    pub(super) fn constructor_operands(
        &mut self,
        access: &KlibIrMemberAccess,
        constructor_type_arguments: u32,
        ty: Ty,
        role: super::ConstructorRole,
    ) -> Lowered<ConstructorOperands> {
        if access.symbol.kind != KlibIrSymbolKind::Constructor {
            return Err(mismatch("a constructor call's symbol is not a constructor"));
        }
        if constructor_type_arguments != 0 {
            return unsupported("a call of a generic constructor");
        }
        let mut type_arguments = access
            .type_arguments
            .iter()
            .map(|argument| {
                let argument = argument
                    .ok_or_else(|| mismatch("a constructor leaves a class type argument unset"))?;
                self.semantic(argument)
            })
            .collect::<Lowered<Vec<_>>>()?;
        let (declaration, external_target, program, local_target, materialized, body) =
            match &access.symbol.signature {
                KlibIrSignature::Public(callee)
                    if !self.linker.links_privately(&access.symbol.signature) =>
                {
                    let linked = self.linker.link_constructor(self.ir, callee, role)?;
                    let (external, program) = match linked.target {
                        super::ConstructorTarget::External(target) => (Some(target), None),
                        super::ConstructorTarget::Program(declaration) => (None, Some(declaration)),
                    };
                    (
                        linked.declaration,
                        external,
                        program,
                        None,
                        linked.materialized,
                        linked.body,
                    )
                }
                signature => {
                    let linked = self.linker.link_local_constructor(self.ir, signature)?;
                    if linked.object {
                        return Err(mismatch("a constructor call creates an object's instance"));
                    }
                    (
                        linked.declaration,
                        None,
                        None,
                        Some(linked.target),
                        None,
                        None,
                    )
                }
            };
        // An inner class's type applies its outer class's type arguments after its own; the call
        // passes only its own, and the outer ones are those of the class type it constructs. A
        // construction whose own arguments the checker captured (`Inner<*>`) is typed with that
        // use-site projection, while the call instantiates the constructor with the captured
        // argument's bound.
        if declaration.enclosing_instance {
            let applied = ty.type_args();
            let own = type_arguments.len();
            if applied.len() < own
                || !applied[..own]
                    .iter()
                    .zip(&type_arguments)
                    .all(|(applied, own)| applied_argument_instantiates(*applied, *own))
            {
                return Err(mismatch(
                    "an inner class construction is typed apart from its type arguments",
                ));
            }
            type_arguments.extend_from_slice(&applied[own..]);
        }
        let params = declaration.instantiate(&type_arguments, ty, |argument, bound| {
            self.linker
                .constructor_bound(self.header.type_parameters(), argument, bound)
        })?;
        let arguments = super::super::constructor_calls::constructor_arguments(
            access,
            declaration.enclosing_instance,
        )?;
        if arguments.len() != params.len() {
            return Err(mismatch(
                "a constructor call passes another number of arguments than its constructor declares",
            ));
        }
        let mut args = Vec::with_capacity(arguments.len());
        let mut defaults = Vec::new();
        let (declared, formals) = declaration.capture_formals();
        for (ordinal, (argument, parameter)) in arguments.into_iter().zip(&params).enumerate() {
            match argument {
                Some(argument) => {
                    let site =
                        declared
                            .get(ordinal)
                            .map(|&declared_parameter| super::CaptureSite {
                                declared: declared_parameter,
                                parameters: &declared,
                                formals: &formals,
                            });
                    args.push(self.operand_capturing(argument, *parameter, site)?)
                }
                // A default's ordinal counts the value parameters, after an outer instance.
                None if declaration.default_allowed(ordinal) => {
                    defaults.push((ordinal - usize::from(declaration.enclosing_instance)) as u32)
                }
                None => {
                    return Err(mismatch(
                        "a constructor omits a parameter without a declared default",
                    ))
                }
            }
        }
        Ok(ConstructorOperands {
            declaration,
            external_target,
            program,
            local_target,
            materialized,
            body,
            params,
            args,
            defaults,
        })
    }

    /// `Array<T>(size, init)` or `IntArray(size, init)` as kotlinc's array-constructor lowering
    /// writes it: the allocation, then a loop storing `init(index)` into each slot.
    fn array_initialization(
        &mut self,
        array_type: Ty,
        element: Ty,
        size: ExprId,
        initializer: ExprId,
        initializer_type: Ty,
    ) -> Lowered<ExprId> {
        use crate::ir::{Callee, IrBinOp, IrConst, IrIntrinsic};
        let mut statements = Vec::new();
        let hold = |this: &mut Self, value: ExprId, ty: Ty, statements: &mut Vec<ExprId>| {
            let slot = this.locals.anonymous_slot();
            statements.push(this.ir.add_expr(IrExpr::Variable {
                index: slot,
                ty,
                init: Some(value),
                named: false,
            }));
            slot
        };
        let size_slot = hold(self, size, Ty::Int, &mut statements);
        let size_read = self.ir.add_expr(IrExpr::GetValue(size_slot));
        let allocation = self.ir.add_expr(IrExpr::NewArray {
            array_type,
            size: size_read,
        });
        let array_slot = hold(self, allocation, array_type, &mut statements);
        let initializer_slot = hold(self, initializer, initializer_type, &mut statements);
        let zero = self.ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let index_slot = hold(self, zero, Ty::Int, &mut statements);
        let index = self.ir.add_expr(IrExpr::GetValue(index_slot));
        let bound = self.ir.add_expr(IrExpr::GetValue(size_slot));
        let condition = self
            .ir
            .add_expr(IrExpr::primitive_bin_op(IrBinOp::Lt, index, bound));
        let function = self.ir.add_expr(IrExpr::GetValue(initializer_slot));
        let argument = self.ir.add_expr(IrExpr::GetValue(index_slot));
        let value = self.ir.add_expr(IrExpr::InvokeFunction {
            func: function,
            args: vec![argument],
            params: vec![Ty::Int],
            ret: element,
            owner: None,

            stray_argument_end: false,
        });
        let array = self.ir.add_expr(IrExpr::GetValue(array_slot));
        let position = self.ir.add_expr(IrExpr::GetValue(index_slot));
        let set = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::array_set(),
                ret: Ty::Unit,
            }),
            dispatch_receiver: Some(array),
            args: vec![position, value],
        });
        let body = self.ir.add_expr(IrExpr::Block {
            stmts: vec![set],
            value: None,
        });
        let index = self.ir.add_expr(IrExpr::GetValue(index_slot));
        let one = self.ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let increment = self.ir.add_arithmetic(IrBinOp::Add, index, one, Ty::Int);
        let update = self.ir.add_expr(IrExpr::SetValue {
            var: index_slot,
            value: increment,
        });
        statements.push(self.ir.add_expr(IrExpr::While {
            cond: condition,
            body,
            update: Some(update),
            post_test: false,
            label: None,
            inline_return_frame: false,
        }));
        let result = self.ir.add_expr(IrExpr::GetValue(array_slot));
        Ok(self.ir.add_expr(IrExpr::Block {
            stmts: statements,
            value: Some(result),
        }))
    }

    pub(super) fn constructor_call(
        &mut self,
        access: &KlibIrMemberAccess,
        constructor_type_arguments: u32,
        ty: Ty,
    ) -> Lowered<ExprId> {
        if let Some(linked) = self
            .linker
            .link_js_external_constructor(self.ir, &access.symbol.signature)?
        {
            return self.js_external_construction(access, constructor_type_arguments, linked, ty);
        }
        let operands = self.constructor_operands(
            access,
            constructor_type_arguments,
            ty,
            super::ConstructorRole::Allocation,
        )?;
        let construction = self.construct(operands, ty)?;
        Ok(self.typed(construction, ty))
    }

    /// A construction of an external class the host implements: a call of the operation that
    /// constructs it, with every parameter supplied.
    fn js_external_construction(
        &mut self,
        access: &KlibIrMemberAccess,
        constructor_type_arguments: u32,
        linked: super::LinkedCallee,
        ty: Ty,
    ) -> Lowered<ExprId> {
        if access.symbol.kind != KlibIrSymbolKind::Constructor
            || constructor_type_arguments != 0
            || !access.type_arguments.is_empty()
            || linked.ret != ty
        {
            return Err(mismatch(
                "a construction of an external class is typed apart from its constructor",
            ));
        }
        let arguments = super::super::constructor_calls::constructor_arguments(access, false)?;
        if arguments.len() != linked.params.len() {
            return Err(mismatch(
                "a constructor call passes another number of arguments than its constructor declares",
            ));
        }
        let mut args = Vec::with_capacity(arguments.len());
        for (argument, parameter) in arguments.into_iter().zip(&linked.params) {
            let argument = argument.ok_or_else(|| {
                mismatch("an external constructor omits a parameter without a declared default")
            })?;
            args.push(self.operand(argument, *parameter)?);
        }
        let call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(linked.callee),
            dispatch_receiver: None,
            args,
        });
        self.ir.set_logical_type(call, ty);
        Ok(call)
    }

    pub(super) fn constructor_reference_call(
        &mut self,
        access: &KlibIrMemberAccess,
        parameters: &[Ty],
        ty: Ty,
    ) -> Lowered<(ExprId, crate::ir::IrCallableReferenceTarget)> {
        let operands =
            self.constructor_operands(access, 0, ty, super::ConstructorRole::Allocation)?;
        if operands.declaration.enclosing_instance
            || operands.params.as_slice() != parameters
            || !operands.defaults.is_empty()
        {
            return Err(mismatch(
                "a constructor reference does not forward the selected constructor's parameters",
            ));
        }
        let declaration = match (
            operands.external_target,
            operands.program,
            operands.local_target,
        ) {
            (Some(declaration), None, None) => {
                crate::ir::IrConstructorReferenceDeclaration::External(declaration)
            }
            (None, Some(declaration), None) => {
                crate::ir::IrConstructorReferenceDeclaration::Module(declaration)
            }
            // A class private to its library has no declaration a provider publishes; its
            // constructor is the one the construction itself selects by place.
            (None, None, Some(target)) => {
                crate::ir::IrConstructorReferenceDeclaration::Local(target)
            }
            _ => {
                return unsupported(
                    "a constructor reference without a checked declaration identity",
                )
            }
        };
        let target = crate::ir::IrCallableReferenceTarget::Constructor {
            classifier: operands.declaration.classifier,
            declaration,
        };
        Ok((self.construct(operands, ty)?, target))
    }

    fn construct(&mut self, operands: ConstructorOperands, ty: Ty) -> Lowered<ExprId> {
        let ConstructorOperands {
            declaration,
            external_target,
            program,
            local_target,
            materialized,
            body,
            params,
            args,
            defaults,
        } = operands;
        match declaration.semantic_role {
            Some(crate::types::SemanticCallRole::KotlinArrayAllocation) => {
                // The allocated type is the constructed class's application: `Array<T>` with its
                // one element type, or the primitive array class itself.
                let allocates = if declaration.classifier == crate::types::wk::array() {
                    ty.is_reference_array() && ty.type_args().len() == 1
                } else {
                    ty == Ty::obj_name(declaration.classifier)
                        && crate::types::prim_array_element(declaration.classifier).is_some()
                };
                if !allocates || params != [Ty::Int] || !defaults.is_empty() {
                    return Err(mismatch(
                        "an array allocation has another constructor shape",
                    ));
                }
                let [size] = args.as_slice() else {
                    return Err(mismatch("an array allocation does not supply its size"));
                };
                return Ok(self.ir.add_expr(IrExpr::NewArray {
                    array_type: ty,
                    size: *size,
                }));
            }
            Some(_) => return unsupported("an unmodelled constructor semantic role"),
            None => {}
        }
        if let Some(declared) = declaration.array_initializer_element() {
            // A reference array stores the instantiated element; a primitive array's is fixed.
            let element = if ty.is_reference_array() {
                ty.type_args()[0]
            } else {
                declared
            };
            let ([_, initializer_type], [size, initializer]) = (params.as_slice(), args.as_slice())
            else {
                return Err(mismatch(
                    "an array initialization does not supply its size and initializer",
                ));
            };
            return self.array_initialization(ty, element, *size, *initializer, *initializer_type);
        }
        // An allocating entry runs the selected constructor in this unit.
        if let Some(function) = body {
            let callee = if defaults.is_empty() {
                Callee::local(function)
            } else {
                Callee::LocalWithDefaults {
                    function,
                    defaults: defaults.into_boxed_slice(),
                    type_arguments: Box::default(),
                }
            };
            return Ok(self.ir.add_expr(IrExpr::Call {
                callee: Box::new(callee),
                dispatch_receiver: None,
                args,
            }));
        }
        let site = self.ir.add_expr(IrExpr::New {
            internal: declaration.classifier,
            args,
            ctor_params: Some(params),
            declared_params: Some(declaration.declared_parameters().into()),
            ctor_desc: None,
            external_target,
            defaults: defaults.into_boxed_slice(),
            default_prefix_count: u32::from(declaration.enclosing_instance),
        });
        // The construction selects its constructor by place, as a source construction records it:
        // a generic class's instantiated parameters need not spell its declared ones.
        let target = local_target.or(materialized);
        if let Some(target) = target {
            self.ir.construction_targets.insert(site, target);
        }
        if let Some(constructor) = program {
            self.ir
                .module_constructions
                .selected
                .insert(site, constructor);
        }
        Ok(site)
    }
}

/// Whether the class type's argument `applied` is what a construction instantiating its
/// constructor with `own` produces: the argument itself, or a covariant or star projection of it.
fn applied_argument_instantiates(applied: Ty, own: Ty) -> bool {
    applied == own
        || (matches!(
            applied.kind(),
            TyKind::OutProjection(_) | TyKind::StarProjection(_)
        ) && applied.projection_inner() == Some(own))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrArguments, KlibIrExprKind};

    #[test]
    fn klib_constructor_call_rejects_receiver_slots_instead_of_value_arguments() {
        let mut arena = KlibIrArena::default();
        let value = arena.push_expr(None, KlibIrExprKind::Missing);
        let symbol = KlibIrSymbol {
            kind: KlibIrSymbolKind::Constructor,
            signature: KlibIrSignature::Public(
                crate::metadata::id_signature::KlibPublicIdSignature::classifier(
                    crate::types::type_name("demo/Carrier"),
                ),
            ),
        };
        for (dispatch_receiver, extension_receiver) in [
            (Some(value), None),
            (None, Some(value)),
            (Some(value), Some(value)),
        ] {
            let access = KlibIrMemberAccess {
                symbol: symbol.clone(),
                arguments: KlibIrArguments::Split {
                    dispatch_receiver,
                    extension_receiver,
                    values: Vec::new(),
                },
                type_arguments: Vec::new(),
                origin: None,
            };
            assert!(
                matches!(
                    crate::klib_lowering::constructor_calls::constructor_arguments(&access, false),
                    Err(super::super::super::decline::KlibBodyDeclineReason::SignatureMismatch(_))
                ),
                "a constructor cannot reinterpret a receiver as a value argument"
            );
        }
        for arguments in [
            KlibIrArguments::Flat(vec![Some(value), None]),
            KlibIrArguments::Split {
                dispatch_receiver: None,
                extension_receiver: None,
                values: vec![Some(value), None],
            },
        ] {
            let access = KlibIrMemberAccess {
                symbol: symbol.clone(),
                arguments,
                type_arguments: Vec::new(),
                origin: None,
            };
            assert_eq!(
                crate::klib_lowering::constructor_calls::constructor_arguments(&access, false)
                    .unwrap(),
                [Some(value), None]
            );
        }
    }

    #[test]
    fn an_inner_construction_typed_with_a_projection_of_its_own_argument_instantiates_that_argument(
    ) {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let string = Ty::obj("kotlin/String");
        assert!(applied_argument_instantiates(any, any));
        assert!(applied_argument_instantiates(Ty::out_projection(any), any));
        assert!(applied_argument_instantiates(Ty::star_projection(any), any));
        assert!(!applied_argument_instantiates(
            Ty::out_projection(string),
            any
        ));
        assert!(!applied_argument_instantiates(Ty::in_projection(any), any));
        assert!(!applied_argument_instantiates(string, any));
    }
}
