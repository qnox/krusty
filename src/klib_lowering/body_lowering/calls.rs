//! Calls of compiler built-in operators and of dependency functions.
//!
//! A built-in operator lowers as checked FIR lowers the source operator the KLIB serializes as a
//! call of it; a dependency function lowers as a call of its function in the same unit.

use super::super::array_content_members;
use super::super::ir_builtins::{
    BuiltinCallDisposition, BuiltinOperator, BuiltinRelation, DataClassArrayMember,
};
use super::super::klib_types::{
    classifier_name, function_invocation_arity, member_owner, suspend_function_invocation_arity,
};
use super::{
    mismatch, unsupported, BodyLowering, LinkedAccessor, LinkedAccessorCall, LinkedCallee, Lowered,
};
use crate::fir::FirTypeParameterRef;
use crate::ir::{
    Callee, ExprId, IrBinOp, IrCheckedOperation, IrCheckedSubstitution, IrConst, IrExpr,
    IrIntrinsic, IrPropertyDispatch,
};
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::klib_ir::tree::{
    KlibIrArguments, KlibIrExprId, KlibIrExprKind, KlibIrMemberAccess, KlibIrStatement,
    KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::{EqualityMode, Ty, TyKind};

use super::super::decline::KlibBodyDeclineReason;

/// How a call of a member reaches its implementation.
#[derive(Clone, PartialEq, Eq)]
enum CallDispatch {
    /// Through the receiver's dispatch table when a subclass may override the member.
    Virtual,
    /// To the declared implementation itself: a `super` call through the qualifier.
    Direct(DirectCall),
}

/// The `super` call a [`CallDispatch::Direct`] call is: its qualifier, and the simple name of
/// the function it names, which a call realized outside the unit carries to its target.
#[derive(Clone, PartialEq, Eq)]
struct DirectCall {
    qualifier: crate::types::TypeName,
    function: Option<String>,
}

impl BodyLowering<'_> {
    /// A call of a compiler built-in operator or of a dependency function. A built-in operator
    /// lowers as checked FIR lowers the source operator it serializes; a dependency function
    /// lowers as a call of its function in the same unit.
    pub(super) fn call(&mut self, access: &KlibIrMemberAccess, ty: Ty) -> Lowered<ExprId> {
        if access.symbol.kind != KlibIrSymbolKind::Function {
            return Err(mismatch("a call target's symbol is not a function"));
        }
        let inherited = match self.linker.inherited_member(&access.symbol.signature)? {
            Some(member) => Some(member),
            None => self
                .linker
                .inherited_local_member(&access.symbol.signature)?,
        };
        let signature = inherited.as_ref().unwrap_or(&access.symbol.signature);
        let callee = match signature {
            KlibIrSignature::Public(callee) if !self.linker.links_privately(signature) => callee,
            KlibIrSignature::Accessor(accessor) if !self.linker.links_privately(signature) => {
                return self.accessor_call(accessor, access, ty)
            }
            KlibIrSignature::Public(_)
            | KlibIrSignature::Accessor(_)
            | KlibIrSignature::FileLocal { .. }
            | KlibIrSignature::TypeParameter { .. } => {
                if let Some(local) = self.local_functions.get(signature).cloned() {
                    return self.local_function_call(&local, access, ty);
                }
                let linked = match self.object_members.get(signature) {
                    Some(member) => member.linked(),
                    None => self.linker.link_local_function(self.ir, signature)?,
                };
                return self.linked_call(linked, access, ty);
            }
        };
        if let Some(operation) = self.linker.atomic_field(callee)? {
            return self.atomic_field(operation, access, ty);
        }
        if let Some(operation) = self.linker.atomic_array_element(callee)? {
            return self.atomic_array_element(operation, access, ty);
        }
        if let Some(arity) = suspend_function_invocation_arity(callee) {
            if !access.type_arguments.is_empty() {
                return Err(mismatch(
                    "a suspend function invocation is called with type arguments",
                ));
            }
            return self.function_invocation(access, arity, ty, true);
        }
        if let Some(arity) = function_invocation_arity(callee) {
            if !access.type_arguments.is_empty() {
                return Err(mismatch(
                    "a function invocation is called with type arguments",
                ));
            }
            return self.function_invocation(access, arity, ty, false);
        }
        let values = arguments(access).len().saturating_sub(1);
        if self.linker.inherits_function_invocation(callee, values) {
            if !access.type_arguments.is_empty() {
                return Err(mismatch(
                    "a function invocation is called with type arguments",
                ));
            }
            return self.function_invocation(access, values, ty, false);
        }
        // A checked source call or retained external export needs the exact declaration edge.
        // Only a builtin without either obligation is folded into its common-IR operation.
        let operator = match self
            .builtins
            .call_disposition(callee, || self.linker.requires_declaration(callee))?
        {
            BuiltinCallDisposition::Common(operator) => operator,
            BuiltinCallDisposition::RetainedDeclaration => {
                if !access.type_arguments.is_empty() {
                    return unsupported("a call of a generic declaration");
                }
                return self.dependency_call(callee, access, ty);
            }
            BuiltinCallDisposition::Dependency => {
                let signature = crate::libraries::KlibDeclarationSignature::Public(callee.clone());
                if let Some((classifier, member)) =
                    self.linker.implicit_enum_member(self.ir, &signature)?
                {
                    return self.implicit_enum_member(classifier, member, access, ty);
                }
                if let Some(suspension) = self.linker.unintercepted_suspension(&signature)? {
                    return self.unintercepted_suspension_call(suspension, access, ty);
                }
                if let Some(reflection) = self.linker.enum_reflection(&signature)? {
                    return self.enum_reflection_call(reflection, access, ty);
                }
                if let Some(intrinsic) = self.linker.continuation_intrinsic(&signature)? {
                    return self.continuation_intrinsic_call(intrinsic, access, ty);
                }
                if let Some(expansion) = self.linker.intercepted_continuation(&signature)? {
                    return self.intercepted_continuation_call(expansion, access, ty);
                }
                if let Some(primitive) = self.linker.common_primitive(&signature)? {
                    return self.primitive_call(primitive, access, ty);
                }
                if let Some(operation) = self.linker.called_range_construction(&signature)? {
                    let call = self.dependency_call(callee, access, ty)?;
                    return Ok(self.called_range_construction(call, operation));
                }
                return self.dependency_call(callee, access, ty);
            }
        };
        if operator == BuiltinOperator::CheckNotNull {
            return self.not_null_assertion(access, ty);
        }
        if operator == BuiltinOperator::NoWhenBranchMatched {
            return unsupported(
                "`noWhenBranchMatchedException` outside an exhaustive `when`'s `else`",
            );
        }
        if !access.type_arguments.is_empty() {
            return Err(mismatch(
                "a built-in operator is called with type arguments",
            ));
        }
        match operator {
            BuiltinOperator::Relation(relation) => self.relation(access, relation, ty),
            BuiltinOperator::Not => self.negation(access, ty),
            BuiltinOperator::IsNan { operand } => self.is_nan(access, operand, ty),
            BuiltinOperator::DataClassArrayMember(member) => {
                self.data_class_array_member(access, member, ty)
            }
            BuiltinOperator::NumericConversion { from, to } => {
                self.numeric_conversion(access, from, to, ty)
            }
            equality => self.equality(access, equality, ty, false),
        }
    }

    fn primitive_call(
        &mut self,
        primitive: super::super::primitive_calls::CommonPrimitiveCall,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        use super::super::primitive_calls::CommonPrimitive;
        if primitive.operation == CommonPrimitive::EmptyArray {
            if access.type_arguments.len() != 1 || !ty.is_reference_array() {
                return Err(mismatch(
                    "an empty array factory is called with another shape than its declaration's",
                ));
            }
            let size = self.ir.add_expr(IrExpr::Const(IrConst::Int(0)));
            let array = self.ir.add_expr(IrExpr::NewArray {
                array_type: ty,
                size,
            });
            return Ok(self.typed(array, ty));
        }
        let reference_literal = primitive.operation == CommonPrimitive::ReferenceArrayLiteral;
        if reference_literal {
            if access.type_arguments.len() != 1 || !ty.is_reference_array() {
                return Err(mismatch(
                    "a reference array factory is called with another shape than its declaration's",
                ));
            }
        } else if !access.type_arguments.is_empty() {
            return Err(mismatch("a common primitive is called with type arguments"));
        }
        // The packed array of a reference array literal is `Array<out E>` for the `Array<E>` the
        // call has, as the declaration's vararg parameter states it.
        let literal_params = [match ty.type_args() {
            &[element] if reference_literal => {
                Ty::obj_args("kotlin/Array", &[Ty::out_projection(element)])
            }
            _ => ty,
        }];
        let params = if reference_literal {
            &literal_params[..]
        } else {
            &primitive.params
        };
        let ret = if reference_literal { ty } else { primitive.ret };
        let operands = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: primitive.receiver,
                params,
                ret,
                declared_result: ret,
                context_count: 0,
                class_type_parameters: &primitive.class_type_parameters,
                parameter_defaults: &[],
                // An array factory's one parameter is its vararg.
                vararg: (primitive.operation == CommonPrimitive::ArrayLiteral || reference_literal)
                    .then_some(0),
                declaration: None,
            },
        )?;
        // An array factory is the array its one vararg argument packs, as checked FIR lowers a
        // source call of it to an array literal. Every other primitive is a member operation.
        let (Some(receiver), Some(receiver_type)) = (operands.receiver, primitive.receiver) else {
            return match (primitive.operation, operands.args.as_slice()) {
                (
                    CommonPrimitive::ArrayLiteral | CommonPrimitive::ReferenceArrayLiteral,
                    &[array],
                ) => Ok(self.typed(array, operands.ret)),
                _ => Err(mismatch(
                    "a member primitive is called without its dispatch receiver",
                )),
            };
        };
        Ok(match primitive.operation {
            CommonPrimitive::Unary(operation) => {
                // Match checked FIR's selected promotion before unary realization. In particular,
                // negate is an IEEE unary operation, never subtraction from positive zero.
                let operand = if receiver_type == primitive.ret {
                    receiver
                } else {
                    self.coercion(receiver, primitive.ret)
                };
                match operation {
                    crate::libraries::PrimitiveUnaryIntrinsic::Identity => operand,
                    crate::libraries::PrimitiveUnaryIntrinsic::Negate => {
                        self.ir.add_expr(IrExpr::PrimitiveNeg {
                            operand,
                            ty: primitive.ret,
                        })
                    }
                }
            }
            // The ordinary read of the property, as checked FIR lowers a source read of it.
            CommonPrimitive::PropertyRead(_) => {
                let target = primitive
                    .property
                    .expect("an authenticated property read names its property");
                self.ir.add_expr(IrExpr::Checked(Box::new(
                    IrCheckedOperation::ExternalPropertyRead {
                        target,
                        dispatch: IrPropertyDispatch::Ordinary,
                        receiver: Some(receiver),
                        arguments: Vec::new(),
                        parameters: Vec::new(),
                        result: operands.ret,
                        substitutions: Vec::new(),
                        source_receiver: operands.receiver_type,
                    },
                )))
            }
            // A numeric conversion, as checked FIR lowers the source conversion.
            CommonPrimitive::ArrayLiteral
            | CommonPrimitive::ReferenceArrayLiteral
            | CommonPrimitive::EmptyArray => {
                return Err(mismatch(
                    "an array factory is called with a dispatch receiver",
                ))
            }
            CommonPrimitive::Conversion => self.ir.add_expr(IrExpr::type_op(
                crate::ir::IrTypeOp::ImplicitCoercion,
                receiver,
                primitive.ret,
            )),
            // The character at the index, as checked FIR lowers a source `String.get` call.
            CommonPrimitive::StringGet => {
                let &[index] = operands.args.as_slice() else {
                    return Err(mismatch(
                        "a string read is called with another shape than its declaration's",
                    ));
                };
                let read = self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::Intrinsic {
                        operation: IrIntrinsic::StringGet,
                        ret: Ty::Char,
                    }),
                    dispatch_receiver: Some(receiver),
                    args: vec![index],
                });
                self.typed(read, Ty::Char)
            }
            // `compareTo` of a builtin scalar, as checked FIR lowers a call of it: the comparison
            // at the provider's common carrier, the operands promoted to a numeric carrier first.
            CommonPrimitive::Compare { operand } => {
                let (&[other], &[other_type]) =
                    (operands.args.as_slice(), operands.params.as_slice())
                else {
                    return Err(mismatch(
                        "a comparison is called with another shape than its declaration's",
                    ));
                };
                let promote = |lowering: &mut Self, value, ty: Ty| {
                    if ty == operand || matches!(ty, Ty::Char | Ty::Boolean) {
                        value
                    } else {
                        lowering.coercion(value, operand)
                    }
                };
                let receiver = promote(self, receiver, receiver_type);
                let other = promote(self, other, other_type);
                let relational_operator = matches!(
                    access.origin.as_deref(),
                    Some("LT" | "GT" | "LTEQ" | "GTEQ")
                );
                let compare = self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::Intrinsic {
                        operation: IrIntrinsic::PrimitiveCompare {
                            operand,
                            relational_operator,
                        },
                        ret: Ty::Int,
                    }),
                    dispatch_receiver: Some(receiver),
                    args: vec![other],
                });
                self.typed(compare, Ty::Int)
            }
            // The source range operator over the receiver and the end bound, as checked FIR
            // lowers `start..end` once the provider's declaration fixed the range it builds.
            CommonPrimitive::RangeConstruction(operation) => {
                let (&[end], &[end_type]) = (operands.args.as_slice(), operands.params.as_slice())
                else {
                    return Err(mismatch(
                        "a range construction is called with another shape than its declaration's",
                    ));
                };
                self.ir.add_expr(IrExpr::Checked(Box::new(
                    IrCheckedOperation::RangeConstruction {
                        operation,
                        start: receiver,
                        start_type: receiver_type,
                        end,
                        end_type,
                        result: primitive.ret,
                        // A support body builds a range this way only on a target laying out
                        // the range class itself: no declaration is called to build it.
                        declaration: None,
                    },
                )))
            }
        })
    }

    /// The range operator call `call` as the range construction checked FIR lowers a source
    /// `start..end` to on a target that does not lay out the range class: the construction
    /// realized by calling `declaration`. A call this lowering wrapped stays as it is.
    fn called_range_construction(
        &mut self,
        call: ExprId,
        operation: crate::fir::FirRangeOperation,
    ) -> ExprId {
        let IrExpr::Call {
            callee,
            dispatch_receiver: Some(start),
            args,
        } = self.ir.expr(call)
        else {
            return call;
        };
        let Callee::External {
            target,
            params,
            ret,
            extension_receiver_parameter: None,
            ..
        } = &**callee
        else {
            return call;
        };
        let (&[end], &[end_type]) = (args.as_slice(), params.as_slice()) else {
            return call;
        };
        let (start, declaration, result) = (*start, *target, *ret);
        let start_type = self.lowered_type(start);
        self.ir.exprs[call as usize] =
            IrExpr::Checked(Box::new(IrCheckedOperation::RangeConstruction {
                operation,
                start,
                start_type,
                end,
                end_type,
                result,
                declaration: Some(declaration),
            }));
        call
    }

    /// `operand!!`, lowered as checked FIR lowers the source assertion: the operand, checked for
    /// `null`, typed as its non-null type and widened to `ty` when `ty` is a non-null supertype.
    ///
    /// The intrinsic is `CHECK_NOT_NULL<T0 : Any>(arg0: T0?): T0`: kotlinc types the call by what
    /// consumes it, so it is typed by its type argument or by any supertype of `T0`, nullable or
    /// not (`last = array[i]!!` into a `String?` property), and its operand is an argument of
    /// `T0?`, converted as any call's argument is. A compiler plugin may rewrite the operand after
    /// the type argument was inferred, as atomicfu replaces a reference atomic's read with the
    /// `Any?` read of its field.
    fn not_null_assertion(&mut self, access: &KlibIrMemberAccess, ty: Ty) -> Lowered<ExprId> {
        let (&[Some(operand)], &[Some(asserted)]) = (
            arguments(access).as_slice(),
            access.type_arguments.as_slice(),
        ) else {
            return Err(mismatch(
                "`CHECK_NOT_NULL` is called with another shape than its declaration's",
            ));
        };
        let asserted = self.semantic(asserted)?;
        let operand = self.operand(operand, Ty::nullable(asserted))?;
        if asserted.is_nullable() {
            return Err(mismatch(
                "`CHECK_NOT_NULL` is typed apart from its type argument",
            ));
        }
        // A type parameter whose bound admits null asserts to the intersection `T & Any`, which
        // keeps the parameter's identity; any other operand to its non-null type.
        let non_null = self
            .lowered_type(operand)
            .non_null()
            .marked_definitely_not_null();
        let expected = asserted.marked_definitely_not_null();
        if non_null != expected {
            return Err(mismatch(
                "`CHECK_NOT_NULL` is typed apart from its operand's non-null type",
            ));
        }
        let assertion = self.ir.add_expr(IrExpr::NotNullAssert {
            operand,
            check: crate::ir::NullCheck::Source,
        });
        let assertion = self.typed(assertion, non_null);
        if ty == non_null {
            return Ok(assertion);
        }
        self.upcast(assertion, non_null, ty)
            .ok_or_else(|| mismatch("`CHECK_NOT_NULL` is typed apart from its type argument"))
    }

    /// A data class array member, as a call of the array's content extension on the operand.
    /// The prewalk adds the same extension as the call's edge (`array_content_members`).
    fn data_class_array_member(
        &mut self,
        access: &KlibIrMemberAccess,
        member: DataClassArrayMember,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let Some(array) = array_content_members::operand(access) else {
            return Err(mismatch(
                "a data class array member is called with another shape than its declaration's",
            ));
        };
        let Some(callee) = array_content_members::array_element(self.arena, array)
            .and_then(|element| array_content_members::content_callee(member, element))
        else {
            return unsupported("a data class array member over a non-primitive array");
        };
        let KlibIrSignature::Public(signature) = &callee.signature else {
            unreachable!("an array content extension is a public declaration");
        };
        let access = KlibIrMemberAccess {
            symbol: callee.clone(),
            arguments: KlibIrArguments::Split {
                dispatch_receiver: None,
                extension_receiver: Some(array),
                values: Vec::new(),
            },
            type_arguments: Vec::new(),
            origin: access.origin.clone(),
        };
        self.dependency_call(signature, &access, ty)
    }

    /// `Float.isNaN()` / `Double.isNaN()` as the IEEE fact `value != value`. The dependency body
    /// form admitted here reads a value parameter, so sharing that lowered read between both sides
    /// preserves single evaluation while keeping the operation in common semantic IR.
    fn is_nan(&mut self, access: &KlibIrMemberAccess, operand: Ty, ty: Ty) -> Lowered<ExprId> {
        let &[Some(receiver)] = arguments(access).as_slice() else {
            return Err(mismatch(
                "`isNaN` is called with another shape than its declaration's",
            ));
        };
        if ty != Ty::Boolean
            || !matches!(
                self.arena.expr(receiver).kind,
                KlibIrExprKind::GetValue { .. }
            )
        {
            return Err(mismatch(
                "`isNaN` has another result or receiver form than the realized dependency body",
            ));
        }
        let receiver = self.operand(receiver, operand)?;
        Ok(self.ir.add_expr(IrExpr::Equality {
            op: IrBinOp::Ne,
            mode: EqualityMode::Ieee754,
            lhs: receiver,
            rhs: receiver,
        }))
    }

    /// A numeric conversion member called on its dispatch receiver, lowered as checked FIR lowers
    /// the source `value.toInt()`: a coercion of the receiver to the conversion's result.
    fn numeric_conversion(
        &mut self,
        access: &KlibIrMemberAccess,
        from: Ty,
        to: Ty,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let (&[Some(receiver)], true) = (arguments(access).as_slice(), ty == to) else {
            return Err(mismatch(
                "a numeric conversion is called with another shape than its declaration's",
            ));
        };
        let receiver = self.operand(receiver, from)?;
        Ok(self.ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            receiver,
            to,
        )))
    }

    /// A primitive relation over two operands of one primitive type. On `Float` and `Double` that
    /// relation is the IEEE one, as the built-in is.
    fn relation(
        &mut self,
        access: &KlibIrMemberAccess,
        relation: BuiltinRelation,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let (lhs, rhs) = binary_operands(access, ty)?;
        let lhs = self.operand(lhs, relation.operand)?;
        let rhs = self.operand(rhs, relation.operand)?;
        Ok(self
            .ir
            .add_expr(IrExpr::primitive_bin_op(relation.operator, lhs, rhs)))
    }

    /// `==` (`EQEQ`, or `ieee754equals` on two floating-point operands) or `===` (`EQEQEQ`), or
    /// their negation when `negated`. Checked FIR lowering keeps a source `==` as an equality whose
    /// mode the checker derives from the operand types, and a source `===` as the reference
    /// comparison; the KLIB serializer chose its built-in from the same operand types, so the two
    /// must agree.
    fn equality(
        &mut self,
        access: &KlibIrMemberAccess,
        operator: BuiltinOperator,
        ty: Ty,
        negated: bool,
    ) -> Lowered<ExprId> {
        let (lhs, rhs) = binary_operands(access, ty)?;
        let (lhs, rhs) = match operator {
            // `ieee754equals` compares two values of its own floating-point operand type, so an
            // operand the serialized body reads at the nullable type is the smart cast the
            // checker proved non-null there, as it is for any other builtin's operand.
            BuiltinOperator::Ieee754Equals { operand } => (
                self.ieee754_operand(lhs, operand)?,
                self.ieee754_operand(rhs, operand)?,
            ),
            _ => (self.expression(lhs)?, self.expression(rhs)?),
        };
        let mode = EqualityMode::of_source_operands(self.lowered_type(lhs), self.lowered_type(rhs));
        let op = match (negated, operator) {
            (false, BuiltinOperator::Identical) => IrBinOp::RefEq,
            (true, BuiltinOperator::Identical) => IrBinOp::RefNe,
            (false, _) => IrBinOp::Eq,
            (true, _) => IrBinOp::Ne,
        };
        match (operator, mode) {
            (BuiltinOperator::Identical, _) => {
                Ok(self.ir.add_expr(IrExpr::primitive_bin_op(op, lhs, rhs)))
            }
            (
                BuiltinOperator::Ieee754Equals { .. },
                EqualityMode::Primitive | EqualityMode::Structural,
            ) => unsupported("an IEEE 754 equality of operands other than one floating-point type"),
            (BuiltinOperator::Ieee754Equals { operand }, EqualityMode::Ieee754)
                if self.lowered_type(lhs) != operand =>
            {
                Err(mismatch(
                    "`ieee754equals` compares operands of another type than its own",
                ))
            }
            // A serialized `EQEQ` over two floating-point operands is kotlinc's total-order
            // equality (`Double.equals`), which a source `==` on such operands never serializes
            // as: that is `ieee754equals`. It is the generated value-class `equals`, so it keeps
            // structural semantics instead of the IEEE mode the operand types would suggest.
            (BuiltinOperator::Equals, EqualityMode::Ieee754) => {
                Ok(self.ir.add_expr(IrExpr::Equality {
                    op,
                    mode: EqualityMode::Structural,
                    lhs,
                    rhs,
                }))
            }
            (BuiltinOperator::Equals | BuiltinOperator::Ieee754Equals { .. }, mode) => {
                Ok(self.ir.add_expr(IrExpr::Equality { op, mode, lhs, rhs }))
            }
            (
                BuiltinOperator::Relation(_)
                | BuiltinOperator::Not
                | BuiltinOperator::IsNan { .. }
                | BuiltinOperator::NumericConversion { .. }
                | BuiltinOperator::CheckNotNull
                | BuiltinOperator::NoWhenBranchMatched
                | BuiltinOperator::DataClassArrayMember(_),
                _,
            ) => {
                unreachable!("only an equality operator is lowered as an equality")
            }
        }
    }

    fn ieee754_operand(&mut self, id: KlibIrExprId, operand: Ty) -> Lowered<ExprId> {
        let written = self.ty(self.arena.expr(id), "an IEEE 754 equality operand")?;
        if written == Ty::nullable(operand) {
            // A smart cast to the nullable type of a value a type test proved non-null: the
            // operand is the value itself read at the floating-point type.
            if let KlibIrExprKind::TypeOperator {
                operator: KlibIrTypeOperator::ImplicitCast,
                argument,
                ..
            } = self.arena.expr(id).kind
            {
                if self.is_null_proven_read(argument) {
                    let value = self.expression(argument)?;
                    return self.implicit_cast_of(value, operand, operand);
                }
            }
            self.operand(id, operand)
        } else {
            self.expression(id)
        }
    }

    /// `!` on a `Boolean`. A KLIB serializes a source `!=` or `!==` as the negation of the
    /// equality, marked with the source operator's origin; checked FIR lowering keeps that source
    /// operator as one negated equality, so it lowers as one.
    fn negation(&mut self, access: &KlibIrMemberAccess, ty: Ty) -> Lowered<ExprId> {
        let (&[Some(operand)], true) = (arguments(access).as_slice(), ty == Ty::Boolean) else {
            return Err(mismatch(
                "`Boolean.not` is called with another shape than its declaration's",
            ));
        };
        match access.origin.as_deref() {
            None | Some("EXCL") => {
                let operand = self.operand(operand, Ty::Boolean)?;
                Ok(self.ir.add_negation(operand))
            }
            Some("EXCLEQ" | "EXCLEQEQ") => {
                let expression = self.arena.expr(operand);
                let equality = match &expression.kind {
                    KlibIrExprKind::Call {
                        access,
                        super_qualifier: None,
                    } => match &access.symbol.signature {
                        KlibIrSignature::Public(callee) => self
                            .builtins
                            .operator(callee)
                            .filter(|operator| {
                                !matches!(
                                    operator,
                                    BuiltinOperator::Relation(_) | BuiltinOperator::Not
                                )
                            })
                            .map(|operator| (access, operator)),
                        _ => None,
                    },
                    _ => None,
                };
                let Some((access, operator)) = equality else {
                    return Err(mismatch("a `!=` negates no built-in equality"));
                };
                let inner = self.ty(expression, "call")?;
                self.equality(access, operator, inner, true)
            }
            Some("NOT_IN") => {
                let expression = self.arena.expr(operand);
                // A `!in` negates the `contains` call the membership is. Earlier producers mark that nested
                // call `IN`, with `NOT_IN` on the outer negation.
                // A prepared body has an inline `contains` already inlined: the membership is then
                // the value of the inline-arguments block that holds the inlined call.
                let negates_membership = match &expression.kind {
                    KlibIrExprKind::Call { access, .. } => is_membership_call(access),
                    KlibIrExprKind::Block {
                        origin, statements, ..
                    } => {
                        origin.as_deref() == Some("INLINE_ARGS_CONTAINER")
                            && matches!(statements.last(), Some(KlibIrStatement::Expression(_)))
                    }
                    _ => false,
                };
                if !negates_membership {
                    return Err(mismatch("a `!in` negates no membership call"));
                }
                let operand = self.operand(operand, Ty::Boolean)?;
                Ok(self.ir.add_negation(operand))
            }
            Some(_) => unsupported("a negation of another form than `!`, `!=` or `!==`"),
        }
    }

    /// `f.invoke(arguments)` of a function value `f`, lowered as checked FIR lowers the source
    /// `f(arguments)`: an invocation of the value with the parameter types its function type
    /// declares, typed with the call's result.
    /// The function type a class implements at `arity`, as the class applies it: `ComposableLambda`
    /// is a `Function2<Composer, Int, Any?>`. `None` when `actual` is no function value at `arity`.
    pub(super) fn implemented_function_type(&self, actual: Ty, arity: usize) -> Option<Ty> {
        let owner =
            crate::libraries::function_classifiers::function_type(arity).kotlin_class_internal()?;
        let applied = self.applied_supertype(actual.non_null(), owner)?;
        match applied.kind() {
            TyKind::Fun(_) => Some(applied),
            TyKind::Obj(_, arguments) if arguments.len() == arity + 1 => {
                Some(Ty::fun(arguments[..arity].to_vec(), arguments[arity]))
            }
            _ => None,
        }
    }

    /// `func`, of the type `actual`, as the function value its invocation at `arity` takes. A
    /// class that implements a function type is invoked through that supertype.
    fn function_value(
        &mut self,
        func: ExprId,
        actual: Ty,
        arity: usize,
        suspend: bool,
    ) -> Lowered<(ExprId, Ty)> {
        if suspend || matches!(actual.non_null().kind(), TyKind::Fun(_)) {
            return Ok((func, actual));
        }
        let Some(function) = self.implemented_function_type(actual, arity) else {
            return Ok((func, actual));
        };
        let function = if actual.is_nullable() {
            Ty::nullable(function)
        } else {
            function
        };
        let converted = self
            .upcast(func, actual, function)
            .ok_or(KlibBodyDeclineReason::ImplicitConversion)?;
        Ok((converted, function))
    }

    pub(super) fn function_invocation(
        &mut self,
        access: &KlibIrMemberAccess,
        arity: usize,
        ty: Ty,
        suspend: bool,
    ) -> Lowered<ExprId> {
        let arguments = arguments(access);
        let Some((Some(function), arguments)) = arguments.split_first() else {
            return Err(mismatch("a function invocation has no function value"));
        };
        if arguments.len() != arity {
            return Err(mismatch(
                "a function invocation passes another number of arguments than its arity",
            ));
        }
        let func = self.expression(*function)?;
        let function_type = self.lowered_type(func);
        let (func, function_type) = self.function_value(func, function_type, arity, suspend)?;
        let TyKind::Fun(signature) = function_type.non_null().kind() else {
            return Err(mismatch(
                "a function invocation's value has no function type",
            ));
        };
        // `Function.invoke` is declared on the non-null function class, so a nullable function
        // value is invoked only under a null proof of this exact read, the same smart cast checked
        // FIR lowering places; without one it declines, as any other bare smart-cast read does.
        let func = if function_type.is_nullable() {
            match self.null_proven_read(*function, func, function_type, function_type.non_null())? {
                Some(proven) => proven,
                None => return unsupported("an invocation of a nullable function value"),
            }
        } else {
            func
        };
        // A context or extension function type's parameters lead with its context parameters and
        // receiver, as the function class's invocation takes them.
        if signature.params.len() != arity || signature.suspend != suspend {
            return Err(mismatch(
                "a function invocation's value has another shape than its function class",
            ));
        }
        // An erased body uses the erasure of the function value's result, or the bound an
        // already expanded inline function's type parameter erased to.
        if signature.ret != ty
            && self.header.erased(signature.ret) != ty
            && !self
                .linker
                .is_subtype(self.header.type_parameters(), signature.ret, ty)
        {
            return Err(mismatch(
                "a function invocation is typed apart from its result",
            ));
        }
        let params = signature.params.to_vec();
        let mut args = Vec::with_capacity(arguments.len());
        for (argument, parameter) in arguments.iter().zip(&params) {
            let argument = argument.ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                "a function invocation that omits an argument",
            ))?;
            args.push(self.declared_operand(argument, *parameter)?);
        }
        let invocation = self.ir.add_expr(IrExpr::InvokeFunction {
            func,
            args,
            params,
            ret: signature.ret,
            owner: None,
        });
        if suspend {
            self.ir.suspend_calls.insert(invocation, signature.ret);
        }
        Ok(if signature.ret == ty {
            invocation
        } else {
            self.ir.set_logical_type(invocation, signature.ret);
            let erased = self.coercion(invocation, ty);
            self.erasure_coercions.insert(erased);
            erased
        })
    }

    /// `super<Q>.f(…)`: the qualifier's own implementation of `f`, called on the receiver without
    /// dispatch, as checked FIR lowers a source `super` call. The KLIB names the member through
    /// the qualifier, so the callee must be a member `Q` declares, and only an implementation this
    /// unit lowers is reached directly: no override of a subclass may replace it.
    pub(super) fn super_call(
        &mut self,
        qualifier: &KlibIrSymbol,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        if let (
            KlibIrSymbolKind::Class,
            KlibIrSignature::FileLocal { .. },
            KlibIrSymbolKind::Function,
            KlibIrSignature::FileLocal { .. },
        ) = (
            qualifier.kind,
            &qualifier.signature,
            access.symbol.kind,
            &access.symbol.signature,
        ) {
            return self.super_call_of_file_private_class(qualifier, access, ty);
        }
        let (KlibIrSymbolKind::Class, KlibIrSignature::Public(qualifier)) =
            (qualifier.kind, &qualifier.signature)
        else {
            return Err(mismatch("a `super` qualifier is not a public class"));
        };
        if access.symbol.kind != KlibIrSymbolKind::Function {
            return unsupported("a `super` call of a member without a public signature");
        }
        let qualifier_declares = |owner: crate::types::TypeName| -> Lowered<()> {
            if owner == classifier_name(qualifier)? {
                Ok(())
            } else {
                Err(mismatch(
                    "a `super` call names a member its qualifier does not declare",
                ))
            }
        };
        // A property's accessor is named through its property, which its qualifier declares.
        let (member, linked) = match &access.symbol.signature {
            KlibIrSignature::Public(callee) => {
                qualifier_declares(member_owner(callee)?)?;
                let linked = self.linker.link_super(self.ir, callee)?;
                (KlibDeclarationSignature::Public(callee.clone()), linked)
            }
            KlibIrSignature::Accessor(accessor) => {
                qualifier_declares(member_owner(accessor.property())?)?;
                let LinkedAccessorCall::Function(linked) =
                    self.linker.link_super_accessor(self.ir, accessor)?
                else {
                    return unsupported(
                        "a `super` call of an accessor this unit does not implement",
                    );
                };
                (
                    KlibDeclarationSignature::Accessor(accessor.clone()),
                    *linked,
                )
            }
            KlibIrSignature::FileLocal { .. } | KlibIrSignature::TypeParameter { .. } => {
                return unsupported("a `super` call of a member without a public signature")
            }
        };
        // A function the unit realizes outside it, as a runtime base's, is the dependency
        // declaration the target runs for the qualifier without dispatch; the target owns its
        // implementation, which the KLIB that names it already proved concrete.
        let function = match (&linked.callee, &member) {
            (Callee::Local { .. }, _) => None,
            (Callee::External { .. }, KlibDeclarationSignature::Public(callee)) => {
                callee.declaration().segments().last().cloned()
            }
            _ => return unsupported("a `super` call of a member this unit does not implement"),
        };
        if linked.receiver.is_none() {
            return Err(mismatch("a `super` call names a member without a receiver"));
        }
        if function.is_none() && !self.linker.declares_implementation(&member)? {
            return Err(mismatch("a `super` call names an abstract member"));
        }
        let direct = DirectCall {
            qualifier: classifier_name(qualifier)?,
            function,
        };
        self.linked_call_with(linked, access, ty, CallDispatch::Direct(direct))
    }

    /// `super<Q>.f(…)` where `Q` is a class private to its file, so `f` is a member the library
    /// serializes under a file-local signature and the unit lowers with the class. The callee is
    /// the unit's own method; it runs without dispatch like any other `super` call.
    fn super_call_of_file_private_class(
        &mut self,
        qualifier: &KlibIrSymbol,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let name = self
            .linker
            .file_private_class_name(&qualifier.signature)
            .ok_or_else(|| mismatch("a `super` qualifier is a class this unit does not lower"))?;
        let linked = self
            .linker
            .link_local_function(self.ir, &access.symbol.signature)?;
        if !matches!(linked.callee, Callee::Local { .. }) || linked.receiver.is_none() {
            return unsupported(
                "a `super` call of a member of a file-private class this unit does not lower",
            );
        }
        let direct = DirectCall {
            qualifier: name,
            function: None,
        };
        self.linked_call_with(linked, access, ty, CallDispatch::Direct(direct))
    }

    /// The call without dispatch of `function`, the method this unit emits for the `qualifier`'s
    /// member, on `receiver`: the dependency member it implements is the `super` call's
    /// declaration. A method that implements none has no such call, which is `None`.
    fn super_callee(
        &self,
        function: crate::ir::FunId,
        qualifier: crate::types::TypeName,
        receiver: ExprId,
    ) -> Lowered<Option<Callee>> {
        let mut implemented = self
            .ir
            .dependency_methods
            .iter()
            .filter(|(_, &method)| method == function)
            .map(|(&declaration, _)| declaration);
        let declaration = match (implemented.next(), implemented.next()) {
            (None, _) => return Ok(None),
            (Some(declaration), None) => declaration,
            (Some(_), Some(_)) => {
                return Err(mismatch(
                    "a `super` call's member implements more than one dependency member",
                ));
            }
        };
        let dispatch_owner = self
            .lowered_type(receiver)
            .kotlin_class_internal()
            .ok_or_else(|| mismatch("a `super` call's receiver is not a class instance"))?;
        let declared = &self.ir.functions[function as usize];
        Ok(Some(Callee::Super {
            qualifier,
            owner: qualifier,
            dispatch_owner,
            enclosing_dispatch: false,
            kind: crate::ir::IrSuperCallKind::Function,
            name: declared.name.clone(),
            params: declared.params.clone(),
            ret: declared.ret,
            interface: false,
            realization: crate::libraries::MemberRealization::Dispatch,
            descriptor: String::new(),
            declaration: Some(crate::fir::ResolvedFunctionOverrideTarget::External(
                declaration,
            )),
            delegated_results: None,
            defaults: Vec::new(),
            source_member: None,
        }))
    }

    /// The call without dispatch of the dependency member `target`, which the unit realizes
    /// outside it, through `direct`'s qualifier on `receiver`: a target runs the implementation
    /// the qualifier has for it, as it does for a source `super` call of the same declaration.
    fn external_super_callee(
        &self,
        target: crate::fir::ExternalCallableId,
        direct: &DirectCall,
        params: &[Ty],
        ret: Ty,
        receiver: ExprId,
    ) -> Lowered<Callee> {
        let name = direct
            .function
            .clone()
            .ok_or_else(|| mismatch("a `super` call of a dependency member names no function"))?;
        let dispatch_owner = self
            .lowered_type(receiver)
            .kotlin_class_internal()
            .ok_or_else(|| mismatch("a `super` call's receiver is not a class instance"))?;
        Ok(Callee::Super {
            qualifier: direct.qualifier,
            owner: direct.qualifier,
            dispatch_owner,
            enclosing_dispatch: false,
            kind: crate::ir::IrSuperCallKind::Function,
            name,
            params: params.to_vec(),
            ret,
            interface: false,
            realization: crate::libraries::MemberRealization::Dispatch,
            descriptor: String::new(),
            declaration: Some(crate::fir::ResolvedFunctionOverrideTarget::External(target)),
            delegated_results: None,
            defaults: Vec::new(),
            source_member: None,
        })
    }

    /// A call of a dependency function, which the unit lowers too.
    fn dependency_call(
        &mut self,
        callee: &KlibPublicIdSignature,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let mut linked = self.linker.link(self.ir, callee)?;
        // An override inherits the defaults of the declaration it overrides: a call leaving one
        // out takes the default entry of the declaration that declares it.
        let leaves_undeclared = arguments(access)
            .into_iter()
            .skip(usize::from(linked.receiver.is_some()))
            .enumerate()
            .any(|(index, argument)| {
                argument.is_none() && linked.parameter_defaults.get(index).copied() != Some(true)
            });
        if leaves_undeclared {
            if let Some(supplier) = self.linker.defaults_supplier(callee)? {
                let supplied = self.linker.link(self.ir, &supplier)?;
                // The override keeps its own parameters and result; the supplier only provides
                // the default entry the omitted arguments go through.
                match (&mut linked.callee, &supplied.callee) {
                    (
                        Callee::External {
                            default_provider, ..
                        },
                        Callee::External { target, .. },
                    ) => {
                        *default_provider = Some(*target);
                        linked.parameter_defaults = supplied.parameter_defaults;
                    }
                    // A supplier the unit declares is a member of a class it materializes. Its
                    // entry fills the defaults and dispatches through its slot, which the
                    // override implements, as kotlinc's `$default` entry of that declaration does.
                    (
                        Callee::Local { .. },
                        &Callee::Local {
                            function: provider, ..
                        },
                    ) => {
                        linked.callee = Callee::local(provider);
                        linked.parameter_defaults = supplied.parameter_defaults;
                    }
                    // A supplier of another library exports no entry of its own: the forwarder
                    // the unit declares for it fills the defaults and dispatches through its
                    // slot, which the local override implements.
                    (Callee::Local { .. }, Callee::External { .. }) => {
                        if let Some(function) = self
                            .linker
                            .default_forwarder(self.ir, &supplier, &supplied)?
                        {
                            linked.callee = Callee::local(function);
                            linked.parameter_defaults = supplied.parameter_defaults;
                        }
                    }
                    _ => {}
                }
            }
        }
        // A call that leaves a bodyless member's argument to its default runs the forwarder that
        // fills it: such a member exports no default-argument entry of its own.
        if arguments(access)
            .iter()
            .skip(usize::from(linked.receiver.is_some()))
            .any(Option::is_none)
        {
            if let Some(function) = self.linker.default_forwarder(self.ir, callee, &linked)? {
                linked.callee = Callee::local(function);
            }
        }
        self.linked_call(linked, access, ty)
    }

    pub(super) fn linked_call(
        &mut self,
        linked: LinkedCallee,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        self.linked_call_with(linked, access, ty, CallDispatch::Virtual)
    }

    /// [`Self::linked_call`], with the dispatch the call site names: a `super` call reaches the
    /// qualifier's implementation itself, never a subclass's override.
    fn linked_call_with(
        &mut self,
        linked: LinkedCallee,
        access: &KlibIrMemberAccess,
        ty: Ty,
        dispatch: CallDispatch,
    ) -> Lowered<ExprId> {
        let declared_parameters = linked.params.clone();
        let declared_formals = linked.type_parameters.clone();
        let declared_result = linked.ret;
        let linked = self.substituted(linked, access, ty)?;
        let operands = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: linked.receiver,
                params: &linked.params,
                ret: linked.ret,
                declared_result,
                context_count: linked.context_count,
                class_type_parameters: &linked.class_type_parameters,
                parameter_defaults: &linked.parameter_defaults,
                vararg: linked.vararg,
                declaration: Some((&declared_parameters, &declared_formals)),
            },
        )?;
        self.linked_call_with_operands(linked, operands, dispatch, Some(access))
    }

    /// Check that a reference's explicit type arguments satisfy the complete declared bounds of
    /// the generic declaration `linked` it forwards to.
    pub(super) fn check_declared_bounds(
        &self,
        linked: &LinkedCallee,
        access: &KlibIrMemberAccess,
    ) -> Lowered<()> {
        let formals = &linked.type_parameters;
        let Some(bounds) = linked.type_parameter_bounds.as_ref().filter(|bounds| {
            bounds.len() == formals.len() && formals.len() == access.type_arguments.len()
        }) else {
            return Err(mismatch(
                "a reference has no complete declaration type application",
            ));
        };
        let bindings = self
            .bind_type_arguments(
                formals,
                access,
                &crate::fx_hash::HashMap::default(),
                &crate::fx_hash::HashMap::default(),
                None,
            )?
            .bindings;
        for (formal, bounds) in formals.iter().zip(bounds) {
            for bound in bounds {
                let expected = crate::types::ty_subst_formals(*bound, formals, &bindings);
                if !self.linker.constructor_bound(
                    self.header.type_parameters(),
                    bindings[formal],
                    expected,
                ) {
                    return Err(mismatch(
                        "a reference's type argument violates its declaration bound",
                    ));
                }
            }
        }
        Ok(())
    }

    /// A call of `linked` with the operands its call site supplies, dispatched as `dispatch`.
    /// `access` is the serialized call whose type arguments an expanded inline callee binds; a
    /// call the lowering synthesizes has none.
    fn linked_call_with_operands(
        &mut self,
        linked: LinkedCallee,
        operands: CallOperands,
        dispatch: CallDispatch,
        access: Option<&KlibIrMemberAccess>,
    ) -> Lowered<ExprId> {
        let mut callee = linked.callee;
        if let Callee::External {
            params,
            ret,
            operator,
            ..
        } = &mut callee
        {
            (*params, *ret) = (operands.params, operands.ret);
            // The `contains` call an `in` or `!in` wrote keeps its serialized operator origin, as
            // checked FIR lowering gives the source's.
            if access.is_some_and(is_membership_call) {
                *operator = Some(crate::ir::IrCallOperator::In);
            }
        }
        let suspend_result = match &callee {
            Callee::External { target, .. } if self.linker.is_suspend_callable(*target) => {
                Some(operands.ret)
            }
            // A suspend function this unit declares keeps its call's source result too: the
            // declaration's own result is not the call's where it names a type parameter. An
            // inline one is expanded in place, so the call is no suspension point of its own.
            Callee::Local { function, .. } | Callee::LocalWithDefaults { function, .. }
                if self.ir.suspend_funs.contains(function)
                    && !self.ir.inline_only_fns.contains(function) =>
            {
                Some(operands.ret)
            }
            _ => None,
        };
        let declared_ret = match callee {
            Callee::Local { function, .. } => Some(self.ir.functions[function as usize].ret),
            _ => None,
        };
        // A linked local function or a published dependency can fill omitted arguments at its
        // default entry. Preserve the omitted parameter indices for the target to realize.
        // A member of a class the target realizes, linked as the static forwarder that takes its
        // receiver first, passes the receiver as the leading argument, ahead of every ordinal.
        let forwards_receiver = matches!(&callee, Callee::Local { function, .. } if self.ir.facts(*function).forwards_receiver);
        if !operands.omitted.is_empty() {
            match &mut callee {
                Callee::Local {
                    function,
                    type_arguments,
                } => {
                    let shift = u32::from(forwards_receiver);
                    callee = Callee::LocalWithDefaults {
                        function: *function,
                        defaults: operands
                            .omitted
                            .iter()
                            .map(|ordinal| ordinal + shift)
                            .collect(),
                        type_arguments: std::mem::take(type_arguments),
                    };
                }
                Callee::External { defaults, .. } => *defaults = operands.omitted,
                _ => unreachable!("only a unit function or a dependency declares defaults"),
            }
        }
        let (mut dispatch_receiver, mut args) = (operands.receiver, operands.args);
        if forwards_receiver {
            if let Some(receiver) = dispatch_receiver.take() {
                args.insert(0, receiver);
            }
        }
        if matches!(
            &callee,
            Callee::Local { function, .. } if self.ir.js_externals.contains_key(function)
        ) {
            if let Some(receiver) = dispatch_receiver.take() {
                args.insert(0, receiver);
            }
        }
        // The dependency declaration keeps what it overrides, also when a `super` call runs it.
        let external = match &callee {
            Callee::External { target, .. } => Some(*target),
            _ => None,
        };
        // A backend calls a method with a dispatch slot through it, so a `super` call of one
        // names the dependency member the method implements, which is called without dispatch.
        if let (CallDispatch::Direct(direct), Some(receiver)) = (&dispatch, dispatch_receiver) {
            match &callee {
                // A method of the unit's own class that implements no dependency member, open or
                // not, has no member to name: its `super` call is the direct call of the method
                // that the unit's own call of it already is.
                Callee::Local { function, .. }
                    if self.ir.overridable_method(*function).is_some() =>
                {
                    if let Some(super_callee) =
                        self.super_callee(*function, direct.qualifier, receiver)?
                    {
                        callee = super_callee;
                    }
                }
                Callee::External {
                    target,
                    params,
                    ret,
                    ..
                } => {
                    callee = self.external_super_callee(*target, direct, params, *ret, receiver)?;
                }
                _ => {}
            }
        }
        let singleton_dispatch = linked.singleton_dispatch;
        let expanded = match &callee {
            Callee::Local {
                function,
                type_arguments,
            }
            | Callee::LocalWithDefaults {
                function,
                type_arguments,
                ..
            } if self.ir.inline_only_fns.contains(function) => {
                Some((*function, type_arguments.clone()))
            }
            _ => None,
        };
        // A member dispatch reaches on an instance of a class this unit materializes, which a
        // subclass may override, is called through the class's dispatch table.
        let overridable = match (&callee, dispatch_receiver) {
            _ if matches!(dispatch, CallDispatch::Direct(_)) => None,
            (Callee::Local { function, .. }, Some(receiver)) => self
                .ir
                .overridable_method(*function)
                .map(|slot| (slot, receiver)),
            // A member call leaving arguments to their defaults is a method call whatever the
            // member's modality, as a source call of one is: its entry decides how it dispatches.
            // An inline member has no entry: the call expands its body, defaults included, and
            // dispatches through no slot, as `overridable_method` decides for a call without any.
            (Callee::LocalWithDefaults { function, .. }, Some(receiver))
                if !self.ir.inline_only_fns.contains(function) =>
            {
                self.ir.method_slot(*function).map(|slot| (slot, receiver))
            }
            _ => None,
        };
        let call = match overridable {
            // A dispatched call leaving arguments to their defaults leaves their places empty: the
            // shared default-argument lowering fills them in the declaration's entry, which then
            // dispatches through the slot, as kotlinc's `$default` entry does.
            Some(((class, index), receiver)) => {
                let (args, type_arguments) = match callee {
                    Callee::LocalWithDefaults {
                        defaults,
                        type_arguments,
                        ..
                    } => {
                        let mut supplied = args.into_iter();
                        let count = supplied.len() + defaults.len();
                        let args = (0..count)
                            .map(|ordinal| {
                                if u32::try_from(ordinal)
                                    .is_ok_and(|ordinal| defaults.contains(&ordinal))
                                {
                                    None
                                } else {
                                    supplied.next()
                                }
                            })
                            .collect();
                        (args, type_arguments)
                    }
                    Callee::Local { type_arguments, .. } => {
                        (args.into_iter().map(Some).collect(), type_arguments)
                    }
                    _ => unreachable!("overridable call must be a local call"),
                };
                self.ir.add_expr(IrExpr::MethodCall {
                    class,
                    index,
                    receiver,
                    args,
                    type_arguments,
                })
            }
            None => self.ir.add_expr(IrExpr::Call {
                callee: Box::new(callee),
                dispatch_receiver,
                args,
            }),
        };
        if let (Some((function, bound)), Some(access)) = (expanded, access) {
            self.record_inline_type_arguments(call, function, access, &bound, dispatch_receiver)?;
        }
        if let Some(result) = suspend_result {
            self.ir.suspend_calls.insert(call, result);
        }
        if let Some(role) = linked.edge.semantic_role {
            self.ir.semantic_call_roles.insert(call, role);
        }
        if let Some(target) = external {
            self.ir
                .record_external_overridden_declarations(target, &linked.edge.overridden);
        }
        if let Some(classifier) = singleton_dispatch {
            self.ir
                .external_singleton_dispatches
                .insert(call, classifier);
        }
        let result = self.local_result(call, declared_ret, operands.ret);
        if operands.approximated {
            self.approximated_calls.insert(result, operands.ret);
        }
        Ok(result)
    }

    /// A call of the local function `local`: the arguments the call passes, with the values the
    /// function captures, read in this frame, among them where its lifted declaration takes them.
    fn local_function_call(
        &mut self,
        local: &super::local_functions::LocalFunction,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        if access.type_arguments.len() != local.formals.len() {
            return Err(mismatch(
                "a local function is called with another number of type arguments than it declares",
            ));
        }
        // Its parameters and result name its own type parameters; the call reads them at the
        // type arguments it serializes.
        let bound = self.bind_type_arguments(
            &local.formals,
            access,
            &crate::fx_hash::HashMap::default(),
            &crate::fx_hash::HashMap::default(),
            None,
        )?;
        let substitute =
            |ty: Ty| crate::types::ty_subst_formals(ty, &local.formals, &bound.bindings);
        let params: Vec<Ty> = local
            .params
            .iter()
            .map(|&param| substitute(param))
            .collect();
        let ret = substitute(local.ret);
        let mut operands = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: None,
                params: &params,
                ret,
                declared_result: local.ret,
                context_count: local.context_count,
                class_type_parameters: &[],
                parameter_defaults: &[],
                vararg: None,
                declaration: None,
            },
        )?;
        let captures = self.local_function_captures(local)?;
        let start = local.capture_start;
        operands.args.splice(start..start, captures);
        let call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: local.fun,
                type_arguments: bound.values,
            }),
            dispatch_receiver: None,
            args: operands.args,
        });
        Ok(self.local_result(call, Some(local.ret), operands.ret))
    }

    /// The value of a `call` of a function of this unit, whose declared result is `declared`, at
    /// the call's result `ret`. The result of a generic local function is its declared type
    /// parameter; the call's value is that result at the call's type arguments. The call itself
    /// keeps the declaration's result, as a source call of a local function does, and the
    /// coercion carries the substituted one. A backend reads that published result rather than
    /// reconstructing it from the callee.
    fn local_result(&mut self, call: ExprId, declared: Option<Ty>, ret: Ty) -> ExprId {
        if let Some(declared) =
            declared.filter(|_| matches!(self.ir.expr(call), IrExpr::Call { .. }))
        {
            self.ir.call_declared_ret.insert(call, declared);
        }
        match declared {
            Some(declared) if declared != ret => {
                // As checked FIR lowering does for a source call, the inner call publishes the
                // declaration's result it evaluates to, and the coercion the use's type.
                self.ir.call_declared_ret.insert(call, declared);
                let coerced = self.coercion(call, ret);
                self.ir.set_logical_type(coerced, ret);
                coerced
            }
            _ => call,
        }
    }
}

