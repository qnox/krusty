//! Whether a checked value is statically non-null or null-only, read from the IR node and the
//! declared slot, field and return types the frontend fixed. Boxing a value class picks
//! `box-impl` or its null-guarded form from these facts.

use krusty::fx_hash::HashMap;
use krusty::ir::{Callee, ExprId, IrExpr, ValueClassAdapter};
use krusty::types::{Ty, TyKind};

impl super::ReprCtx<'_> {
    /// A selected call, or a read of a static, is non-null when its declaration is non-null, or
    /// when the lowering recorded the call as a value-class construction.
    pub(super) fn operand_nonnull(&self, id: ExprId) -> bool {
        if self.asserts_nullable_type_parameter(id) {
            return false;
        }
        operand_nonnull(
            self.exprs,
            self.rets,
            self.fields,
            self.slots,
            &|construction| self.types.is_value_construction(construction),
            id,
        ) || self
            .types
            .declared_non_null(id, &self.exprs[id as usize], self.under)
            // A captured local's cell holds what its checked type says.
            || matches!(self.exprs[id as usize], IrExpr::RefGet { .. })
                && self
                    .physical
                    .logical(id)
                    .is_some_and(|ty| matches!(ty.kind(), TyKind::Obj(..)))
    }

    /// Whether the value is `t!!` for a `t` of a type parameter whose bound admits null. kotlinc
    /// gives `T & Any` the representation of `T`, so boxing it keeps the null guard.
    fn asserts_nullable_type_parameter(&self, id: ExprId) -> bool {
        match &self.exprs[id as usize] {
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => type_operand.is_ty_param() && self.asserts_nullable_type_parameter(*arg),
            IrExpr::NotNullAssert { operand, .. } => self
                .types
                .get(operand)
                .is_some_and(|ty| ty.is_ty_param() && ty.upper_bound_admits_null()),
            _ => false,
        }
    }

    /// Whether the operand's checked declaration is a type parameter rather than a concrete value
    /// class, so JVM lowering keeps boxed generic behavior (`box-impl`, `areEqual`, `Object` concat).
    pub(super) fn is_ty_param_operand(&self, id: ExprId) -> bool {
        let is_ty_param = |ty: &Ty| ty.non_null().is_ty_param();
        match &self.exprs[id as usize] {
            IrExpr::GetField { class, index, .. } => self
                .fields
                .get(*class as usize)
                .and_then(|fields| fields.get(*index as usize))
                .is_some_and(is_ty_param),
            IrExpr::PropertyRead { ty, .. } => is_ty_param(ty),
            IrExpr::GetValue(slot) => self.slots.get(slot).is_some_and(is_ty_param),
            IrExpr::MethodCall { class, index, .. }
                if self.field_getters.contains_key(&(*class, *index)) =>
            {
                is_ty_param(&self.field_getters[&(*class, *index)])
            }
            IrExpr::Call { callee, .. } if callee.source_function().is_some() => self
                .rets
                .get(callee.source_function().expect("guarded source function") as usize)
                .is_some_and(is_ty_param),
            IrExpr::Block { value: Some(v), .. } => self.is_ty_param_operand(*v),
            // A coercion to a type parameter is erased to its bound's carrier by now, while one to a
            // value class still names the class: only the former leaves the operand's declaration.
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if !type_operand
                .non_null()
                .obj_internal()
                .is_some_and(|classifier| self.under.contains_key(&classifier)) =>
            {
                is_ty_param(type_operand) || self.is_ty_param_operand(*arg)
            }
            _ => self.types.get(&id).as_ref().is_some_and(is_ty_param),
        }
    }
}

