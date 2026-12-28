//! Type operators: `is`, `!is`, `as` and the implicit casts a KLIB states explicitly.
//!
//! Each lowers to the type operation checked FIR lowering produces for the source form, where
//! that is one operation over the lowered operand, or to the shared shape of an `is` of a nullable
//! type or of an `as?`. A form checked FIR lowering settles without a test (`is Nothing`), or
//! derives from facts a KLIB does not carry (a platform type's implicit non-null assertion names
//! the call that produced the value) declines by its name.

use super::{mismatch, unsupported, BodyLowering, Lowered};
use crate::ir::{ExprId, IrExpr, IrTypeOp};
use crate::metadata::klib_ir::tree::{KlibIrExprId, KlibIrType, KlibIrTypeId, KlibIrTypeOperator};
use crate::metadata::klib_ir::KlibIrSymbolKind;
use crate::types::{Ty, TyKind};

use super::super::decline::KlibBodyDeclineReason;

impl BodyLowering<'_> {
    /// The type operator `operator` with the type operand `operand` applied to `argument`, typed
    /// `ty`. Checked types are recorded here, since an implicit cast that converts nothing adds no
    /// node of its own.
    pub(super) fn type_operator(
        &mut self,
        operator: KlibIrTypeOperator,
        operand: KlibIrTypeId,
        argument: KlibIrExprId,
        ty: Ty,
    ) -> Lowered<ExprId> {
        self.install_operand_interface(operand)?;
        let target = self.semantic(operand)?;
        let op = match operator {
            KlibIrTypeOperator::SamConversion => return self.sam_conversion(operand, argument, ty),
            KlibIrTypeOperator::ImplicitCast => return self.implicit_cast(target, argument, ty),
            KlibIrTypeOperator::SafeCast => return self.safe_cast(target, argument, ty),
            KlibIrTypeOperator::ImplicitCoercionToUnit => {
                return self.coercion_to_unit(target, argument, ty)
            }
            KlibIrTypeOperator::InstanceOf | KlibIrTypeOperator::NotInstanceOf => {
                if ty != Ty::Boolean {
                    return Err(mismatch("an `is` check is not typed `Boolean`"));
                }
                if target.is_nullable() {
                    return self.nullable_type_test(
                        operator == KlibIrTypeOperator::NotInstanceOf,
                        target,
                        argument,
                    );
                }
                if target.canonical_semantic() == Ty::Nothing {
                    return unsupported("an `is` check of `Nothing`");
                }
                if operator == KlibIrTypeOperator::InstanceOf {
                    IrTypeOp::InstanceOf
                } else {
                    IrTypeOp::NotInstanceOf
                }
            }
            KlibIrTypeOperator::Cast => {
                if ty != target {
                    return Err(mismatch("a cast is typed apart from its target"));
                }
                IrTypeOp::cast_to(target)
            }
            other => return unsupported(type_operator_name(other)),
        };
        let arg = self.expression(argument)?;
        if self.lowered_type(arg) == Ty::Unit {
            // Checked FIR lowering first gives a `Unit` operand a value of its own.
            return unsupported("a type operator on a `Unit` value");
        }
        let lowered = self.ir.add_expr(
            IrExpr::type_op(op, arg, target)
                .with_erased(
                    if op != IrTypeOp::InstanceOf && op != IrTypeOp::NotInstanceOf {
                        self.cast_erasure(target, false)?
                    } else {
                        None
                    },
                )
                .with_same_erased_upper_bound(
                    operator == KlibIrTypeOperator::Cast
                        && self
                            .linker
                            .same_erased_upper_bound(self.lowered_type(arg), target),
                ),
        );
        if operator == KlibIrTypeOperator::Cast {
            self.ir.written_casts.insert(lowered);
        }
        Ok(self.typed(lowered, ty))
    }

    /// `argument` evaluated for its effect, as a `Unit` value: the coercion kotlinc states where a
    /// value of another type stands for `Unit`, such as the result of a callable reference adapted
    /// to a function type that returns `Unit`. An operand that never completes stays itself.
    fn coercion_to_unit(&mut self, target: Ty, argument: KlibIrExprId, ty: Ty) -> Lowered<ExprId> {
        if target != Ty::Unit || ty != Ty::Unit {
            return Err(mismatch("a coercion to `Unit` is typed apart from `Unit`"));
        }
        let lowered = self.expression(argument)?;
        if self.lowered_type(lowered) == Ty::Nothing {
            return Ok(lowered);
        }
        let unit = self.ir.add_expr(IrExpr::UnitInstance);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![lowered],
            value: Some(unit),
        });
        Ok(self.typed(block, Ty::Unit))
    }

    /// What a cast to `target` checks when `target` is a type parameter, from the bounds this
    /// header declares for it ([`crate::ir::cast_erasure`]).
    fn cast_erasure(&self, target: Ty, safe_cast: bool) -> Lowered<Option<Ty>> {
        let parameters = self.header.type_parameters();
        crate::ir::cast_erasure(
            target,
            safe_cast,
            |ty| self.header.is_reified(ty),
            |name, _| {
                parameters
                    .declared_bounds(name.as_str())
                    .map(<[Ty]>::to_vec)
            },
            |owner| self.linker.is_interface(owner),
        )
    }

    /// Install the non-public interface `operand` names, if it names one, so the test or cast of
    /// it has a class to name and its supertypes are known to the narrowing it permits.
    fn install_operand_interface(&mut self, operand: KlibIrTypeId) -> Lowered<()> {
        let KlibIrType::Simple { classifier, .. } = self.arena.ty(operand) else {
            return Ok(());
        };
        if classifier.kind != KlibIrSymbolKind::Class
            || self.linker.local_class(&classifier.signature)?.is_none()
            || !self.linker.is_local_interface(&classifier.signature)
        {
            return Ok(());
        }
        self.linker
            .link_local_interface(self.ir, &classifier.signature)
    }

    /// `argument is target` (or `!is`) for a nullable `target`, through the test checked FIR
    /// lowering chooses for it ([`crate::ir::IrFile::nullable_target_type_test`]). This lowering owns only
    /// its own declines: a nullable type-parameter target names a reified parameter only in a
    /// declaration this lowering does not prepare, and a `Unit` operand has no value of its own.
    fn nullable_type_test(
        &mut self,
        negated: bool,
        target: Ty,
        argument: KlibIrExprId,
    ) -> Lowered<ExprId> {
        if target.non_null().is_ty_param() {
            return unsupported("an `is` check of a nullable type parameter");
        }
        let arg = self.expression(argument)?;
        let actual = self.lowered_type(arg);
        if actual == Ty::Unit {
            // Checked FIR lowering first gives a `Unit` operand a value of its own.
            return unsupported("a type operator on a `Unit` value");
        }
        let locals = &mut self.locals;
        let test = self
            .ir
            .nullable_target_type_test(negated, arg, actual, target, || locals.anonymous_slot());
        Ok(self.typed(test, Ty::Boolean))
    }

    /// `argument as? target`, typed `ty` (`target?`), through the guarded shape checked FIR
    /// lowering builds for the source form ([`crate::ir::IrFile::safe_cast`]).
    fn safe_cast(&mut self, target: Ty, argument: KlibIrExprId, ty: Ty) -> Lowered<ExprId> {
        if ty != Ty::nullable(target) {
            return Err(mismatch(
                "a safe cast is typed apart from its nullable target",
            ));
        }
        let arg = self.expression(argument)?;
        let actual = self.lowered_type(arg);
        let erased = self.cast_erasure(target, true)?;
        let shape = crate::ir::SafeCastShape {
            erased,
            same_erased_upper_bound: self.linker.same_erased_upper_bound(actual, target),
            reified_target: self.header.is_reified(target.non_null()),
        };
        let locals = &mut self.locals;
        let cast = self
            .ir
            .safe_cast(arg, actual, target, shape, || locals.anonymous_slot());
        Ok(self.typed(cast, ty))
    }

    /// An implicit cast to `target`. One to the value's own type converts nothing and adds no
    /// node, and neither does one of `null` to a nullable type. One to the value's nullable type
    /// is a widening checked FIR lowering marks as a coercion, and one to another supertype (by
    /// the calling compilation's subtyping) is the value itself, as in the source. An implicit
    /// cast of a reference to a subtype, or to another parameterization of its classifier, is a
    /// smart cast the declaring compilation proved, which checked FIR lowering lowers as a cast
    /// to a non-null reference type and as a coercion to a nullable or primitive one: a counted
    /// loop's inlined `Any?` element read back as `Int` is such a coercion. An implicit cast can
    /// also remove nullability while widening to a supertype of the non-null value. One of a
    /// primitive value from its nullable type is a coercion. One to another application of a
    /// supertype classifier of it is the upcast to the classifier. Any other implicit cast
    /// declines.
    fn implicit_cast(&mut self, target: Ty, argument: KlibIrExprId, ty: Ty) -> Lowered<ExprId> {
        if target != ty {
            return Err(mismatch("an implicit cast is typed apart from its target"));
        }
        if let Some(proven) = self.null_proven_receiver(argument, target)? {
            return Ok(proven);
        }
        let arg = self.expression(argument)?;
        if let Some(cast) = self.cast_between_primitives(arg, target, ty) {
            return Ok(cast);
        }
        self.implicit_cast_of(arg, target, ty)
    }

    /// An implicit cast of a primitive value to another primitive. Kotlin has no conversion
    /// between two primitives, so the cast proves the value is the other type from a test the
    /// declaring compilation made: an inline expansion for `T = Float` keeps the branch `is
    /// Double -> -(value as Double)` of the generic body, which its serialized copy types as an
    /// implicit cast of the `Float` to `Double`. The branch cannot run, and the cast reads the
    /// value as `Any?` and checks it at the target, as the cast of a `T` it came from does.
    fn cast_between_primitives(&mut self, arg: ExprId, target: Ty, ty: Ty) -> Option<ExprId> {
        let actual = self.lowered_type(arg);
        if actual.is_reference() || target.is_reference() || actual == target {
            return None;
        }
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let boxed = self.coercion(arg, any);
        let cast = self
            .ir
            .add_expr(IrExpr::type_op(IrTypeOp::Cast, boxed, target));
        Some(self.typed(cast, ty))
    }

    /// The lowered `arg` implicitly cast to `target`, typed `ty`; see [`Self::implicit_cast`].
    pub(super) fn implicit_cast_of(&mut self, arg: ExprId, target: Ty, ty: Ty) -> Lowered<ExprId> {
        let actual = self.lowered_type(arg);
        if super::is_value_of(actual, target) {
            return Ok(arg);
        }
        if let Some(widened) = self.nullable_widening(arg, actual, target) {
            return Ok(widened);
        }
        if let Some(upcast) = self.upcast(arg, actual, target) {
            return Ok(upcast);
        }
        let to_non_null = actual.is_nullable()
            && !target.is_nullable()
            && (actual.non_null() == target || self.is_supertype_of(target, actual.non_null()));
        let op = if to_non_null {
            IrTypeOp::smart_cast(target)
        } else if actual.is_reference() && self.narrows(actual, target) {
            // A type parameter is no classifier to check: an inline expansion keeps the
            // declaration's parameter here while the call's substitution types the result, which a
            // coercion reads the value at and a checked cast to the parameter would leave erased.
            if target.is_reference() && !target.is_nullable() && !Self::is_type_parameter(target) {
                IrTypeOp::Cast
            } else {
                IrTypeOp::ImplicitCoercion
            }
        } else {
            return self
                .retyped_supertype_arguments(arg, actual, target)
                .ok_or(KlibBodyDeclineReason::ImplicitConversion);
        };
        let cast = self.ir.add_expr(
            IrExpr::type_op(op, arg, target).with_same_erased_upper_bound(
                op == IrTypeOp::Cast && self.linker.same_erased_upper_bound(actual, target),
            ),
        );
        Ok(self.typed(cast, ty))
    }
}