impl BodyLowering<'_> {
    fn unintercepted_suspension_call(
        &mut self,
        selected: super::UninterceptedSuspensionCall,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let [Some(type_argument)] = access.type_arguments.as_slice() else {
            return Err(mismatch(
                "an unintercepted suspension call has another type-argument shape",
            ));
        };
        let type_argument = self.semantic(*type_argument)?;
        let mut bindings = crate::fx_hash::HashMap::default();
        bindings.insert(selected.formal, type_argument);
        let parameter =
            crate::types::ty_subst_formals(selected.parameter, &[selected.formal], &bindings);
        let result = crate::types::ty_subst_formals(selected.result, &[selected.formal], &bindings);
        let operands = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: None,
                params: &[parameter],
                ret: result,
                declared_result: selected.result,
                context_count: 0,
                class_type_parameters: &[],
                parameter_defaults: &[],
                vararg: None,
                declaration: None,
            },
        )?;
        let logical_result = operands.ret;
        let [block] = operands.args.as_slice() else {
            return Err(mismatch(
                "an unintercepted suspension call has another operand shape",
            ));
        };
        let IrExpr::Lambda { impl_fn, .. } = self.ir.exprs[*block as usize] else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "an unintercepted suspension block that is not a KLIB closure",
            ));
        };
        let body = self
            .ir
            .functions
            .get(impl_fn as usize)
            .and_then(|function| function.body);
        let Some(body) = body else {
            return Err(KlibBodyDeclineReason::NoBody);
        };
        let template = self.unintercepted_block_template(impl_fn, body)?;
        if let IrExpr::Lambda { inline_body, .. } = &mut self.ir.exprs[*block as usize] {
            *inline_body = Some(template);
        }
        let invocation = self.ir.invoke_with_current_continuation(*block).ok_or(
            KlibBodyDeclineReason::UnsupportedOperation(
                "an unintercepted suspension block with another invocation shape",
            ),
        )?;
        self.ir
            .mark_unintercepted_suspension(invocation, logical_result, None);
        Ok(invocation)
    }

    /// The inline template of an unintercepted suspension block: a copy of the closure's body whose
    /// own `return`s leave the block, as the template of a source block's are prepared. Left as
    /// returns they would leave whatever inline expansion the block is spliced into, ending
    /// `suspendCancellableCoroutine`'s caller at the block instead of continuing with its result.
    fn unintercepted_block_template(
        &mut self,
        implementation: u32,
        body: ExprId,
    ) -> Lowered<ExprId> {
        let result = self.ir.functions[implementation as usize].ret;
        let (template, copies) = crate::ir::clone_expression_dag(self.ir, body);
        // The closure numbers its own values: its parameters, then its locals.
        let mut next_temporary = copies
            .values()
            .flat_map(|copy| crate::inline_expansion::value_indices(self.ir.expr(*copy)))
            .map(|index| index.saturating_add(1))
            .chain(Some(
                u32::try_from(self.ir.functions[implementation as usize].params.len())
                    .expect("a closure's parameters fit u32"),
            ))
            .max()
            .unwrap_or_default();
        crate::inline_expansion::prepare_inline_template(
            self.ir,
            template,
            result,
            true,
            &mut next_temporary,
        )
        .ok_or(KlibBodyDeclineReason::UnsupportedOperation(
            "an unintercepted suspension block whose returns cannot leave it",
        ))
    }

    /// A call of Native's `getContinuation<T>()` or `returnIfSuspended<T>(argument)`, which
    /// kotlinc's inliner leaves where `suspendCoroutineUninterceptedOrReturn` was expanded. The
    /// first is the body's own continuation; the second makes its operand the suspension point
    /// the primitive is, as a source call of the primitive marks its block's invocation.
    fn continuation_intrinsic_call(
        &mut self,
        selected: super::super::continuation_intrinsics::ContinuationIntrinsicCall,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        use super::super::continuation_intrinsics::ContinuationIntrinsic;
        let [Some(type_argument)] = access.type_arguments.as_slice() else {
            return Err(mismatch(
                "a continuation intrinsic call has another type-argument shape",
            ));
        };
        let type_argument = self.semantic(*type_argument)?;
        let mut bindings = crate::fx_hash::HashMap::default();
        bindings.insert(selected.formal, type_argument);
        let substitute = |ty: Ty| crate::types::ty_subst_formals(ty, &[selected.formal], &bindings);
        let params = selected
            .params
            .iter()
            .map(|&ty| substitute(ty))
            .collect::<Vec<_>>();
        let result = substitute(selected.result);
        let operands = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: None,
                params: &params,
                ret: result,
                declared_result: selected.result,
                context_count: 0,
                class_type_parameters: &[],
                parameter_defaults: &[],
                vararg: None,
                declaration: None,
            },
        )?;
        match (selected.operation, operands.args.as_slice()) {
            (ContinuationIntrinsic::Current, []) => {
                let continuation = self.ir.add_expr(IrExpr::CurrentContinuation);
                Ok(self.typed(continuation, operands.ret))
            }
            (ContinuationIntrinsic::ReturnIfSuspended, &[outcome]) => {
                self.ir
                    .mark_unintercepted_suspension(outcome, operands.ret, None);
                Ok(outcome)
            }
            _ => Err(mismatch(
                "a continuation intrinsic call has another operand shape",
            )),
        }
    }

    /// A call of `enumValueOf<T>(name)` or `enumValues<T>()`: the common
    /// operation on the enum the type argument names, which inline specialization binds when the
    /// argument is a reified parameter of the body.
    fn enum_reflection_call(
        &mut self,
        selected: super::super::enum_reflection::EnumReflectionCall,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        use super::super::enum_reflection::EnumReflection;
        let [Some(type_argument)] = access.type_arguments.as_slice() else {
            return Err(mismatch(
                "an enum reflection call has another type-argument shape",
            ));
        };
        let classifier = self.semantic(*type_argument)?;
        let mut bindings = crate::fx_hash::HashMap::default();
        bindings.insert(selected.formal, classifier);
        let substitute = |ty: Ty| crate::types::ty_subst_formals(ty, &[selected.formal], &bindings);
        let params = selected
            .params
            .iter()
            .map(|&ty| substitute(ty))
            .collect::<Vec<_>>();
        let result = substitute(selected.result);
        let operands = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: None,
                params: &params,
                ret: result,
                declared_result: selected.result,
                context_count: 0,
                class_type_parameters: &[],
                parameter_defaults: &[],
                vararg: None,
                declaration: None,
            },
        )?;
        let operation = match selected.operation {
            EnumReflection::ValueOf => IrIntrinsic::EnumValueOf {
                classifier,
                inline_dependency: None,
            },
            EnumReflection::Values => IrIntrinsic::EnumValues {
                classifier,
                inline_dependency: None,
            },
        };
        let call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation,
                ret: operands.ret,
            }),
            dispatch_receiver: None,
            args: operands.args,
        });
        Ok(self.typed(call, operands.ret))
    }

    /// `interceptedIntrinsic<T>(cont)`, expanded as kotlinc's `BuiltInsLowering` expands it:
    /// `cont` evaluated once, then `if (cont is CoroutineImpl) (cont as CoroutineImpl).intercepted()
    /// else cont`, the member call linked as any call of it a body makes.
    fn intercepted_continuation_call(
        &mut self,
        expansion: super::super::intercepted_continuation::InterceptedContinuationExpansion,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let selected = expansion.call;
        let [Some(type_argument)] = access.type_arguments.as_slice() else {
            return Err(mismatch(
                "a continuation interception has another type-argument shape",
            ));
        };
        let type_argument = self.semantic(*type_argument)?;
        let mut bindings = crate::fx_hash::HashMap::default();
        bindings.insert(selected.formal, type_argument);
        let substitute = |ty: Ty| crate::types::ty_subst_formals(ty, &[selected.formal], &bindings);
        let params = selected
            .params
            .iter()
            .map(|&ty| substitute(ty))
            .collect::<Vec<_>>();
        let operands = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: None,
                params: &params,
                ret: substitute(selected.result),
                declared_result: selected.result,
                context_count: 0,
                class_type_parameters: &[],
                parameter_defaults: &[],
                vararg: None,
                declaration: None,
            },
        )?;
        let (&[continuation], &[continuation_type]) =
            (operands.args.as_slice(), operands.params.as_slice())
        else {
            return Err(mismatch(
                "a continuation interception has another operand shape",
            ));
        };
        let linked = self.linker.link(self.ir, &expansion.member)?;
        if linked.receiver.is_none()
            || linked.context_count != 0
            || !linked.params.is_empty()
            || !linked.type_parameters.is_empty()
            || !linked.class_type_parameters.is_empty()
        {
            return Err(mismatch("the intercepting member has another call shape"));
        }
        let coroutine = Ty::obj_name(super::super::intercepted_continuation::coroutine_class());
        let slot = self.locals.anonymous_slot();
        let declaration = self.ir.add_expr(IrExpr::Variable {
            index: slot,
            ty: continuation_type,
            init: Some(continuation),
            named: false,
        });
        let read = self.ir.add_expr(IrExpr::GetValue(slot));
        let matches = self.ir.instance_check(false, read, coroutine);
        let read = self.ir.add_expr(IrExpr::GetValue(slot));
        let receiver = self.ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::CastNonNull,
            read,
            coroutine,
        ));
        let receiver = self.typed(receiver, coroutine);
        let intercepted_type = linked.ret;
        let intercepted = self.linked_call_with_operands(
            linked,
            CallOperands {
                receiver: Some(receiver),
                args: Vec::new(),
                omitted: Vec::new(),
                receiver_type: Some(coroutine),
                params: Vec::new(),
                ret: intercepted_type,
                approximated: false,
            },
            CallDispatch::Virtual,
            None,
        )?;
        let intercepted = self.coercion(intercepted, operands.ret);
        let unchanged = self.ir.add_expr(IrExpr::GetValue(slot));
        let unchanged = self.typed(unchanged, operands.ret);
        let result = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(matches), intercepted), (None, unchanged)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        let result = self.typed(result, operands.ret);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![declaration],
            value: Some(result),
        });
        Ok(self.typed(block, operands.ret))
    }

    /// A call of a dependency property's accessor, lowered as checked FIR lowers a source access
    /// of the property: a read through its getter, a write through its setter.
    pub(super) fn accessor_call(
        &mut self,
        accessor: &KlibAccessorIdSignature,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let signature = crate::libraries::KlibDeclarationSignature::Accessor(accessor.clone());
        if let Some((classifier, member)) = self.linker.implicit_enum_member(self.ir, &signature)? {
            return self.implicit_enum_member(classifier, member, access, ty);
        }
        if self.linker.lateinit_initialization(&signature)? {
            return self.lateinit_initialization(access, ty);
        }
        if access.type_arguments.is_empty() {
            if let Some(primitive) = self.linker.common_primitive(&signature)? {
                return self.primitive_call(primitive, access, ty);
            }
        }
        if access.type_arguments.is_empty() && self.linker.coroutine_context(&signature)? {
            // The same checked read a source `coroutineContext` lowers to, which the coroutine
            // preparation realizes on the continuation of the body it is lowered into.
            let read = self.ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Intrinsic {
                    operation: IrIntrinsic::CoroutineContext,
                    ret: ty,
                }),
                dispatch_receiver: None,
                args: Vec::new(),
            });
            return Ok(self.typed(read, ty));
        }
        let mut linked = match self.linker.link_accessor(self.ir, accessor)? {
            LinkedAccessorCall::Property(linked) => linked,
            // An accessor the unit emits is called as any function of the unit is, binding its
            // own type parameters at the access's type arguments.
            LinkedAccessorCall::Function(linked) => return self.linked_call(*linked, access, ty),
            LinkedAccessorCall::Program {
                property,
                write,
                owner,
                ty: value,
            } => return self.program_property_access(property, write, owner, value, access, ty),
        };
        if linked.type_parameters.len() != access.type_arguments.len() {
            return Err(mismatch(
                "a property access has another number of type arguments than its selected accessor",
            ));
        }
        if !linked.reified_type_parameters.is_empty() {
            return unsupported("a reified generic property accessor");
        }
        if linked.type_parameter_bounds.len() != linked.type_parameters.len() {
            return Err(mismatch(
                "the selected accessor's bounds do not match its formal identities",
            ));
        }
        let target = if linked.type_parameters.is_empty() {
            None
        } else {
            Some(linked.callable.ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "a generic accessor has no exact external callable identity".to_owned(),
                )
            })?)
        };
        // An accessor captures a projected receiver as a function does (`KSerializer<out Any>`
        // handed to `val <T : Any> KSerializer<T>.nullable`), and binds the rest as serialized.
        let captured = self.captured_type_arguments(CaptureShape::of_accessor(&linked), access)?;
        let TypeArgumentBindings {
            values: _,
            bindings,
            substitutions,
        } = self.bind_type_arguments(
            &linked.type_parameters,
            access,
            &captured,
            &crate::fx_hash::HashMap::default(),
            target,
        )?;
        let declared_result = linked.ret;
        if !linked.type_parameters.is_empty() {
            // The accessor's own formals are bound here; a declaring-class formal stays as written
            // until the dispatch receiver applies it.
            let formals = &linked.type_parameters;
            let own = |ty| crate::types::ty_subst_formals(ty, formals, &bindings);
            for parameter in &mut linked.params {
                *parameter = own(*parameter);
            }
            linked.ret = own(linked.ret);
            linked.receiver = linked.receiver.map(own);
        }
        let CallOperands {
            receiver,
            args: arguments,
            receiver_type: source_receiver,
            params: parameters,
            ret: result,
            omitted: _,
            approximated: _,
        } = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: linked.receiver,
                params: &linked.params,
                ret: linked.ret,
                declared_result,
                context_count: linked.context_count,
                class_type_parameters: &linked.class_type_parameters,
                // An accessor declares no default a call may leave to.
                parameter_defaults: &[],
                vararg: None,
                declaration: None,
            },
        )?;
        // Accessor bounds may mention both accessor formals and declaring-class formals. The
        // former are known from the serialized accessor type arguments; the latter are only
        // known after the dispatch receiver has been applied to its declaring class.
        let mut bound_bindings = bindings;
        if !linked.class_type_parameters.is_empty() {
            let receiver_type = source_receiver.ok_or_else(|| {
                mismatch("a generic member accessor has no applied dispatch receiver")
            })?;
            if receiver_type.type_args().len() != linked.class_type_parameters.len() {
                return Err(mismatch(
                    "an accessor receiver applies another number of declaring-class type arguments",
                ));
            }
            bound_bindings.extend(
                linked
                    .class_type_parameters
                    .iter()
                    .map(crate::types::TyParamName::from)
                    .zip(receiver_type.type_args().iter().copied()),
            );
        }
        for (formal, bounds) in linked
            .type_parameters
            .iter()
            .zip(&linked.type_parameter_bounds)
        {
            let value = bound_bindings[formal];
            for bound in bounds {
                let bound = crate::types::ty_subst_formals(
                    *bound,
                    &linked.type_parameters,
                    &bound_bindings,
                );
                if !self
                    .linker
                    .is_subtype(self.header.type_parameters(), value, bound)
                {
                    return Err(KlibBodyDeclineReason::ImplicitConversion);
                }
            }
        }
        let LinkedAccessor {
            property: target,
            write,
            ..
        } = linked;
        let dispatch = IrPropertyDispatch::Ordinary;
        Ok(self.ir.add_expr(IrExpr::Checked(Box::new(if write {
            IrCheckedOperation::ExternalPropertyWrite {
                target,
                dispatch,
                receiver,
                arguments,
                parameters,
                result,
                substitutions,
                source_receiver,
            }
        } else {
            IrCheckedOperation::ExternalPropertyRead {
                target,
                dispatch,
                receiver,
                arguments,
                parameters,
                result,
                substitutions,
                source_receiver,
            }
        }))))
    }

    /// An access of the property `property` of `owner`, a class the module being compiled
    /// redeclares, typed `value`: a read, or a write when `write`, through the dispatch receiver
    /// the library's accessor call passes, as another file of the module accesses the property.
    fn program_property_access(
        &mut self,
        property: crate::fir::PropertyId,
        write: bool,
        owner: crate::types::TypeName,
        value: Ty,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let written = [value];
        let ret = if write { Ty::Unit } else { value };
        let CallOperands { receiver, args, .. } = self.call_operands(
            access,
            ty,
            CalleeShape {
                receiver: Some(Ty::obj_name(owner)),
                params: if write { &written } else { &[] },
                ret,
                declared_result: ret,
                context_count: 0,
                class_type_parameters: &[],
                parameter_defaults: &[],
                vararg: None,
                declaration: None,
            },
        )?;
        let operation = match (write, args.as_slice()) {
            (false, []) => IrCheckedOperation::PropertyRead {
                target: property,
                dispatch_receiver: receiver,
                extension_receiver: None,
                context_arguments: Vec::new(),
                substitutions: Vec::new(),
            },
            (true, [value]) => IrCheckedOperation::PropertyWrite {
                target: property,
                dispatch_receiver: receiver,
                extension_receiver: None,
                context_arguments: Vec::new(),
                value: *value,
                substitutions: Vec::new(),
            },
            _ => {
                return Err(mismatch(
                    "a property access passes another number of arguments",
                ))
            }
        };
        let expression = self.ir.add_expr(IrExpr::Checked(Box::new(operation)));
        self.ir.dispatch_classes.insert(expression, owner);
        Ok(self.typed(expression, if write { Ty::Unit } else { value }))
    }

    /// A call's dispatch receiver and arguments, each read at the callee's declared type, after
    /// checking that the call has the callee's result type and passes every parameter. A member
    /// of a generic class is read at its class's type arguments, which the dispatch receiver's type
    /// applies to the class through its hierarchy, as a source call of the member is checked.
    fn call_operands(
        &mut self,
        access: &KlibIrMemberAccess,
        ty: Ty,
        callee: CalleeShape<'_>,
    ) -> Lowered<CallOperands> {
        if callee.context_count != 0 && matches!(access.arguments, KlibIrArguments::Split { .. }) {
            return unsupported("a context argument in the pre-2.4 argument layout");
        }
        let arguments = arguments(access);
        if arguments.len() != callee.params.len() + usize::from(callee.receiver.is_some()) {
            return Err(mismatch(
                "a call passes another number of arguments than its callee declares",
            ));
        }
        let mut arguments = arguments.into_iter();
        let mut bindings = crate::fx_hash::HashMap::default();
        let mut erased_receiver = false;
        let mut serialized_captures = None;
        let mut applied_owner = None;
        let (receiver, receiver_type) = match callee.receiver {
            None => (None, None),
            Some(declared) => {
                let argument = arguments.next().flatten().ok_or(
                    KlibBodyDeclineReason::UnsupportedOperation(
                        "a call that omits its dispatch receiver",
                    ),
                )?;
                if callee.class_type_parameters.is_empty() {
                    (Some(self.operand(argument, declared)?), Some(declared))
                } else {
                    let (lowered, erased) = self.generic_receiver(argument, declared)?;
                    erased_receiver = erased;
                    let applied = self.class_arguments(lowered, declared)?;
                    applied_owner = applied.kotlin_class_internal();
                    let reduction = self.star_reduction(applied, callee.class_type_parameters);
                    serialized_captures = reduction.serialized;
                    bindings.extend(
                        callee
                            .class_type_parameters
                            .iter()
                            .cloned()
                            .zip(reduction.captured),
                    );
                    (Some(lowered), Some(applied))
                }
            }
        };
        // The shape is already at the call's type arguments, which may name the caller's own type
        // parameters; only the class's type parameters are the receiver's to bind.
        let substitute = |declared: Ty| {
            crate::types::ty_subst_formals(declared, callee.class_type_parameters, &bindings)
        };
        // A result read through a projected receiver argument (`Array<out T>.get`) is that
        // projection's read type, as a source call's result is; a nullable result reads its
        // projection the same way (`MutableMap<in K, in V>.put` answers `Any?`).
        let read_result = |result: Ty| match result.kind() {
            crate::types::TyKind::Nullable(inner) => Ty::nullable(inner.projection_read_ty()),
            _ => result.projection_read_ty(),
        };
        let ret = read_result(substitute(callee.ret));
        let erased_receiver_formals = if erased_receiver {
            callee.class_type_parameters
        } else {
            &[]
        };
        // The formals a star receiver argument captured: kotlinc writes the call's result with each
        // approximated, which a serialized call records.
        let mut captures = bindings.clone();
        let mut captured_any = false;
        if let Some(owner) = applied_owner {
            for (slot, formal) in callee.class_type_parameters.iter().enumerate() {
                let Some(star) = bindings.get(formal).copied() else {
                    continue;
                };
                let crate::types::TyKind::StarProjection(bound) = star.kind() else {
                    continue;
                };
                let Ok(argument) = u32::try_from(slot) else {
                    continue;
                };
                captures.insert(
                    formal.clone(),
                    Ty::captured_argument(
                        crate::types::CaptureId(argument),
                        star,
                        bound,
                        crate::types::CaptureOrigin {
                            classifier: owner,
                            argument,
                        },
                    ),
                );
                captured_any = true;
            }
        }
        let captured_result = captured_any
            .then(|| {
                crate::types::ty_subst_formals(callee.ret, callee.class_type_parameters, &captures)
                    .approximate_serialized_call_captures(&|owner, index| {
                        self.linker.classifier_parameter_variance(owner, index)
                    })
            })
            .flatten();
        // The producer serializes a star of several bounds at their approximation, so the
        // serialized type is checked against the type read at that approximation; the call itself
        // keeps the precise type it was read at.
        let approximated = serialized_captures.is_some();
        let expected = match serialized_captures {
            Some(captured) => {
                let through = callee
                    .class_type_parameters
                    .iter()
                    .cloned()
                    .zip(captured)
                    .collect();
                read_result(crate::types::ty_subst_formals(
                    callee.ret,
                    callee.class_type_parameters,
                    &through,
                ))
            }
            None => ret,
        };
        let checked = super::call_result_types::checked_call_result(
            callee.declared_result,
            erased_receiver_formals,
            expected,
            captured_result,
            ty,
            |left, right| self.linker.same_type(left, right),
            &|owner, index| self.linker.classifier_parameter_variance(owner, index),
        )?;
        let ret = if approximated { ret } else { checked };
        let params = callee
            .params
            .iter()
            .map(|&param| substitute(param))
            .collect::<Vec<_>>();
        let mut args = Vec::with_capacity(params.len());
        let mut omitted = Vec::new();
        for (index, (argument, (&declared, &parameter))) in
            arguments.zip(callee.params.iter().zip(&params)).enumerate()
        {
            match argument {
                Some(argument) => {
                    let accepted = super::super::constructor_calls::argument_expectation(
                        declared, parameter, &bindings,
                    );
                    let site = callee.declaration.and_then(|(parameters, formals)| {
                        Some(super::CaptureSite {
                            declared: *parameters.get(index)?,
                            parameters,
                            formals,
                        })
                    });
                    args.push(self.operand_capturing(argument, accepted, site)?);
                }
                // A serialized call leaves out exactly the arguments the callee's defaults supply.
                None if callee.parameter_defaults.get(index).copied() == Some(true) => {
                    omitted.push(u32::try_from(index).expect("a parameter list fits u32"));
                }
                // A vararg left out without a default is an empty pack, as checked FIR lowers a
                // source call that passes no element.
                None if callee.vararg == Some(index) => {
                    args.push(self.ir.add_expr(IrExpr::Vararg {
                        array_type: parameter,
                        elements: Vec::new(),
                        spreads: Vec::new(),
                        spreads_read_when_filled: Default::default(),
                    }));
                }
                None => {
                    return unsupported("a call that leaves a parameter to its default");
                }
            }
        }
        Ok(CallOperands {
            receiver,
            args,
            omitted,
            receiver_type,
            params,
            ret,
            approximated,
        })
    }

    /// The arguments a call through `applied` binds its class's formals to: a star reads as the
    /// star of its declared bound, specialized by the whole application, through the one operation
    /// source calls use.
    pub(super) fn star_captures(&self, applied: Ty, formals: &[String]) -> Vec<Ty> {
        self.star_reduction(applied, formals).captured
    }

    /// The arguments of a call on a star-projected receiver. A slot of several upper bounds
    /// captures their intersection, which the producer serializes as the bound below all the
    /// others and as `Any` when there is none (`T : Throwable, T : Comparable<T>`). The call
    /// itself is read at that bound, or at the first bound when there is none, so the one
    /// reduction yields both: what the call binds, and what the producer serializes for it. The
    /// bounds are compared as the declaring class sees them, over its own formals.
    pub(super) fn star_reduction(&self, applied: Ty, formals: &[String]) -> StarReduction {
        let Some(owner) = applied.kotlin_class_internal() else {
            return StarReduction {
                captured: applied.type_args().to_vec(),
                serialized: None,
            };
        };
        let declared = (0..formals.len())
            .map(|slot| self.linker.classifier_parameter_bounds(owner, slot))
            .collect::<Vec<_>>();
        let mut scope = crate::metadata::klib_ir::semantic_types::KlibTypeParameters::default();
        for (formal, bounds) in formals.iter().zip(&declared) {
            let first = bounds
                .first()
                .copied()
                .unwrap_or_else(|| Ty::obj("kotlin/Any"));
            scope.record_bounds(Ty::ty_param(formal, first), bounds.clone());
        }
        let mut read = Vec::with_capacity(declared.len());
        let mut serialized = Vec::with_capacity(declared.len());
        let mut intersected = false;
        for bounds in declared {
            if bounds.len() < 2 {
                serialized.push(bounds.clone());
                read.push(bounds);
                continue;
            }
            intersected = true;
            let below_all = bounds.iter().copied().find(|&bound| {
                bounds
                    .iter()
                    .all(|&other| self.linker.is_subtype(&scope, bound, other))
            });
            serialized.push(vec![below_all.unwrap_or_else(|| Ty::obj("kotlin/Any"))]);
            read.push(below_all.map_or(bounds, |below_all| vec![below_all]));
        }
        let arguments = |bounds| {
            crate::libraries::application_arguments_with_star_bounds(
                &crate::types::TypeParameters::invariant(formals.to_vec(), bounds),
                applied.type_args(),
            )
        };
        StarReduction {
            captured: arguments(read),
            serialized: intersected.then(|| arguments(serialized)),
        }
    }

    /// Read a generic member's receiver and apply its authenticated coercion. An erased atomic
    /// read carries only the receiver's class, so its formals are captured from stars.
    fn generic_receiver(
        &mut self,
        argument: KlibIrExprId,
        declared: Ty,
    ) -> Lowered<(ExprId, bool)> {
        let lowered = self.expression(argument)?;
        let actual = self.lowered_type(lowered);
        if !actual.is_nullable() {
            return Ok((lowered, false));
        }
        if let Some(proven) = self.null_proven_read(argument, lowered, actual, actual.non_null())? {
            return Ok((proven, false));
        }
        let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        if actual == any_nullable {
            if let Some(owner) = declared.kotlin_class_internal() {
                let stars = vec![Ty::star_projection(any_nullable); declared.type_args().len()];
                let projected = Ty::obj_args_name(owner, &stars);
                if let Some(read) = self.atomic_reference_read(lowered, actual, projected) {
                    return Ok((read, true));
                }
            }
        }
        Ok((lowered, false))
    }

    /// The generic class `declared` names, applied to the type arguments the dispatch receiver
    /// `lowered` applies to it through its hierarchy.
    fn class_arguments(&self, lowered: ExprId, declared: Ty) -> Lowered<Ty> {
        self.dispatch_class_application(self.lowered_type(lowered), declared)
    }

    /// The class `declared` names, applied to the type arguments the dispatch receiver
    /// `actual` applies to it through its hierarchy.
    pub(super) fn dispatch_class_application(&self, actual: Ty, declared: Ty) -> Lowered<Ty> {
        let owner = declared
            .kotlin_class_internal()
            .ok_or_else(|| mismatch("a generic member's receiver is not a class"))?;
        if actual.is_nullable() {
            return Err(KlibBodyDeclineReason::ImplicitConversion);
        }
        let applied = self
            .applied_supertype(actual, owner)
            .ok_or(KlibBodyDeclineReason::ImplicitConversion)?;
        if applied.type_args().len() != declared.type_args().len() {
            return Err(mismatch(
                "a generic member's receiver applies another number of type arguments",
            ));
        }
        Ok(applied)
    }

    /// The type arguments `call` of the inline function `function` binds, under the selected
    /// semantic identities of the function's type parameters, which its body's types name, for the
    /// expansion to specialize that body with.
    fn record_inline_type_arguments(
        &mut self,
        call: ExprId,
        function: crate::ir::FunId,
        access: &KlibIrMemberAccess,
        bound_values: &[Ty],
        receiver: Option<ExprId>,
    ) -> Lowered<()> {
        let class_arguments = self.inline_class_type_arguments(function, receiver)?;
        let Some(signature) = self.ir.signatures.get(&function) else {
            if !class_arguments.is_empty() {
                self.ir
                    .inline_call_type_arguments
                    .insert(call, class_arguments);
            }
            return Ok(());
        };
        if signature.type_params.len() != access.type_arguments.len() {
            return Err(mismatch(
                "a call passes another number of type arguments than its inline callee declares",
            ));
        }
        let formals = signature
            .type_params
            .iter()
            .map(|formal| (formal.semantic_name.clone(), formal.reified))
            .collect::<Vec<_>>();
        let mut bound = Vec::with_capacity(formals.len() + class_arguments.len());
        let mut reified = Vec::new();
        for (ordinal, ((name, is_reified), argument)) in
            formals.into_iter().zip(&access.type_arguments).enumerate()
        {
            // An argument the call leaves unset is the one its serialized result type bound when
            // the callee was linked.
            let value = match argument {
                Some(argument) => self.semantic(*argument)?,
                None => *bound_values.get(ordinal).ok_or(
                    KlibBodyDeclineReason::UnsupportedOperation(
                        "a call that leaves a type argument unset",
                    ),
                )?,
            };
            if is_reified {
                reified.push((name.clone(), value));
            }
            bound.push((name, value));
        }
        if !reified.is_empty() {
            self.ir.reified_call_subst.insert(call, reified);
        }
        bound.extend(class_arguments);
        self.ir.inline_call_type_arguments.insert(call, bound);
        Ok(())
    }

    /// The type arguments the receiver of an inline member call applies to the formals of the
    /// member's class, under the identities the expanded body's types name them by. A member of
    /// a generic class called through an outer instance, as an inner class does, is bound to the
    /// receiver's own application, not to the formals the call site's scope declares.
    fn inline_class_type_arguments(
        &self,
        function: crate::ir::FunId,
        receiver: Option<ExprId>,
    ) -> Lowered<Vec<(String, Ty)>> {
        let (Some(owner), Some(receiver)) = (
            self.ir.functions[function as usize].dispatch_receiver,
            receiver,
        ) else {
            return Ok(Vec::new());
        };
        let Some(class) = self
            .ir
            .classes
            .iter()
            .find(|class| class.fq_name_id() == owner)
            .filter(|class| !class.type_params.is_empty())
        else {
            return Ok(Vec::new());
        };
        let actual = self.lowered_type(receiver);
        if actual.is_nullable() {
            return Err(KlibBodyDeclineReason::ImplicitConversion);
        }
        let applied = self
            .applied_supertype(actual, owner)
            .ok_or(KlibBodyDeclineReason::ImplicitConversion)?;
        if applied.type_args().len() != class.type_params.len() {
            return Err(mismatch(
                "an inline member's receiver applies another number of type arguments",
            ));
        }
        Ok(class
            .type_params
            .iter()
            .zip(applied.type_args())
            .filter(|(formal, argument)| {
                !matches!(argument.kind(), TyKind::TyParam(name, _) if name.as_str() == formal.as_str())
            })
            .map(|(formal, argument)| (formal.clone(), *argument))
            .collect())
    }

    /// Binds each type argument the access leaves unset that no result names to its formal's
    /// bound: the implicit `Any?`, or the one declared bound that names no type parameter.
    /// kotlinc-native leaves such an argument unspecified, so the callee's parameters stay the
    /// formal's erasure. A formal with several bounds, or one that names a type parameter, has no
    /// single erasure to bind.
    fn bind_unnamed_formals_to_their_bounds(
        &self,
        linked: &LinkedCallee,
        access: &KlibIrMemberAccess,
        unset: &mut crate::fx_hash::HashMap<crate::types::TyParamName, Ty>,
    ) -> Lowered<()> {
        for (ordinal, (formal, argument)) in linked
            .type_parameters
            .iter()
            .zip(&access.type_arguments)
            .enumerate()
        {
            if argument.is_some() || unset.contains_key(formal) {
                continue;
            }
            let bounds = linked
                .type_parameter_bounds
                .as_ref()
                .filter(|bounds| bounds.len() == linked.type_parameters.len())
                .map(|bounds| bounds[ordinal].as_slice())
                .ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                    "an access that leaves a type argument unset",
                ))?;
            let erasure = super::super::type_evidence::unnamed_formal_erasure(bounds).ok_or(
                KlibBodyDeclineReason::UnsupportedOperation(
                    "an access that leaves a type argument unset",
                ),
            )?;
            unset.insert(*formal, erasure);
        }
        Ok(())
    }

    /// `linked` at the call's type arguments: each of the callee's type parameters bound to the
    /// argument the call serializes for it, as checked FIR lowering records a source call of the
    /// generic declaration, with the same substituted parameters, result and substitutions.
    fn substituted(
        &self,
        mut linked: LinkedCallee,
        access: &KlibIrMemberAccess,
        result: Ty,
    ) -> Lowered<LinkedCallee> {
        if linked.type_parameters.is_empty() && !access.type_arguments.is_empty() {
            // A linker that does not model the callee's type parameters links no generic call.
            return unsupported("a call of a generic declaration");
        }
        if access.type_arguments.len() != linked.type_parameters.len() {
            return Err(mismatch(
                "a call passes another number of type arguments than its callee declares",
            ));
        }
        if linked.type_parameters.is_empty() {
            return Ok(linked);
        }
        let captured = self.captured_type_arguments(CaptureShape::of_callee(&linked), access)?;
        let mut unset = crate::fx_hash::HashMap::default();
        if access.type_arguments.iter().any(Option::is_none) {
            // The serialized result type binds a formal it names; a result that leaves a formal
            // free (the declared result itself) or has another shape binds none, and the
            // operands' own types bind it, as kotlinc infers an argument it is not given.
            if !super::super::type_evidence::bind_formals_from_result(
                linked.ret,
                result,
                &linked.type_parameters,
                &mut unset,
            ) {
                unset.clear();
            }
            unset.retain(|_, value| {
                !super::super::type_evidence::names_a_formal(*value, &linked.type_parameters)
            });
            let mut operands = Vec::with_capacity(linked.params.len());
            for argument in arguments(access)
                .into_iter()
                .skip(usize::from(linked.receiver.is_some()))
            {
                operands.push(
                    match argument.and_then(|argument| self.arena.expr(argument).ty) {
                        Some(serialized) => Some(self.semantic(serialized)?),
                        None => None,
                    },
                );
            }
            super::super::type_evidence::bind_formals_from_operands(
                &linked.params,
                &operands,
                &linked.type_parameters,
                &mut unset,
            );
            let unbound = linked
                .type_parameters
                .iter()
                .zip(&access.type_arguments)
                .any(|(parameter, argument)| argument.is_none() && !unset.contains_key(parameter));
            if unbound {
                return unsupported("an access that leaves a type argument unset");
            }
        }
        self.bind_unnamed_formals_to_their_bounds(&linked, access, &mut unset)?;
        // A captured projection is serialized approximated to its bound; the call binds the
        // projection itself, as checked FIR lowering records a source call that captures it. A
        // serialized argument that is not that bound is another call than the one captured.
        for (parameter, argument) in linked.type_parameters.iter().zip(&access.type_arguments) {
            let (Some(projection), Some(argument)) = (captured.get(parameter), argument) else {
                continue;
            };
            let value = self.semantic(*argument)?;
            if projection.projection_read_ty() != value {
                return Err(mismatch(
                    "a captured projection disagrees with the call's serialized type argument",
                ));
            }
        }
        if let Callee::Local { type_arguments, .. } = &mut linked.callee {
            // A call of a function the unit declares binds its type parameters as checked FIR
            // lowers a source call of a module generic function: the arguments are read at the
            // substituted parameters and the declared result is coerced to the substituted one,
            // with no substitutions recorded on the call.
            let bound =
                self.bind_type_arguments(&linked.type_parameters, access, &captured, &unset, None)?;
            *type_arguments = bound.values;
            let bindings = bound.bindings;
            // A member of a generic class keeps naming its class's type parameters, which
            // [`Self::call_operands`] binds from the dispatch receiver's type.
            let formals = linked.type_parameters.clone();
            let substitute = |ty: Ty| crate::types::ty_subst_formals(ty, &formals, &bindings);
            for param in &mut linked.params {
                *param = substitute(*param);
            }
            linked.ret = substitute(linked.ret);
            linked.receiver = linked.receiver.map(substitute);
            return Ok(linked);
        }
        let Callee::External {
            target,
            params,
            ret,
            substitutions,
            ..
        } = &mut linked.callee
        else {
            return Err(mismatch("a generic callee is not a dependency function"));
        };
        let bound = self.bind_type_arguments(
            &linked.type_parameters,
            access,
            &captured,
            &unset,
            Some(*target),
        )?;
        let bindings = bound.bindings;
        substitutions.extend(bound.substitutions);
        let formals = linked.type_parameters.clone();
        let substitute = |ty: Ty| crate::types::ty_subst_formals(ty, &formals, &bindings);
        for param in params.iter_mut() {
            *param = substitute(*param);
        }
        *ret = substitute(*ret);
        linked.params = params.clone();
        linked.ret = *ret;
        linked.receiver = linked.receiver.map(substitute);
        Ok(linked)
    }
}

