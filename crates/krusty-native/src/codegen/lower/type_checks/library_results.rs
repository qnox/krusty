//! A library declaration that answers a type parameter answers an erased object.
//!
//! An unchecked cast can store any object in a `MutableList<String>`, and only its read can find
//! out. Common lowering converts the result of a member call to the use-site type by an explicit
//! coercion, which checks it. Other declarations have none: a call of a library function
//! (`strings.last()`) and the `next` of a loop answer the substituted type, an inlined library
//! body (`forEach`, `component2`) keeps the object at its own type parameter, or at `Any?` where the
//! library was compiled with another function inlined there (`compareBy`), and an array element and
//! the result of a function value are read at the element and result type. Those are checked here,
//! where the object is used: a result nothing uses is not checked, and `null` passes, as in
//! kotlinc-native.
//!
//! An `Any?` that common lowering itself narrows by a coercion is not such an object: the type flow
//! states its type, and nothing remains to ask it.
//!
//! A number read where a scalar is wanted is checked by its unboxing instead.

use super::*;
use krusty::fx_hash::HashSet;
use krusty::ir::ExprId;

/// Who says that a value is of the type it is read at.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Narrowing {
    /// Nobody: the position reads the value at its own type.
    Position,
    /// A coercion of common lowering, which the type flow stated.
    Stated,
}

/// The results a coercion of common lowering checks against the type they are read at.
pub(in super::super) fn coerced_results(ir: &IrFile) -> HashSet<ExprId> {
    ir.declaration_result_coercions
        .iter()
        .filter_map(|&coercion| match ir.expr(coercion) {
            IrExpr::TypeOp { arg, .. } => Some(*arg),
            _ => None,
        })
        .collect()
}

impl BodyLowering<'_, '_, '_> {
    /// `value`, the object `expression` answered for a use at `target`, once it is known to be of
    /// the type it is read at, when a library declaration answers it at a type parameter.
    pub(in super::super) fn checked_library_result(
        &mut self,
        expression: u32,
        value: Value,
        target: Ty,
        narrowing: Narrowing,
    ) -> Result<Value, Unsupported> {
        let Some(read) = self.library_result_type(expression, target, narrowing) else {
            return Ok(value);
        };
        let target = read.non_null();
        let descriptor = if self.carrier(target) == Carrier::Ref {
            let function = self.file.ir.read_function_interface(target);
            self.checked_cast_target(target, function)?
        } else {
            self.file.type_descriptor(target)?
        };
        let Some(descriptor) = descriptor else {
            return Ok(value);
        };
        self.cast_call("kt_cast", value, target, descriptor)?;
        Ok(value)
    }

    /// What a statement evaluates of `expression`, whose value it discards: the call beneath the
    /// coercions of its declared result, which check a value that nothing here reads.
    pub(in super::super) fn discarded_producer(&self, mut expression: u32) -> u32 {
        let ir = self.file.ir;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = ir.expr(expression)
        {
            if !ir.declaration_result_coercions.contains(&expression) {
                break;
            }
            expression = *arg;
        }
        expression
    }

    /// The class type the object `expression` answers is read at, when the library declaration that
    /// answers it promises only a type parameter.
    fn library_result_type(&self, expression: u32, target: Ty, narrowing: Narrowing) -> Option<Ty> {
        let physical = self.physical_type(expression)?;
        let erased = physical.non_null().is_ty_param()
            || (physical.is_semantic_top() && narrowing == Narrowing::Position);
        let read = if erased {
            if self.bound_proves(physical, target) {
                return None;
            }
            target
        } else {
            if self.file.coerced_results.contains(&expression)
                || !self.answers_type_parameter(expression)
            {
                return None;
            }
            self.file.ir.checked_type(expression)?
        };
        let settled = read.non_null().is_ty_param()
            || read.non_null() == any()
            || self.file.values.unboxed(read).is_some()
            || self.carrier(read) != Carrier::Ref;
        (!settled && self.carrier(physical) == Carrier::Ref).then_some(read)
    }

    /// Whether the bound of `parameter` already makes every value of it a `target`.
    fn bound_proves(&self, parameter: Ty, target: Ty) -> bool {
        let mut bound = parameter.non_null();
        while let Some(next) = bound.ty_param_bound() {
            bound = next.non_null();
        }
        match (bound.obj_internal(), target.non_null().obj_internal()) {
            (Some(bound), Some(target)) => self.file.is_subclassifier(bound, target),
            _ => false,
        }
    }

    /// Whether `expression` calls or reads a library member that answers its own type parameter: a
    /// declared one, `Array<T>.get` or a function type's `invoke`.
    fn answers_type_parameter(&self, expression: u32) -> bool {
        let ir = self.file.ir;
        let mut producer = expression;
        while let IrExpr::Block {
            value: Some(value), ..
        } = ir.expr(producer)
        {
            producer = *value;
        }
        let callable = match ir.expr(producer) {
            IrExpr::Call { callee, .. } => match &**callee {
                Callee::External { target, .. } => Some(*target),
                Callee::Intrinsic { operation, .. } => {
                    return matches!(operation, IrIntrinsic::ArrayGet { .. })
                }
                _ => None,
            },
            // `FunctionN.invoke`, which answers its `R`.
            IrExpr::InvokeFunction { owner: None, .. } => return true,
            IrExpr::Checked(operation) => match &**operation {
                IrCheckedOperation::ExternalPropertyRead { target, .. } => self
                    .file
                    .callables
                    .property(*target)
                    .map(|property| property.getter),
                _ => None,
            },
            _ => None,
        };
        callable
            .and_then(|callable| self.file.callables.callable(callable))
            .is_some_and(|callable| {
                callable
                    .declared_ret
                    .unwrap_or(callable.ret)
                    .non_null()
                    .is_ty_param()
            })
    }
}
