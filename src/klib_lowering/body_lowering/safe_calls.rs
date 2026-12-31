//! The producer's safe-call temporary, its exact null proof and the guarded selector, lowered as
//! checked FIR lowers `receiver?.selector`.

use super::{mismatch, BodyLowering, Lowered};
use crate::ir::{ExprId, IrBinOp, IrConst, IrExpr, IrTypeOp};
use crate::metadata::klib_ir::tree::{KlibIrExpr, KlibIrExprId, KlibIrExprKind, KlibIrStatement};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbolKind};
use crate::types::Ty;

/// A read whose non-null proof is in scope where it is lowered.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum NullProvenRead {
    /// A safe-call temporary inside the selector its `null` test guards.
    SafeCallTemporary(crate::metadata::klib_ir::KlibIrSymbol),
    /// The stable value a safe call's temporary snapshots, inside the selector. The selector
    /// reads the temporary, so the value itself is proven only for the closures nested in the
    /// selector, which inherit it as [`Self::Value`].
    SafeCallReceiver(crate::metadata::klib_ir::KlibIrSymbol),
    /// A stable value inside the code a `null` test of it guards
    /// ([`BodyLowering::condition_proofs`]).
    Value(crate::metadata::klib_ir::KlibIrSymbol),
    /// A field read on a value, in the `else` of a compiler-generated `when` testing the same read
    /// against `null`. A generated data or value class member reads the field it tested without
    /// the cast a source smart cast serializes.
    Field {
        field: crate::metadata::klib_ir::KlibIrSymbol,
        receiver: crate::metadata::klib_ir::KlibIrSymbol,
    },
    /// A property read through its getter on a value, inside the code a `null` test of the same
    /// read guards. kotlinc serializes the smart cast of a stable property to a non-null type as
    /// the bare getter call, so the narrowing is, as for a value, a fact of the surrounding
    /// control flow; only a property it proved stable is read without a cast where the type
    /// has to be non-null.
    Getter {
        accessor: crate::metadata::klib_ir::KlibIrSymbol,
        receiver: crate::metadata::klib_ir::KlibIrSymbol,
    },
    /// A read of the element of the shared cell `receiver` (`SharedVariableBox.element`'s getter),
    /// in the `else` of a compiler-generated `when` whose only other branch throws
    /// `throwUninitializedPropertyAccessException` when the same read is `null`: kotlinc's read of
    /// a captured `lateinit` local.
    Accessor {
        callee: crate::metadata::klib_ir::KlibIrSymbol,
        receiver: crate::metadata::klib_ir::KlibIrSymbol,
    },
}

impl NullProvenRead {
    /// The proof a `read` names, when it is a field read on a value or a read of a value.
    pub(super) fn from_read(
        arena: &crate::metadata::klib_ir::tree::KlibIrArena,
        read: KlibIrExprId,
    ) -> Option<Self> {
        if let KlibIrExprKind::GetValue { symbol, .. } = &arena.expr(read).kind {
            return Some(Self::Value(symbol.clone()));
        }
        if let KlibIrExprKind::Call {
            access,
            super_qualifier: None,
        } = &arena.expr(read).kind
        {
            let operands = super::calls::arguments(access);
            let [Some(receiver)] = operands.as_slice() else {
                return None;
            };
            let KlibIrExprKind::GetValue { symbol, .. } = &arena.expr(*receiver).kind else {
                return None;
            };
            if is_shared_box_element_getter(&access.symbol) {
                return Some(Self::Accessor {
                    callee: access.symbol.clone(),
                    receiver: symbol.clone(),
                });
            }
            if access.origin.as_deref() != Some("GET_PROPERTY")
                || access.symbol.kind != KlibIrSymbolKind::Function
                || !matches!(access.symbol.signature, KlibIrSignature::Accessor(_))
                || !access.type_arguments.is_empty()
            {
                return None;
            }
            return Some(Self::Getter {
                accessor: access.symbol.clone(),
                receiver: symbol.clone(),
            });
        }
        let KlibIrExprKind::GetField {
            symbol,
            super_qualifier: None,
            receiver: Some(receiver),
            ..
        } = &arena.expr(read).kind
        else {
            return None;
        };
        let KlibIrExprKind::GetValue {
            symbol: receiver, ..
        } = &arena.expr(*receiver).kind
        else {
            return None;
        };
        Some(Self::Field {
            field: symbol.clone(),
            receiver: receiver.clone(),
        })
    }
}

