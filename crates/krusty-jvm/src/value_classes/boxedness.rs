//! Classifies whether a checked value-class expression currently occupies its JVM box.
//!
//! This operation consumes stable semantic and representation facts recorded on the IR. It does
//! not resolve declarations or recover value-class identity from source spelling.

use super::{repr_of_ty, target, Repr, ReprCtx, Target};
use krusty::ir::{Callee, ExprId, IrExpr, ValueClassAdapter};
use krusty::types::{Ty, TypeName};

/// Whether a JVM method descriptor's return type is the classfile form of `class`.
/// `()Lpkg/Foo;` and `[Lpkg/Foo;` both end in that spelling; the comparison uses the interned
/// identity instead of rendering it.
fn descriptor_returns_class(descriptor: &str, class: TypeName) -> bool {
    let Some(internal) = descriptor.strip_suffix(';') else {
        return false;
    };
    let Some(at) = internal.rfind('L') else {
        return false;
    };
    class.matches(&internal[at + 1..])
}

impl ReprCtx<'_> {
    /// Whether `id` reads a property whose declaration types it as the value class `x`, so its
    /// accessor returns `x`'s carrier rather than a box.
    fn declares_unboxed_property(&self, id: ExprId, x: TypeName) -> bool {
        let IrExpr::PropertyRead { operation, .. } = &self.exprs[id as usize] else {
            return false;
        };
        self.types
            .unboxed_declared_property(operation.unwrap_or(id), self.under)
            .is_some_and(|declared| declared.non_null().obj_internal() == Some(x))
    }

    /// Whether the expr at `id` produces a boxed value-class `x` object.
    pub(super) fn is_boxed_vc(&self, id: ExprId, x: TypeName) -> bool {
        let ReprCtx {
            exprs,
            funcs,
            slots,
            fields,
            under,
            types,
            physical,
            ..
        } = *self;
        let is_x = |t: &Ty| t.non_null().obj_internal().is_some_and(|n| n == x);
        if physical.physical(id).as_ref().is_some_and(is_x) {
            return true;
        }
        // A suspend call that hands its class over does so as the box, until it has been unboxed.
        if let Some(class) = types.handed_over_class(id) {
            if !self.carrier_unboxes.contains_key(&id) {
                return class == x;
            }
        }
        // A callee declared to return `x` itself hands back `x`'s carrier, whatever its descriptor.
        if types.declared_result(id, under).is_some_and(
            |declared| matches!(repr_of_ty(&declared, under), Repr::Unboxed(c) if c == x),
        ) {
            return false;
        }
        // A coercion to a non-null `x` promises the carrier, whatever its operand's slot erases to.
        if let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            type_operand,
            ..
        } = &exprs[id as usize]
        {
            if matches!(target(type_operand, under), Target::UnboxedX(target) if target == x) {
                return false;
            }
        }
        // A merge of carriers is unboxed, even where the carrier is itself `Object`.
        if super::value_boundaries::merges_carriers(self, id, x) {
            return false;
        }
        // An erased-top physical slot holds the box only for a generic result. A carrier that is itself
        // `Object` (`value class Box(val item: Any)`) records the same physical type once this pass has
        // unboxed that result, so the recorded unbox of `x` decides. A property declared as `x`
        // (`val boxed: Boxed<String>`) returns the carrier, which a generic `x` erases to `Object`.
        if types.get(&id).as_ref().is_some_and(is_x)
            && physical.physical(id).is_some_and(|ty| ty.is_erased_top())
            && types.declared_value_class(id, under) != Some(x)
            && !self.declares_unboxed_property(id, x)
            && self.carrier_unboxes.get(&id) != Some(&x)
        {
            return true;
        }
        match &exprs[id as usize] {
            // A local/param slot whose declared type is a boxed value class `x` (a nullable `X?`, e.g. the
            // `?.` receiver temp) holds a boxed `x` — so a `.field` on it `unbox-impl`s.
            IrExpr::GetValue(i) => {
                matches!(slots.get(i).map(|t| repr_of_ty(t, under)), Some(Repr::Boxed(c)) if c == x)
            }
            IrExpr::GetField { class, index, .. } => fields
                .get(*class as usize)
                .and_then(|fs| fs.get(*index as usize))
                .is_some_and(|t| matches!(repr_of_ty(t, under), Repr::Boxed(c) if c == x)),
            IrExpr::PropertyRead { ty, .. } => {
                if self.declares_unboxed_property(id, x) {
                    false
                } else {
                    (is_x(ty) && physical.physical(id).is_some_and(|ty| ty.is_erased_top()))
                        || matches!(repr_of_ty(ty, under), Repr::Boxed(c) if c == x)
                }
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if matches!(
                &**call_callee,
                Callee::ValueClassAdapter { adapter: ValueClassAdapter::Box, owner } if *owner == x
            ) =>
            {
                true
            }
            IrExpr::Call { callee, .. } if callee.source_function().is_some() => funcs
                .get(
                    callee
                        .source_function()
                        .expect("guarded same-file function call") as usize,
                )
                .is_some_and(|function| is_x(&function.ret)),
            // A cross-file call returning the value class `x` (or `x?`) hands back a boxed `x` — the sibling
            // facade/owner exposes the boxed wrapper across the file boundary (like a classpath member). So a
            // nullable-VC-return tail that is such a call is already boxed and must not be re-boxed.
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::CrossFile { ret, .. } = &**call_callee => is_x(ret),
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Virtual {
                params: Some((_, ret)),
                ..
            } = &**call_callee =>
            {
                is_x(ret)
            }
            // A captured local's cell holds what its element type says: the box for a nullable value
            // class over a primitive.
            IrExpr::RefGet { elem, .. } => {
                matches!(repr_of_ty(elem, under), Repr::Boxed(c) if c == x)
            }
            // A function-value invocation (`fn.invoke(..)`) whose logical return is a value class `x`: the
            // generated `Function{N}.invoke` adapter returns a boxed `x` (the underlying `box-impl`'d back —
            // a `Function`'s reference type argument is the box), so a `.field` on the result `unbox-impl`s it.
            IrExpr::InvokeFunction { ret, .. } => is_x(ret),
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Static { descriptor, .. } | Callee::Virtual { descriptor, .. } =
                &**call_callee =>
            {
                descriptor_returns_class(descriptor, x)
            }
            // A stdlib reference-array element read yields a boxed element.
            expression if is_reference_array_element_read(expression) => true,
            // `e as X` / `e as X?` yields a boxed `X` (e.g. casting an `Any` returned by a value-class method
            // seen through a supertype) — the property access then `unbox-impl`s it. Except when the operand is
            // already an unboxed `X` (a generic value-class receiver erased to its underlying, with a no-op
            // `(X)v` self-cast common lowering inserts): there the cast is identity and the access is too.
            IrExpr::TypeOp {
                op:
                    krusty::ir::IrTypeOp::Cast
                    | krusty::ir::IrTypeOp::CastNonNull
                    | krusty::ir::IrTypeOp::SafeCast,
                arg,
                type_operand,
                ..
            } => {
                is_x(type_operand)
                    && (self.is_boxed_vc(*arg, x)
                        || !matches!(self.repr(*arg), Repr::Unboxed(c) if c == x))
            }
            IrExpr::NotNullAssert { operand, .. } => self.is_boxed_vc(*operand, x),
            // A `when` whose non-null branch yields a boxed `x` (a nullable safe-call: `box-impl` vs `null`) is
            // a boxed `x`.
            // A branch the merge takes as the carrier (a suspend call's box is unboxed there) does
            // not make the merged value a box.
            IrExpr::When { branches, .. } => branches.iter().any(|(_, r)| {
                super::value_boundaries::carried_class(self, *r) != Some(x)
                    && self.is_boxed_vc(*r, x)
            }),
            // A sole-field access of a value class whose underlying is itself a boxed value class
            // (`ZN(val z: Z1?)`) reads as `ImplicitCoercion(ZN.unbox-impl(): LZ1;)` — transparently a boxed
            // `Z1`. Recurse into the coerced value so a further `.x` on it `unbox-impl`s.
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => {
                // The coercion itself is the checked representation boundary. A non-null `X` target
                // promises the unboxed carrier after step 5, even when its operand is an erased generic
                // read such as `List<X>.get`. Treating the pre-rewrite operand as the coercion's result
                // makes a following sole-property access insert a second `unbox-impl`.
                // A surviving coercion to a boxed `X?` is one whose operand already was the box (an
                // unboxed operand was rewritten to `box-impl`), even an erased generic read.
                match target(type_operand, under) {
                    Target::Boxed if is_x(type_operand) => true,
                    _ => self.is_boxed_vc(*arg, x),
                }
            }
            IrExpr::Block { value: Some(v), .. } => self.is_boxed_vc(*v, x),
            _ => false,
        }
    }
}