/// What a call or property access binds its declaration's own type parameters to.
struct TypeArgumentBindings {
    /// Each type parameter's value, in the order of the declaration's own type parameters.
    values: Box<[Ty]>,
    /// Each type parameter's value.
    bindings: crate::fx_hash::HashMap<crate::types::TyParamName, Ty>,
    /// The substitutions recorded on the external declaration the access targets, in ordinal
    /// order; none when it targets a function of the unit.
    substitutions: Vec<IrCheckedSubstitution>,
}

impl BodyLowering<'_> {
    /// The binding of `formals`, a generic declaration's own type parameters, at the type
    /// arguments `access` serializes for them, as checked FIR lowering binds a source call or
    /// property access of that declaration. A projection the access captures stands for the
    /// argument serialized approximated to its bound. When the access targets the external
    /// declaration `target`, each binding is also recorded as that declaration's substitution.
    fn bind_type_arguments(
        &self,
        formals: &[crate::types::TyParamName],
        access: &KlibIrMemberAccess,
        captured: &crate::fx_hash::HashMap<crate::types::TyParamName, Ty>,
        unset: &crate::fx_hash::HashMap<crate::types::TyParamName, Ty>,
        target: Option<crate::fir::ExternalCallableId>,
    ) -> Lowered<TypeArgumentBindings> {
        let mut values = Vec::with_capacity(formals.len());
        let mut bindings = crate::fx_hash::HashMap::default();
        let mut substitutions = Vec::new();
        for (ordinal, (parameter, argument)) in
            formals.iter().zip(&access.type_arguments).enumerate()
        {
            // An argument the access leaves unset is the one its serialized result type binds.
            let value = match argument {
                Some(argument) => self.semantic(*argument)?,
                None => {
                    *unset
                        .get(parameter)
                        .ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                            "an access that leaves a type argument unset",
                        ))?
                }
            };
            let value = captured.get(parameter).copied().unwrap_or(value);
            values.push(value);
            bindings.insert(*parameter, value);
            if let Some(callable) = target {
                substitutions.push(IrCheckedSubstitution {
                    parameter: FirTypeParameterRef::External {
                        callable,
                        ordinal: u32::try_from(ordinal)
                            .map_err(|_| mismatch("a declaration has too many type parameters"))?,
                    },
                    // A reified type parameter belongs to an inline function, which a body does
                    // not call through a substitution.
                    reified: false,
                    value,
                    reified_runtime: value,
                    additional_bounds: Vec::new(),
                });
            }
        }
        Ok(TypeArgumentBindings {
            values: values.into_boxed_slice(),
            bindings,
            substitutions,
        })
    }
}