impl BodyLowering<'_> {
    /// `{ val tmp = receiver; when { tmp == null -> null; else -> selector } }`, whose selector
    /// reads `tmp` through its implicit non-null cast.
    pub(super) fn safe_call_block(
        &mut self,
        statements: &[KlibIrStatement],
        ty: Ty,
    ) -> Lowered<ExprId> {
        // A compiler plugin types a safe call whose result is discarded `Unit`, and answers `Unit`
        // rather than `null` when its receiver is absent. The call is lowered at `Unit?`, whose
        // absent `null` the discarded value never shows, and its value dropped.
        if ty == Ty::Unit {
            let call = self.safe_call_block_typed(statements, ty, Ty::nullable(ty))?;
            return Ok(self.coercion(call, ty));
        }
        self.safe_call_block_typed(statements, ty, ty)
    }

    /// [`Self::safe_call_block`] for a safe call the KLIB types `declared` and this lowering
    /// produces at `ty`, which is the nullable form of it for a discarded `Unit` call.
    fn safe_call_block_typed(
        &mut self,
        statements: &[KlibIrStatement],
        declared: Ty,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let &[KlibIrStatement::Variable(temporary), KlibIrStatement::Expression(conditional)] =
            statements
        else {
            return Err(mismatch(
                "a safe call does not contain one temporary and a conditional",
            ));
        };
        let variable = self.arena.variable(temporary);
        let temporary_initializer = variable.initializer;
        if variable.base.origin != "IR_TEMPORARY_VARIABLE"
            || variable.base.symbol.kind != KlibIrSymbolKind::Variable
        {
            return Err(mismatch(
                "a safe call does not declare a compiler temporary",
            ));
        }
        let symbol = variable.base.symbol.clone();
        let input = self.semantic(variable.ty)?;
        if !ty.is_nullable() {
            return Err(mismatch("a safe call has a non-null result type"));
        }
        let expression = self.arena.expr(conditional);
        let KlibIrExprKind::When {
            branches,
            origin: None,
        } = &expression.kind
        else {
            return Err(mismatch(
                "a safe call does not end in its origin-less conditional",
            ));
        };
        let [absent, present] = branches.as_slice() else {
            return Err(mismatch(
                "a safe-call conditional does not have two branches",
            ));
        };
        if self.ty(expression, "safe-call conditional")? != declared
            || !matches!(
                self.arena.expr(present.condition).kind,
                KlibIrExprKind::Const(KlibIrConstant::Boolean(true))
            )
        {
            return Err(mismatch(
                "a safe-call conditional has another type or else condition",
            ));
        }
        let (read, null) = self.elvis_null_test(absent.condition)?;
        let read = self.arena.expr(read);
        let null = self.arena.expr(null);
        let absent_result = self.arena.expr(absent.result);
        if !matches!(&read.kind, KlibIrExprKind::GetValue { symbol: read, .. } if *read == symbol)
            || self.ty(read, "safe-call temporary read")? != input
            || !matches!(null.kind, KlibIrExprKind::Const(KlibIrConstant::Null))
            || !self.is_absent_result(absent_result, declared)?
        {
            return Err(mismatch(
                "a safe-call null proof does not name its exact temporary",
            ));
        }
        let variable = self.unnamed_local(temporary)?;
        let local = self
            .locals
            .get(&symbol)
            .expect("the safe-call temporary was declared");
        let proof = NullProvenRead::SafeCallTemporary(symbol.clone());
        // The temporary snapshots the receiver, so the selector also runs under the receiver's own
        // proof when that is a stable value kotlinc smart casts (`f?.let { f(it) }`).
        let receiver_proof = self
            .temporary_snapshot_of_stable_value(temporary_initializer)
            .filter(|proof| !self.null_proven.contains(proof));
        self.null_proven.insert(proof.clone());
        self.null_proven.extend(receiver_proof.clone());
        let selector = self.expression(present.result);
        self.null_proven.remove(&proof);
        if let Some(receiver_proof) = &receiver_proof {
            self.null_proven.remove(receiver_proof);
        }
        let selector = selector?;
        // A producer can retain the safe-call wrapper after smart-casting its receiver. The
        // authenticated absent branch is unreachable when even the snapshot's upper bound
        // excludes null. Keep the snapshot and the nullable result without testing its carrier.
        if !input.upper_bound_admits_null() {
            let value = self.branch_value(selector, ty)?;
            let block = self.ir.add_expr(IrExpr::Block {
                stmts: vec![variable],
                value: Some(value),
            });
            return Ok(self.typed(block, ty));
        }
        let condition_read = self.ir.add_expr(IrExpr::GetValue(local.index));
        let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
        let condition =
            self.ir
                .add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, condition_read, null));
        let null_result = self.ir.add_expr(IrExpr::Const(IrConst::Null));
        let selector = self.coercion(selector, ty);
        let guarded = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(condition), null_result), (None, selector)],
            origin: crate::ir::IrWhenOrigin::SafeCallGuard {
                guarded_local: local.index,
            },
        });
        self.ir.whens.exhaustive.insert(guarded, ty);
        self.ir.set_logical_type(guarded, ty);
        self.ir.null_guards.insert(guarded);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![variable],
            value: Some(guarded),
        });
        self.ir.safe_calls.insert(block);
        Ok(self.typed(block, ty))
    }

    /// The proof of the stable value a safe-call temporary snapshots, when its initializer is a
    /// plain read of one.
    fn temporary_snapshot_of_stable_value(
        &self,
        initializer: Option<KlibIrExprId>,
    ) -> Option<NullProvenRead> {
        let KlibIrExprKind::GetValue { symbol, .. } = &self.arena.expr(initializer?).kind else {
            return None;
        };
        self.stable_value_proof(symbol, false)?;
        Some(NullProvenRead::SafeCallReceiver(symbol.clone()))
    }

    /// Whether `absent` is what a safe call typed `declared` answers when its receiver is absent:
    /// `null`, or the `Unit` object for a discarded `Unit` call.
    fn is_absent_result(&self, absent: &KlibIrExpr, declared: Ty) -> Lowered<bool> {
        Ok(match absent.kind {
            KlibIrExprKind::Const(KlibIrConstant::Null) => {
                self.ty(absent, "safe-call null result")? == Ty::nullable(Ty::Nothing)
            }
            KlibIrExprKind::GetObject(_) => {
                declared == Ty::Unit && self.ty(absent, "safe-call Unit result")? == Ty::Unit
            }
            _ => false,
        })
    }

    /// The selector's read of its safe-call temporary, cast to the non-null type its null test
    /// proves: an anonymous snapshot read under the conversion checked FIR lowering places there.
    /// `None` for any other cast.
    pub(super) fn null_proven_receiver(
        &mut self,
        argument: KlibIrExprId,
        target: Ty,
    ) -> Lowered<Option<ExprId>> {
        let read = self.arena.expr(argument);
        let KlibIrExprKind::GetValue { symbol, .. } = &read.kind else {
            return Ok(None);
        };
        if !self
            .null_proven
            .contains(&NullProvenRead::SafeCallTemporary(symbol.clone()))
            || target.is_nullable()
        {
            return Ok(None);
        }
        let Some(local) = self.locals.get(symbol) else {
            return Ok(None);
        };
        let local_ty = local.ty;
        let local_index = local.index;
        if self.ty(read, "safe-call receiver read")? != local_ty {
            return Err(mismatch(
                "a safe-call receiver read is typed apart from its temporary",
            ));
        }
        if Ty::nullable(target) != local_ty {
            return Ok(None);
        }
        let read = self.ir.add_expr(IrExpr::GetValue(local_index));
        let selector_receiver_type = target.canonical_semantic();
        let selector_read = self.ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            read,
            selector_receiver_type,
        ));
        // As FIR lowering records it: the selector's receiver is the non-null read of the temporary.
        self.ir
            .set_logical_type(selector_read, selector_receiver_type);
        Ok(Some(selector_read))
    }

    /// The `null` proof the first of a compiler-generated `when`'s two branches gives its `else`:
    /// `when { read == null -> …; else -> … }` over a field read on a value.
    pub(super) fn generated_null_test(
        &self,
        condition: KlibIrExprId,
        result: KlibIrExprId,
    ) -> Option<NullProvenRead> {
        let (read, null) = self.elvis_null_test(condition).ok()?;
        if !matches!(
            self.arena.expr(null).kind,
            KlibIrExprKind::Const(KlibIrConstant::Null)
        ) {
            return None;
        }
        match NullProvenRead::from_read(self.arena, read) {
            proof @ Some(NullProvenRead::Field { .. } | NullProvenRead::Getter { .. }) => proof,
            // The shared cell of a `lateinit` local: the test is kotlinc's, whose failure is the
            // uninitialized-access exception, so the `else` reads what that check let through.
            proof @ Some(NullProvenRead::Accessor { .. })
                if self.is_uninitialized_access_failure(result) =>
            {
                proof
            }
            _ => None,
        }
    }

    /// Whether `read` is a read the enclosing control flow proves non-null.
    pub(super) fn is_null_proven_read(&self, read: KlibIrExprId) -> bool {
        NullProvenRead::from_read(self.arena, read)
            .is_some_and(|proof| self.null_proven.contains(&proof))
    }

    /// `read`, already lowered as `lowered` of the nullable `actual`, as a value of the non-null
    /// `expected`, when a null proof of this exact read is in scope: the smart cast
    /// checked FIR lowering places, to the definitely-non-null form of `actual` (`String` for
    /// `String?`, `T & Any` for a `T` whose bound admits `null`), which is then a value of each
    /// non-null supertype `expected` of that form.
    pub(super) fn null_proven_read(
        &mut self,
        read: KlibIrExprId,
        lowered: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> Lowered<Option<ExprId>> {
        // A safe-call temporary is read afresh under the cast its null test proves.
        if let Some(cast) = self.null_proven_receiver(read, expected)? {
            return Ok(Some(cast));
        }
        let Some(proof) = NullProvenRead::from_read(self.arena, read) else {
            return Ok(None);
        };
        // kotlinc guards every read of a `lateinit` local with an explicit null check that throws, so
        // the value it yields is non-null whatever nullable type the KLIB serializes for it.
        let lateinit = matches!(
            &proof,
            NullProvenRead::Value(symbol) if self.lateinit_locals.contains(symbol)
        );
        let proven = lateinit
            || self.null_proven.contains(&proof)
            || matches!(
                &proof,
                NullProvenRead::Value(symbol)
                    if self.null_proven.contains(&NullProvenRead::SafeCallTemporary(symbol.clone()))
            );
        if !proven {
            return Ok(None);
        }
        Ok(self.definitely_non_null_view(lowered, actual, expected))
    }

    /// `lowered`, of the nullable `actual`, under the smart cast checked FIR lowering places to
    /// its definitely-non-null form, as a value of the non-null `expected`. `None` when `expected`
    /// is nullable or no supertype of that form.
    fn definitely_non_null_view(
        &mut self,
        lowered: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> Option<ExprId> {
        let non_null = actual.definitely_non_null();
        if expected.is_nullable() || non_null == actual {
            return None;
        }
        let proven = non_null.canonical_semantic();
        let one_representation = super::super::type_evidence::same_representation(proven, expected);
        if !(super::is_value_of(proven, expected)
            || self.is_supertype_of(expected, proven)
            || one_representation)
        {
            return None;
        }
        let op = IrTypeOp::smart_cast(proven);
        let cast = self.ir.add_expr(
            IrExpr::type_op(op, lowered, proven).with_same_erased_upper_bound(
                op == IrTypeOp::Cast && self.linker.same_erased_upper_bound(actual, proven),
            ),
        );
        let cast = self.typed(cast, proven);
        if super::is_value_of(proven, expected) {
            return Some(cast);
        }
        if one_representation && !self.is_supertype_of(expected, proven) {
            let coerced = self.coercion(cast, expected);
            return Some(self.typed(coerced, expected));
        }
        self.upcast(cast, proven, expected)
    }
}

/// Whether `symbol` is the getter of `kotlin.internal.SharedVariableBox.element`, the box kotlinc's
/// serialized IR keeps a captured `var` in.
fn is_shared_box_element_getter(symbol: &crate::metadata::klib_ir::KlibIrSymbol) -> bool {
    let KlibIrSignature::Accessor(accessor) = &symbol.signature else {
        return false;
    };
    symbol.kind == KlibIrSymbolKind::Function
        && accessor.name() == "<get-element>"
        && accessor.property().package().segments() == ["kotlin", "internal"]
        && accessor.property().declaration().segments() == ["SharedVariableBox", "element"]
}

impl BodyLowering<'_> {
    /// Whether `result` is kotlinc's call of `kotlin.internal.throwUninitializedPropertyAccessException`.
    fn is_uninitialized_access_failure(&self, result: KlibIrExprId) -> bool {
        matches!(
            &self.arena.expr(result).kind,
            KlibIrExprKind::Call { access, super_qualifier: None }
                if matches!(
                    &access.symbol.signature,
                    KlibIrSignature::Public(callee)
                        if callee.package().segments() == ["kotlin", "internal"]
                            && callee.declaration().segments()
                                == ["throwUninitializedPropertyAccessException"]
                )
        )
    }
}