/// Whether `expression` reads a reference slot whose erased type holds a value class as its box,
/// whatever its carrier: a generic property (`val boxed: T?`) or a reference-array element.
pub(super) fn is_erased_reference_slot_read(expression: &IrExpr) -> bool {
    matches!(
        expression,
        IrExpr::PropertyRead { ty, .. } if ty.non_null().is_ty_param()
    ) || is_reference_array_element_read(expression)
}

/// Whether `expression` reads an element of a reference array. The slot holds a reference, so a
/// value class stored in it is its box even when its carrier is a primitive.
fn is_reference_array_element_read(expression: &IrExpr) -> bool {
    matches!(
        expression,
        IrExpr::Call { callee, .. } if matches!(
            &**callee,
            Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::ArrayGet { .. },
                ..
            }
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::types::type_name;

    #[test]
    fn descriptor_return_matches_the_interned_class_without_rendering() {
        let class = type_name("pkg/Foo$Bar");
        assert!(descriptor_returns_class("()Lpkg/Foo$Bar;", class));
        assert!(descriptor_returns_class("()[Lpkg/Foo$Bar;", class));
        assert!(!descriptor_returns_class("()I", class));
        assert!(!descriptor_returns_class("()Lpkg/Other;", class));
        assert!(!descriptor_returns_class("(Lpkg/Foo$Bar;)V", class));
        assert!(!descriptor_returns_class(
            "(Lpkg/Foo$Bar;)Lpkg/Other;",
            class
        ));
    }

    #[test]
    fn only_an_array_element_read_is_a_reference_array_element_read() {
        let element = Ty::nullable(Ty::obj("kotlin/Any"));
        let read = IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::array_get(),
                ret: element,
            }),
            dispatch_receiver: Some(0),
            args: vec![1],
        };
        assert!(is_reference_array_element_read(&read));
        assert!(!is_reference_array_element_read(&IrExpr::GetValue(0)));
    }
}