impl BodyLowering<'_> {
    /// The type parameters of `linked` that a call captures from a projected argument: a value
    /// parameter declared as a class applied to the bare type parameter `P`, passed a value whose
    /// serialized type applies an `out` projection in that slot that the class's own variance does
    /// not restate, binds `P` to that projection (`copyOf()` on an `Array<out T>`).
    ///
    /// Kotlin captures each projected argument apart, so a capture is published only when it is
    /// the call's sole use of `P`: no other slot, operand, receiver or type-parameter bound of the
    /// declaration names `P`, including the complete declared bounds of every other type
    /// parameter, used or not. Any other shape declines; nothing is bound.
    fn captured_type_arguments(
        &self,
        linked: CaptureShape<'_>,
        access: &KlibIrMemberAccess,
    ) -> Lowered<crate::fx_hash::HashMap<crate::types::TyParamName, Ty>> {
        let values = arguments(access)
            .into_iter()
            .skip(usize::from(linked.receiver.is_some()));
        let mut operands = Vec::with_capacity(linked.params.len());
        for (&declared, argument) in linked.params.iter().zip(values) {
            let actual = match argument.and_then(|argument| self.arena.expr(argument).ty) {
                // A nullable operand reaches a non-null parameter only where a null proof
                // narrows it, so the capture reads the type the proof leaves.
                Some(serialized) => Some(self.semantic(serialized)?.non_null()),
                None => None,
            };
            operands.push((declared, actual));
        }
        let mut captured = crate::fx_hash::HashMap::default();
        for (operand, &(declared, actual)) in operands.iter().enumerate() {
            let (Some((owner, formals)), Some((actual_owner, actuals))) =
                (declared.obj_parts(), actual.and_then(Ty::obj_parts))
            else {
                continue;
            };
            if owner != actual_owner || formals.len() != actuals.len() {
                continue;
            }
            for (slot, (formal, &projected)) in formals.iter().zip(actuals).enumerate() {
                let (TyKind::TyParam(name, _), TyKind::OutProjection(read)) =
                    (formal.kind(), projected.kind())
                else {
                    continue;
                };
                let mut restated = actuals.to_vec();
                restated[slot] = read;
                if self.linker.same_type(
                    actual.expect("matched above"),
                    Ty::obj_args_name(owner, &restated),
                ) {
                    continue;
                }
                // The captured type is a subtype of the projection's read type and of every
                // bound the classifier declares for the slot: `Key<*>` of `Key<E : Element>`
                // captures an `Element`.
                let captured_upper_bounds = std::iter::once(read)
                    .chain(
                        self.linker
                            .classifier_parameter_bounds(owner, slot)
                            .into_iter()
                            .filter(|bound| !bound.mentions_ty_param()),
                    )
                    .collect::<Vec<_>>();
                // The capture reads as the most specific of them, which is how the producer
                // serializes the call's type argument.
                let parameters = self.header.type_parameters();
                let Some(&captured_read) = captured_upper_bounds.iter().find(|&&upper| {
                    captured_upper_bounds
                        .iter()
                        .all(|&other| self.linker.is_subtype(parameters, upper, other))
                }) else {
                    return Err(mismatch(
                        "a call captures a projection whose bounds have no most specific one",
                    ));
                };
                let projected = if captured_read == read {
                    projected
                } else {
                    Ty::out_projection(captured_read)
                };
                let sole = captured.insert(name, projected).is_none()
                    && formals
                        .iter()
                        .enumerate()
                        .all(|(other, formal)| other == slot || !names(*formal, name))
                    && operands
                        .iter()
                        .enumerate()
                        .all(|(other, (declared, _))| other == operand || !names(*declared, name))
                    && !linked
                        .receiver
                        .is_some_and(|receiver| names(receiver, name))
                    && self.bounds_admit_capture(linked, access, name, projected);
                if !sole {
                    return Err(mismatch(
                        "a call captures a projection its other operands or bounds also constrain",
                    ));
                }
            }
        }
        Ok(captured)
    }
}