impl BodyLowering<'_> {
    /// `value`, lowered from `id`, used where `expected` is although its type is not a subtype of
    /// `expected`. That is a conversion the body must state, except for a value whose KLIB type is
    /// a type parameter no declaration of this body's arena declares, which reads as its erasure
    /// ([`super::super::foreign_type_parameters`]): kotlinc-native adapts each use of such a value
    /// to the type the use expects (Autoboxing's `useAs`), the implicit cast a Kotlin 2.4.21
    /// producer serializes there itself. A generated atomicfu `update` passes the `Any?` its field
    /// intrinsic reads to its `(Long) -> Long` action.
    pub(super) fn erased_use(
        &mut self,
        id: KlibIrExprId,
        value: ExprId,
        expected: Ty,
    ) -> Lowered<ExprId> {
        if self.same_class_at_other_arguments(value, expected) {
            let coerced =
                self.ir
                    .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, expected));
            return Ok(self.typed(coerced, expected));
        }
        if !self.reads_foreign_type_parameter(id)
            && !self.function_class_used_as_function_type(value, expected)
            && !self.nullable_read_of_expected(value, expected)
        {
            return Err(KlibBodyDeclineReason::ImplicitConversion);
        }
        self.implicit_cast_of(value, expected, expected)
    }

    /// Whether `value` is of the type `expected` names at other type arguments. A producer plugin
    /// types a rewritten value by its erased use (an atomicfu property reference is a
    /// `KMutableProperty0<Any?>`, a segment a `SegmentOrClosed<Segment<*>>`), and kotlinc-native
    /// passes it on unchanged: a class's representation does not depend on its type arguments.
    fn same_class_at_other_arguments(&self, value: ExprId, expected: Ty) -> bool {
        super::super::type_evidence::differs_only_in_type_arguments(
            self.lowered_type(value),
            expected,
        )
    }

    /// Whether `value` is an instance of a function class used as the function type `expected`
    /// of the same arity and suspendness, such as a class implementing `Function2<A, B, Any?>` used as
    /// `(A, B) -> Unit`. A producer plugin that builds the function through a call serializes the
    /// use without its cast, and the result type argument the class applies differs from the one
    /// the use states, which no runtime carrier tells apart.
    fn function_class_used_as_function_type(&self, value: ExprId, expected: Ty) -> bool {
        matches!(expected.non_null().kind(), TyKind::Fun(_))
            && self.is_supertype_of(Self::star_projected(expected), self.lowered_type(value))
    }

    /// Whether `value` is the nullable `expected?` used where `expected` is wanted, of a class held
    /// as a reference on every target. A producer plugin that rewrites a body (Compose reassigns its
    /// `$composer` parameter from `startRestartGroup`) serializes the use without a cast;
    /// kotlinc-native passes the reference on unchecked, so the use reads as a smart cast.
    fn nullable_read_of_expected(&self, value: ExprId, expected: Ty) -> bool {
        let actual = self.lowered_type(value);
        actual.is_nullable()
            && !expected.is_nullable()
            && actual.non_null() == expected
            && self.linker.held_as_reference(expected)
    }

    /// Whether the KLIB type of `id` is another declaration's type parameter, which this body
    /// binds to its erasure.
    fn reads_foreign_type_parameter(&self, id: KlibIrExprId) -> bool {
        let Some(ty) = self.arena.expr(id).ty else {
            return false;
        };
        let KlibIrType::Simple { classifier, .. } = self.arena.ty(ty) else {
            return false;
        };
        self.types.binds_erasure(classifier)
    }

    /// Whether `ty` names a type parameter, including `T & Any`.
    pub(super) fn is_type_parameter(ty: Ty) -> bool {
        match ty.non_null().kind() {
            TyKind::TyParam(..) => true,
            TyKind::DefinitelyNotNull(inner) => inner.is_ty_param(),
            _ => false,
        }
    }

    /// Whether a smart cast of a value of `actual` to `target` narrows it: `target` is a subtype
    /// of `actual`, of `actual`'s classifier at any type arguments (`Collection<*>` after
    /// `this is Collection<*>` on an `Iterable<T>`), or names the same classifier at other type
    /// arguments. A value of a type parameter narrows to any type, and a reference also narrows to
    /// a type parameter: its instantiation can be any subtype of its bounds (as in
    /// `if (value is T) value`). So does a value of a function type, an interface any class can
    /// implement besides its own supertypes (`this is BaseContinuationImpl` on a
    /// `suspend () -> T`), and a value of a class type cast to an interface. A value of an
    /// anonymous or local class this body lowered narrows as a value of one of its supertypes
    /// does: a prepared copy types the object an inlined call expanded with the erasure of the
    /// inline function's type parameters (`Sequence<Any?>` for `Sequence { }`), which the
    /// call's result then casts back to its declared type (`Sequence<T>`).
    fn narrows(&self, actual: Ty, target: Ty) -> bool {
        if Self::is_type_parameter(actual)
            || Self::is_type_parameter(target)
            || matches!(actual.non_null().kind(), TyKind::Fun(..))
        {
            return true;
        }
        let classifier = |ty: Ty| match ty.non_null().kind() {
            TyKind::Obj(name, _) => Some(name),
            _ => None,
        };
        let parameters = self.header.type_parameters();
        // Every type is a subtype of `Any?`, and of `Any` once its nullability is dropped: a
        // type test on a value read at the root type narrows it to any type, a primitive included.
        (actual.non_null() == Ty::obj_name(crate::types::wk::any()) && !target.is_nullable())
            || self.linker.is_subtype(parameters, target, actual)
            // Any class can implement an interface besides its own supertypes, so a value of a
            // class type narrows to every interface: `this is CachedNames` on a
            // `SerialDescriptor` smart casts it to the unrelated interface.
            || (classifier(actual).is_some()
                && classifier(target)
                    .is_some_and(|name| self.linker.is_interface(name).unwrap_or(false)))
            || classifier(actual).is_some_and(|name| {
                classifier(target) == Some(name)
                    || self
                        .linker
                        .is_subtype(parameters, target, Self::star_projected(actual))
            })
            || self.local_class(actual).is_some_and(|class| {
                class
                    .supertypes
                    .iter()
                    .any(|supertype| self.narrows(*supertype, target))
            })
    }

    /// `arg`, of the type `actual`, as a value of `target`, a type of one of its supertype
    /// classifiers that applies other type arguments than `actual`'s hierarchy does: the cast
    /// the declaring compilation proved (`Int` as `Comparable<Any?>`, a use of the contravariant
    /// `Comparable` through a wider argument). The cast keeps the target's checked type even
    /// when the applied arguments use the same runtime carrier. The representation coercion also
    /// accounts for boxing or unboxing if the carrier changes.
    fn retyped_supertype_arguments(
        &mut self,
        arg: ExprId,
        actual: Ty,
        target: Ty,
    ) -> Option<ExprId> {
        let supertype = Self::star_projected(target);
        if !self.is_supertype_of(supertype, actual) {
            return None;
        }
        let coerced = self.coercion(arg, target);
        Some(self.typed(coerced, target))
    }

    /// `ty`'s classifier with every type argument a star projection.
    fn star_projected(ty: Ty) -> Ty {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        // A function type stands for the function classifier it is an instance of.
        let classifier =
            crate::libraries::function_classifiers::supertype_classifier(ty.non_null());
        let TyKind::Obj(name, arguments) = classifier.kind() else {
            return ty;
        };
        let stars = arguments
            .iter()
            .map(|_| Ty::star_projection(any))
            .collect::<Vec<_>>();
        Ty::obj_args_name(name, &stars)
    }

    /// `value`, of the non-null type `actual`, widened to its nullable type `target`: a coercion
    /// checked FIR lowering places for the target to represent, typed `target`. `None` for any other pair.
    pub(super) fn nullable_widening(
        &mut self,
        value: ExprId,
        actual: Ty,
        target: Ty,
    ) -> Option<ExprId> {
        if actual.is_nullable() || target != Ty::nullable(actual) {
            return None;
        }
        let widened = self.coercion(value, target);
        Some(self.typed(widened, target))
    }
}

fn type_operator_name(operator: KlibIrTypeOperator) -> &'static str {
    match operator {
        KlibIrTypeOperator::Cast => "a cast",
        KlibIrTypeOperator::ImplicitCast => "an implicit cast",
        KlibIrTypeOperator::ImplicitNotNull => "an implicit non-null assertion",
        KlibIrTypeOperator::ImplicitCoercionToUnit => "an implicit coercion to `Unit`",
        KlibIrTypeOperator::ImplicitIntegerCoercion => "an implicit integer coercion",
        KlibIrTypeOperator::SafeCast => "a safe cast",
        KlibIrTypeOperator::InstanceOf => "an `is` check",
        KlibIrTypeOperator::NotInstanceOf => "an `!is` check",
        KlibIrTypeOperator::SamConversion => "a SAM conversion",
        KlibIrTypeOperator::ImplicitDynamicCast => "an implicit dynamic cast",
        KlibIrTypeOperator::ReinterpretCast => "a reinterpreting cast",
    }
}