/// Whether the value the expr at `id` produces is statically NON-NULL — so boxing it (`box-impl`) can't
/// hit the value class's non-null ctor check. A construction/`!!`/non-nullable slot or return qualifies.
fn operand_nonnull(
    exprs: &[IrExpr],
    rets: &[Ty],
    fields: &[Vec<Ty>],
    slots: &HashMap<u32, Ty>,
    constructs_value_class: &dyn Fn(ExprId) -> bool,
    id: ExprId,
) -> bool {
    // A type parameter whose bounds reject `null` holds no `null` either.
    let non_null_ty = |t: &Ty| match t.kind() {
        TyKind::Obj(..) => true,
        TyKind::TyParam(..) => !t.upper_bound_admits_null(),
        _ => t.is_unsigned(),
    };
    match &exprs[id as usize] {
        IrExpr::Const(
            krusty::ir::IrConst::UByte(_)
            | krusty::ir::IrConst::UShort(_)
            | krusty::ir::IrConst::UInt(_)
            | krusty::ir::IrConst::ULong(_),
        ) => true,
        // An array allocation is a fresh non-null reference. Treating `newarray` as nullable
        // dropped the `box-impl` a null-safe coercion to a supertype has to emit.
        IrExpr::New { .. } | IrExpr::NewArray { .. } | IrExpr::Vararg { .. } => true,
        // A read of a non-nullable field yields a non-null value (a `val a: X` data-class property is
        // never null — box it with the plain `box-impl`, no null guard).
        IrExpr::GetField { class, index, .. } => fields
            .get(*class as usize)
            .and_then(|fs| fs.get(*index as usize))
            .is_some_and(non_null_ty),
        // The same read as a property: its declared type is what says whether the value can be null.
        IrExpr::PropertyRead { ty, .. } => non_null_ty(ty),
        IrExpr::NotNullAssert { .. } => true,
        // A `try` completes with its body's value or a handler's.
        IrExpr::Try { .. } => krusty::ir::selected_values(&exprs[id as usize]).all(|branch| {
            let mut tails = Vec::new();
            krusty::ir::value_tails(exprs, branch, &mut tails);
            tails.into_iter().all(|tail| {
                matches!(exprs[tail as usize], IrExpr::Throw { .. })
                    || operand_nonnull(exprs, rets, fields, slots, constructs_value_class, tail)
            })
        }),
        // A successful cast to a non-null reference has a non-null result; `CastNonNull` states the
        // same contract directly. This matters for a non-null generic value class whose unboxed
        // carrier itself may contain null (`Ag<T>(null)` is still not a null `Ag<T>`).
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::Cast,
            type_operand,
            ..
        } => non_null_ty(type_operand),
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::CastNonNull,
            ..
        } => true,
        // A checked coercion to a non-null type has that type: a generic `T` slot read as `R<Int>`
        // holds an `R`, never a null reference, even when `R`'s own carrier admits null. Widening to
        // a nullable type (`Wid` → `Wid?` for a `T` inferred as `Wid?`) never introduces a null, so
        // the coerced value is as non-null as its operand.
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            type_operand,
            arg,
            ..
        } => {
            non_null_ty(type_operand)
                || operand_nonnull(exprs, rets, fields, slots, constructs_value_class, *arg)
        }
        // A construction the lowering realized as a call of the value class's static
        // `constructor-impl` (or its `$default` entry) is recorded as that construction.
        IrExpr::Call { .. } if constructs_value_class(id) => true,
        IrExpr::Call {
            callee: call_callee,
            ..
        } if match &**call_callee {
            Callee::ValueClassAdapter { adapter, .. } => *adapter == ValueClassAdapter::Box,
            _ => false,
        } =>
        {
            true
        }
        IrExpr::Call { callee, .. } if callee.source_function().is_some() => rets
            .get(
                callee
                    .source_function()
                    .expect("guarded same-file function call") as usize,
            )
            .is_some_and(non_null_ty),
        IrExpr::GetValue(i) => slots.get(i).is_some_and(non_null_ty),
        // A captured mutable unsigned local is read at its declared type.
        IrExpr::RefGet { elem, .. } => elem.is_unsigned(),
        IrExpr::InvokeFunction { ret, .. } => non_null_ty(ret),
        IrExpr::Block { value: Some(v), .. } => {
            operand_nonnull(exprs, rets, fields, slots, constructs_value_class, *v)
        }
        IrExpr::When { branches, .. } if !branches.is_empty() => {
            branches.iter().all(|(_, body)| {
                operand_nonnull(exprs, rets, fields, slots, constructs_value_class, *body)
            })
        }
        _ => false,
    }
}

/// Whether a checked value has Kotlin's null-only bottom type. This is representation evidence,
/// not data-flow inference: it follows only common-IR-transparent wrappers and declared slot/call
/// result types already fixed by the frontend.
pub(super) fn operand_null_only(
    exprs: &[IrExpr],
    rets: &[Ty],
    slots: &HashMap<u32, Ty>,
    id: ExprId,
) -> bool {
    let null_only_ty = |ty: &Ty| *ty == Ty::Null || ty.non_null() == Ty::Nothing;
    match &exprs[id as usize] {
        IrExpr::Const(krusty::ir::IrConst::Null) => true,
        IrExpr::GetValue(slot) => slots.get(slot).is_some_and(null_only_ty),
        IrExpr::Call { callee, .. } if callee.source_function().is_some() => rets
            .get(callee.source_function().expect("guarded source function") as usize)
            .is_some_and(null_only_ty),
        IrExpr::TypeOp { arg, .. } => operand_null_only(exprs, rets, slots, *arg),
        IrExpr::Block {
            value: Some(value), ..
        } => operand_null_only(exprs, rets, slots, *value),
        _ => false,
    }
}