impl BodyLowering<'_> {
    /// Whether the selected declaration's complete authenticated bound ledger, not only the
    /// first bound a type-parameter type carries, admits the captured type for its type parameter
    /// `name`, the capture of `projection`: every bound of `name`, read at the capture itself
    /// (`T : Comparable<T>` reads `Comparable<CapturedType(out String)>`, `T : S` reads at `S`'s
    /// serialized type argument) is a supertype of the capture, and no bound of any other type
    /// parameter names
    /// `name`, since that peer would constrain the capture too. A selection with no complete
    /// ledger is no proof.
    fn bounds_admit_capture(
        &self,
        linked: CaptureShape<'_>,
        access: &KlibIrMemberAccess,
        name: crate::types::TyParamName,
        projection: Ty,
    ) -> bool {
        let capture = Ty::captured(
            crate::types::CaptureId(0),
            projection,
            Ty::nullable(Ty::obj("kotlin/Any")),
        );
        // A bound naming a peer formal reads at the peer's serialized type argument, as the
        // producer inferred it (`reduce`'s `T : S`), and the captured formal at its capture.
        let mut own = crate::fx_hash::HashMap::default();
        for (parameter, argument) in linked.type_parameters.iter().zip(&access.type_arguments) {
            let Some(argument) = argument else {
                return false;
            };
            let Ok(value) = self.semantic(*argument) else {
                return false;
            };
            own.insert(*parameter, value);
        }
        own.insert(name, capture);
        let Some(ledger) = linked
            .type_parameter_bounds
            .filter(|ledger| ledger.len() == linked.type_parameters.len())
        else {
            return false;
        };
        linked
            .type_parameters
            .iter()
            .zip(ledger)
            .all(|(parameter, bounds)| {
                if *parameter != name {
                    return bounds.iter().all(|&bound| !names(bound, name));
                }
                bounds.iter().all(|&bound| {
                    let bound = crate::types::ty_subst(bound, &own);
                    !bound.mentions_ty_param()
                        && self
                            .linker
                            .is_subtype(self.header.type_parameters(), capture, bound)
                })
            })
    }
}

/// Whether `ty` names the type parameter `name` anywhere, including through the declared bound
/// of another type parameter it names.
pub(super) fn names(ty: Ty, name: crate::types::TyParamName) -> bool {
    fn walk(
        ty: Ty,
        name: crate::types::TyParamName,
        seen: &mut Vec<crate::types::TyParamName>,
    ) -> bool {
        match ty.kind() {
            TyKind::TyParam(parameter, bound) => {
                if parameter == name {
                    return true;
                }
                if seen.contains(&parameter) {
                    return false;
                }
                seen.push(parameter);
                walk(bound, name, seen)
            }
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => walk(inner, name, seen),
            TyKind::Intersection(parts) => parts.iter().any(|part| walk(*part, name, seen)),
            TyKind::Obj(_, args) => args.iter().any(|arg| walk(*arg, name, seen)),
            TyKind::Fun(signature) => {
                walk(signature.ret, name, seen)
                    || signature
                        .params
                        .iter()
                        .any(|param| walk(*param, name, seen))
            }
            _ => false,
        }
    }
    walk(ty, name, &mut Vec::new())
}

/// What a call's projection capture reads of its callee: the receiver and parameter types its
/// operands are matched against and the type parameters with their declared bounds.
#[derive(Clone, Copy)]
struct CaptureShape<'a> {
    receiver: Option<Ty>,
    params: &'a [Ty],
    type_parameters: &'a [crate::types::TyParamName],
    type_parameter_bounds: Option<&'a [Vec<Ty>]>,
}

impl<'a> CaptureShape<'a> {
    fn of_callee(linked: &'a LinkedCallee) -> Self {
        Self {
            receiver: linked.receiver,
            params: &linked.params,
            type_parameters: &linked.type_parameters,
            type_parameter_bounds: linked.type_parameter_bounds.as_deref(),
        }
    }

    fn of_accessor(linked: &'a LinkedAccessor) -> Self {
        Self {
            receiver: linked.receiver,
            params: &linked.params,
            type_parameters: &linked.type_parameters,
            type_parameter_bounds: Some(&linked.type_parameter_bounds),
        }
    }
}

/// The declared signature a call's operands are read at.
struct CalleeShape<'a> {
    receiver: Option<Ty>,
    params: &'a [Ty],
    ret: Ty,
    /// The callee's result before any of the call's type arguments were applied.
    declared_result: Ty,
    context_count: usize,
    class_type_parameters: &'a [String],
    /// Whether each parameter declares a default a call may leave it to.
    parameter_defaults: &'a [bool],
    /// The callee's vararg parameter, when the shape names it: a call that leaves it out without
    /// a default passes an empty pack.
    vararg: Option<usize>,
    /// The callee's parameters and type parameters as declared, before the call binds them.
    declaration: Option<(&'a [Ty], &'a [crate::types::TyParamName])>,
}

/// A call's lowered dispatch receiver and arguments, with the receiver type, parameters and
/// result they were read at.
/// The arguments a star-projected receiver's class is bound to when called through.
pub(super) struct StarReduction {
    /// What the call binds the formals to.
    captured: Vec<Ty>,
    /// What the producer serializes them as, when a slot intersects several bounds.
    serialized: Option<Vec<Ty>>,
}

struct CallOperands {
    receiver: Option<ExprId>,
    /// The supplied arguments, in parameter order.
    args: Vec<ExprId>,
    /// The parameters the call leaves to their defaults, in order.
    omitted: Vec<u32>,
    receiver_type: Option<Ty>,
    params: Vec<Ty>,
    ret: Ty,
    /// The precise result of a call serialized at the approximation of an intersection.
    approximated: bool,
}

/// A call's arguments in the order of its callee's parameters: dispatch receiver, context
/// parameters, extension receiver, regular parameters. A KLIB older than Kotlin 2.4 keeps the
/// receivers apart and the context arguments among the values; its context arguments are not
/// placed here, and a caller of a declaration with context parameters declines that layout.
pub(super) fn arguments(access: &KlibIrMemberAccess) -> Vec<Option<KlibIrExprId>> {
    match &access.arguments {
        KlibIrArguments::Flat(arguments) => arguments.clone(),
        KlibIrArguments::Split {
            dispatch_receiver,
            extension_receiver,
            values,
        } => dispatch_receiver
            .iter()
            .chain(extension_receiver)
            .map(|receiver| Some(*receiver))
            .chain(values.iter().copied())
            .collect(),
    }
}

fn is_membership_call(access: &KlibIrMemberAccess) -> bool {
    matches!(access.origin.as_deref(), Some("IN" | "NOT_IN"))
}

/// The two operands of a built-in binary operator answering `ty`, which must be `Boolean`.
fn binary_operands(access: &KlibIrMemberAccess, ty: Ty) -> Lowered<(KlibIrExprId, KlibIrExprId)> {
    match (arguments(access).as_slice(), ty == Ty::Boolean) {
        (&[Some(lhs), Some(rhs)], true) => Ok((lhs, rhs)),
        _ => Err(mismatch(
            "a built-in operator is called with another shape than its declaration's",
        )),
    }
}
