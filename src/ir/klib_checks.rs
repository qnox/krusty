//! What kotlinc-native and kotlinc-wasm check where they check a value otherwise than the JVM.
//!
//! krusty reproduces each platform's kotlinc, so a type operation, an array literal or an array
//! read on Kotlin/Native or Kotlin/Wasm checks what that platform's kotlinc checks while the
//! reference profile has the [`Quirk`] that says so, and what the JVM checks once it is fixed.
//! Common lowering decides that once per operation, from the profile and the platforms each quirk
//! names ([`Quirk::platforms`]), and records it on the operation for each KLIB platform. A backend
//! realizes the recorded check and never asks the profile itself.

use super::{Callee, ExprId, IrExpr, IrFile, IrIntrinsic, IrTypeOp, TypeCheckRole};
use crate::kotlin_version::{KotlincPlatform, Quirk, ReferenceProfile};
use crate::types::{Ty, TyKind};

/// One fact for each KLIB platform: Kotlin/Native and Kotlin/Wasm, whose hosts agree on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct IrKlibChecks<T> {
    pub native: T,
    pub wasm: T,
}

impl IrKlibChecks<bool> {
    /// Where a compilation reproduces `quirk`.
    fn reproducing(profile: ReferenceProfile, quirk: Quirk) -> Self {
        let wasm = profile.has_on(quirk, KotlincPlatform::WasmJs);
        debug_assert_eq!(
            wasm,
            profile.has_on(quirk, KotlincPlatform::WasmWasi),
            "{quirk:?} is a quirk of one Wasm host only"
        );
        Self {
            native: profile.has_on(quirk, KotlincPlatform::Native),
            wasm,
        }
    }
}

/// The facts about a file that make a kotlinc with the matching defect fail to compile it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KotlincCrashFacts {
    /// Where the KLIB kotlinc fails compiling a call of a function whose type parameter has a
    /// primitive class bound after an interface bound
    /// ([`crate::kotlin_version::Quirk::PrimitiveBoundAfterInterfaceBoundCrashes`]).
    pub primitive_bound: IrKlibChecks<bool>,
    /// A counted loop negates a progression step whose type is a type parameter, which every
    /// kotlinc with the defect fails lowering
    /// ([`crate::kotlin_version::Quirk::NegatedTypeParameterStepCrashes`]).
    pub negated_type_parameter_step: bool,
    /// Whether the JVM compilation reproduces that loop lowering failure.
    pub jvm_step_negation: bool,
    /// Whether each KLIB compilation reproduces it.
    pub klib_step_negation: IrKlibChecks<bool>,
}

/// What a type operation checks on one platform beyond what its operator says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct IrTypeCheck {
    /// The function interface an `as` asks the value for: `FunctionN` for a function type, and for
    /// a suspend one its `SuspendFunctionN` where that platform's kotlinc asks for it
    /// ([`Quirk::SuspendFunctionCastChecksSuspendInterface`]), else the `FunctionN+1` the JVM
    /// erases it to. `None` for an operation or target that asks for none.
    pub function_interface: Option<TypeCheckRole>,
    /// Whether the `null` the operation rejects is a `ClassCastException` rather than a
    /// `NullPointerException` ([`Quirk::NullCastToNonNullTypeIsClassCast`]): a non-null `as`, or
    /// a generic declaration's result read at a non-null substitution, which then rejects `null`.
    pub null_is_class_cast: bool,
    /// Whether a non-null `as` to a type parameter accepts `null` unchecked, as kotlinc-wasm does
    /// ([`Quirk::NullCastToNonNullTypeParameterIsUnchecked`]); else it throws
    /// `NullPointerException`.
    pub null_passes_to_type_parameter: bool,
    /// Unboxing a value whose checked type is already the nullable primitive (`Int? as Int`).
    /// A wider reference (`Any? as Int`) stays [`NullablePrimitiveUnbox::Other`]. While
    /// [`Quirk::NullablePrimitiveUnboxTraps`] is reproduced the unbox reads through `null`;
    /// otherwise it throws `NullPointerException`.
    pub nullable_primitive_unbox: NullablePrimitiveUnbox,
}

/// What a cast that unboxes a nullable primitive does with `null`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NullablePrimitiveUnbox {
    /// This operation is not an unbox of a value already typed as that nullable primitive.
    #[default]
    Other,
    /// Read through `null`, so the program traps.
    Traps,
    /// Throw `NullPointerException`, then read the value out of its box.
    NullPointer,
}

impl IrFile {
    /// Record on every type operation, array literal and array read what each KLIB platform
    /// checks there. Runs once the file's operations and their checked types are final.
    pub fn record_klib_checks(&mut self) {
        let profile = self.reference;
        let spreads = IrKlibChecks::reproducing(profile, Quirk::ArrayLiteralReadsSpreadsWhenFilled);
        let null_cast = IrKlibChecks::reproducing(profile, Quirk::NullCastToNonNullTypeIsClassCast);
        let suspend_cast =
            IrKlibChecks::reproducing(profile, Quirk::SuspendFunctionCastChecksSuspendInterface);
        let unchecked_parameter_cast =
            IrKlibChecks::reproducing(profile, Quirk::NullCastToNonNullTypeParameterIsUnchecked);
        let unbox_traps = IrKlibChecks::reproducing(profile, Quirk::NullablePrimitiveUnboxTraps);
        self.kotlinc_crashes.primitive_bound = IrKlibChecks {
            native: profile.has_on(
                Quirk::PrimitiveBoundAfterInterfaceBoundCrashes,
                KotlincPlatform::Native,
            ),
            wasm: profile.has_on(
                Quirk::WasmPrimitiveBoundAfterInterfaceBoundIsInvalid,
                KotlincPlatform::WasmJs,
            ),
        };
        self.kotlinc_crashes.jvm_step_negation =
            profile.has_on(Quirk::NegatedTypeParameterStepCrashes, KotlincPlatform::Jvm);
        self.kotlinc_crashes.klib_step_negation =
            IrKlibChecks::reproducing(profile, Quirk::NegatedTypeParameterStepCrashes);
        self.null_receiver_is_unchecked =
            IrKlibChecks::reproducing(profile, Quirk::NullReceiverIsNotChecked);
        self.equality_receiver_is_unchecked =
            IrKlibChecks::reproducing(profile, Quirk::NativeEqualityReceiverIsNotChecked);
        for position in 0..self.exprs.len() {
            let id = position as ExprId;
            match &self.exprs[position] {
                IrExpr::TypeOp {
                    op,
                    arg,
                    type_operand,
                    erased,
                    ..
                } => {
                    let (op, arg, type_operand, erased) = (*op, *arg, *type_operand, *erased);
                    let to_type_parameter =
                        op == IrTypeOp::CastNonNull && type_operand.non_null().is_ty_param();
                    let unboxes = self.unboxes_nullable_primitive(arg, op, type_operand);
                    let primitive_unbox = |traps| match (unboxes, traps) {
                        (false, _) => NullablePrimitiveUnbox::Other,
                        (true, true) => NullablePrimitiveUnbox::Traps,
                        (true, false) => NullablePrimitiveUnbox::NullPointer,
                    };
                    let check =
                        |suspend_checked: bool,
                         null_is_class_cast: bool,
                         unchecked: bool,
                         nullable_primitive_unbox: NullablePrimitiveUnbox| {
                            IrTypeCheck {
                                function_interface: self.cast_function_interface(
                                    id,
                                    op,
                                    type_operand,
                                    suspend_checked,
                                ),
                                null_is_class_cast: null_is_class_cast
                                    && !to_type_parameter
                                    && self.rejects_null_as_class_cast(
                                        id,
                                        op,
                                        type_operand,
                                        erased,
                                    ),
                                null_passes_to_type_parameter: unchecked && to_type_parameter,
                                nullable_primitive_unbox,
                            }
                        };
                    let checks = IrKlibChecks {
                        native: check(
                            suspend_cast.native,
                            null_cast.native,
                            unchecked_parameter_cast.native,
                            primitive_unbox(unbox_traps.native),
                        ),
                        wasm: check(
                            suspend_cast.wasm,
                            null_cast.wasm,
                            unchecked_parameter_cast.wasm,
                            primitive_unbox(unbox_traps.wasm),
                        ),
                    };
                    if let IrExpr::TypeOp { klib, .. } = &mut self.exprs[position] {
                        *klib = checks;
                    }
                }
                IrExpr::Vararg { .. } => {
                    if let IrExpr::Vararg {
                        spreads_read_when_filled,
                        ..
                    } = &mut self.exprs[position]
                    {
                        *spreads_read_when_filled = spreads;
                    }
                }
                IrExpr::Call {
                    callee,
                    dispatch_receiver,
                    ..
                } if matches!(
                    **callee,
                    Callee::Intrinsic {
                        operation: IrIntrinsic::ArrayGet { .. },
                        ..
                    }
                ) =>
                {
                    let element_null_is_class_cast = dispatch_receiver
                        .and_then(|array| self.checked_type(array))
                        .map_or(IrKlibChecks::default(), |array| {
                            self.array_read_null_check(array)
                        });
                    if let IrExpr::Call { callee, .. } = &mut self.exprs[position] {
                        if let Callee::Intrinsic {
                            operation:
                                IrIntrinsic::ArrayGet {
                                    element_null_is_class_cast: read,
                                    ..
                                },
                            ..
                        } = &mut **callee
                        {
                            *read = element_null_is_class_cast;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Where a read of an element of `array` casts it to the array's element type, rejecting a
    /// `null` that an unchecked cast let into an array of a non-null type with
    /// `ClassCastException`, as kotlinc-wasm reads it ([`Quirk::NullCastToNonNullTypeIsClassCast`]).
    /// An [`IrIntrinsic::ArrayGet`] carries this; a target that realizes a dependency's `get` as
    /// the same read asks it here.
    pub fn array_read_null_check(&self, array: Ty) -> IrKlibChecks<bool> {
        let checked = array
            .non_null()
            .array_read_elem()
            .is_some_and(rejects_null_at);
        let null_cast =
            IrKlibChecks::reproducing(self.reference, Quirk::NullCastToNonNullTypeIsClassCast);
        IrKlibChecks {
            native: checked && null_cast.native,
            wasm: checked && null_cast.wasm,
        }
    }

    fn cast_function_interface(
        &self,
        id: ExprId,
        op: IrTypeOp,
        target: Ty,
        suspend_checked: bool,
    ) -> Option<TypeCheckRole> {
        match op {
            IrTypeOp::Cast | IrTypeOp::CastNonNull => {}
            IrTypeOp::ImplicitCoercion if self.declaration_result_coercions.contains(&id) => {
                return self.read_function_interface(target);
            }
            _ => return None,
        }
        match self.type_check_role(target)? {
            role @ TypeCheckRole::FunctionOfArity(_) => Some(role),
            role @ TypeCheckRole::SuspendFunctionOfArity(_) if suspend_checked => Some(role),
            TypeCheckRole::SuspendFunctionOfArity(arity) => {
                arity.checked_add(1).map(TypeCheckRole::FunctionOfArity)
            }
            TypeCheckRole::MutableCollection(_) => None,
        }
    }

    /// The function interface a read of an erased generic value at `ty` checks: a generic
    /// declaration's result coerced to its substitution, or a value written through an erased
    /// accessor. kotlinc-native checks the `FunctionN` of an ordinary function type there and
    /// nothing for a suspend one, which no explicit `as` asked for.
    pub fn read_function_interface(&self, ty: Ty) -> Option<TypeCheckRole> {
        match self.type_check_role(ty)? {
            role @ TypeCheckRole::FunctionOfArity(_) => Some(role),
            TypeCheckRole::SuspendFunctionOfArity(_) | TypeCheckRole::MutableCollection(_) => None,
        }
    }

    /// Whether `as` unboxes a value whose type is already the nullable form of `target`
    /// (`value as Int` for `value: Int?`). A wider reference (`Any? as Int`) is a checked cast.
    fn unboxes_nullable_primitive(&self, arg: ExprId, op: IrTypeOp, target: Ty) -> bool {
        op == IrTypeOp::CastNonNull
            && target.boxed_ref().is_some()
            && self
                .checked_type(arg)
                .is_some_and(|source| source.is_nullable() && source.non_null() == target)
    }

    /// Whether the operation `id` rejects a `null` operand at all: a non-null `as`, or the
    /// coercion of a generic declaration's result to its non-null substitution, which kotlinc-wasm
    /// casts as well.
    fn rejects_null_as_class_cast(
        &self,
        id: ExprId,
        op: IrTypeOp,
        target: Ty,
        erased: Option<Ty>,
    ) -> bool {
        match op {
            IrTypeOp::CastNonNull => true,
            IrTypeOp::ImplicitCoercion => {
                self.declaration_result_coercions.contains(&id)
                    && (rejects_null_at(target) || rejects_null_at_intersection(target, erased))
            }
            _ => false,
        }
    }
}

/// Whether a read at `ty` is cast to it: a non-null type that is no type parameter, which erases
/// to its bound, and no intersection, which has no single type to cast to.
fn rejects_null_at(ty: Ty) -> bool {
    !ty.is_nullable()
        && !ty.non_null().is_ty_param()
        && !matches!(ty.non_null().kind(), TyKind::Intersection(_))
}

/// Whether a read at the intersection `ty` is cast to the one type the checker selected for it,
/// as kotlinc-wasm erases the intersection: `erasure`, unless that is no type to cast to.
fn rejects_null_at_intersection(ty: Ty, erasure: Option<Ty>) -> bool {
    !ty.is_nullable()
        && matches!(ty.kind(), TyKind::Intersection(_))
        && erasure.is_some_and(|erasure| !erasure.is_semantic_top())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrConst;
    use crate::kotlin_version::{QuirkFixes, QuirkKind};
    use crate::types::{intern_fnsig, FnSig};

    fn function(params: Vec<Ty>, suspend: bool) -> Ty {
        Ty::from(TyKind::Fun(intern_fnsig(FnSig {
            params,
            ret: Ty::Int,
            context_count: 0,
            has_receiver: false,
            suspend,
            annotations: Vec::new(),
        })))
    }

    fn jvm_behavior() -> ReferenceProfile {
        ReferenceProfile::default().with_fixes(QuirkFixes::all(QuirkKind::PlatformBehavior))
    }

    /// The checks recorded on a type operation `op` of `target`, under `profile`.
    fn checks_of(profile: ReferenceProfile, op: IrTypeOp, target: Ty) -> IrKlibChecks<IrTypeCheck> {
        let mut ir = IrFile {
            reference: profile,
            ..IrFile::default()
        };
        let operand = ir.add_expr(IrExpr::Const(IrConst::Null));
        let cast = ir.add_expr(IrExpr::type_op(op, operand, target));
        ir.record_klib_checks();
        let IrExpr::TypeOp { klib, .. } = ir.expr(cast) else {
            panic!("a type operation stays a type operation");
        };
        *klib
    }

    #[test]
    fn a_non_null_cast_rejects_null_as_a_class_cast_only_on_wasm() {
        let checks = checks_of(
            ReferenceProfile::default(),
            IrTypeOp::CastNonNull,
            Ty::String,
        );
        assert_eq!(
            (
                checks.native.null_is_class_cast,
                checks.wasm.null_is_class_cast
            ),
            (false, true)
        );
        let fixed = checks_of(jvm_behavior(), IrTypeOp::CastNonNull, Ty::String);
        assert_eq!(fixed, IrKlibChecks::default());
        let nullable = checks_of(
            ReferenceProfile::default(),
            IrTypeOp::Cast,
            Ty::nullable(Ty::String),
        );
        assert_eq!(nullable, IrKlibChecks::default());
    }

    #[test]
    fn a_nullable_primitive_unbox_traps_only_while_wasm_reproduces_the_defect() {
        let record = |profile| {
            let mut ir = IrFile {
                reference: profile,
                ..IrFile::default()
            };
            let element = ir.add_expr(IrExpr::Const(IrConst::Null));
            ir.set_logical_type(element, Ty::nullable(Ty::Int));
            let unbox = ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, element, Ty::Int));
            let wider = ir.add_expr(IrExpr::Const(IrConst::Null));
            ir.set_logical_type(wider, Ty::nullable(Ty::obj("kotlin/Any")));
            let cast = ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, wider, Ty::Int));
            ir.record_klib_checks();
            [unbox, cast].map(|id| match ir.expr(id) {
                IrExpr::TypeOp { klib, .. } => (
                    klib.native.nullable_primitive_unbox,
                    klib.wasm.nullable_primitive_unbox,
                ),
                _ => panic!("a type operation stays a type operation"),
            })
        };
        assert_eq!(
            record(ReferenceProfile::default()),
            [
                (
                    NullablePrimitiveUnbox::NullPointer,
                    NullablePrimitiveUnbox::Traps
                ),
                (NullablePrimitiveUnbox::Other, NullablePrimitiveUnbox::Other),
            ]
        );
        let fixed = ReferenceProfile::default().with_fixes(QuirkFixes::all(QuirkKind::Defect));
        assert_eq!(
            record(fixed),
            [
                (
                    NullablePrimitiveUnbox::NullPointer,
                    NullablePrimitiveUnbox::NullPointer
                ),
                (NullablePrimitiveUnbox::Other, NullablePrimitiveUnbox::Other),
            ]
        );
    }

    #[test]
    fn a_suspend_function_cast_asks_for_its_interface_until_the_jvm_behavior_is_chosen() {
        let suspended = function(vec![Ty::Int], true);
        let checks = checks_of(ReferenceProfile::default(), IrTypeOp::Cast, suspended);
        let interface = Some(TypeCheckRole::SuspendFunctionOfArity(1));
        assert_eq!(
            (
                checks.native.function_interface,
                checks.wasm.function_interface
            ),
            (interface, interface)
        );
        // The JVM erases `suspend (Int) -> Int` to `Function2`.
        let fixed = checks_of(jvm_behavior(), IrTypeOp::Cast, suspended);
        let erased = Some(TypeCheckRole::FunctionOfArity(2));
        assert_eq!(
            (
                fixed.native.function_interface,
                fixed.wasm.function_interface
            ),
            (erased, erased)
        );
        let ordinary = checks_of(
            ReferenceProfile::default(),
            IrTypeOp::CastNonNull,
            function(vec![Ty::Int], false),
        );
        assert_eq!(
            ordinary.native.function_interface,
            Some(TypeCheckRole::FunctionOfArity(1))
        );
        let tested = checks_of(ReferenceProfile::default(), IrTypeOp::InstanceOf, suspended);
        assert_eq!(tested, IrKlibChecks::default());
    }

    #[test]
    fn a_generic_result_rejects_null_where_kotlinc_wasm_casts_it() {
        let record = |target: Ty| {
            let mut ir = IrFile::default();
            let operand = ir.add_expr(IrExpr::Const(IrConst::Null));
            let coercion =
                ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, target));
            let other = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, target));
            ir.declaration_result_coercions.insert(coercion);
            ir.record_klib_checks();
            [coercion, other].map(|id| match ir.expr(id) {
                IrExpr::TypeOp { klib, .. } => klib.wasm.null_is_class_cast,
                _ => panic!("a type operation stays a type operation"),
            })
        };
        assert_eq!(record(Ty::String), [true, false]);
        assert_eq!(record(Ty::nullable(Ty::String)), [false, false]);
        let bound = Ty::obj("kotlin/CharSequence");
        assert_eq!(record(Ty::ty_param("T", bound)), [false, false]);
        assert_eq!(
            record(Ty::intersection(&[bound, Ty::obj("kotlin/Comparable")])),
            [false, false]
        );
    }

    #[test]
    fn a_generic_result_of_an_intersection_rejects_null_at_the_type_the_checker_selected() {
        let intersection = Ty::intersection(&[Ty::Int, Ty::String]);
        let record = |erasure: Option<Ty>| {
            let mut ir = IrFile::default();
            let operand = ir.add_expr(IrExpr::Const(IrConst::Null));
            let coercion = ir.add_expr(
                IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, intersection)
                    .with_erased(erasure),
            );
            ir.declaration_result_coercions.insert(coercion);
            ir.record_klib_checks();
            match ir.expr(coercion) {
                IrExpr::TypeOp { klib, .. } => klib.wasm.null_is_class_cast,
                _ => panic!("a type operation stays a type operation"),
            }
        };
        assert!(record(Some(Ty::obj("kotlin/Comparable"))));
        assert!(!record(Some(Ty::obj("kotlin/Any"))));
        assert!(!record(None));
    }

    #[test]
    fn a_generic_result_checks_only_an_ordinary_function_interface() {
        let record = |target: Ty| {
            let mut ir = IrFile::default();
            let operand = ir.add_expr(IrExpr::Const(IrConst::Null));
            let coercion =
                ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, target));
            let other = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, target));
            ir.declaration_result_coercions.insert(coercion);
            ir.record_klib_checks();
            [coercion, other].map(|id| match ir.expr(id) {
                IrExpr::TypeOp { klib, .. } => {
                    (klib.native.function_interface, klib.wasm.function_interface)
                }
                _ => panic!("a type operation stays a type operation"),
            })
        };
        let read = Some(TypeCheckRole::FunctionOfArity(1));
        assert_eq!(
            record(function(vec![Ty::Int], false)),
            [(read, read), (None, None)]
        );
        assert_eq!(
            record(function(vec![Ty::Int], true)),
            [(None, None), (None, None)]
        );
        assert_eq!(record(Ty::String), [(None, None), (None, None)]);
    }

    #[test]
    fn an_array_literal_reads_its_spreads_when_filled_on_both_klib_platforms() {
        let record = |profile| {
            let mut ir = IrFile {
                reference: profile,
                ..IrFile::default()
            };
            let spread = ir.add_expr(IrExpr::Const(IrConst::Null));
            let literal = ir.add_expr(IrExpr::Vararg {
                array_type: Ty::obj("kotlin/IntArray"),
                spreads: vec![true],
                elements: vec![spread],
                spreads_read_when_filled: IrKlibChecks::default(),
            });
            ir.record_klib_checks();
            match ir.expr(literal) {
                IrExpr::Vararg {
                    spreads_read_when_filled,
                    ..
                } => *spreads_read_when_filled,
                _ => panic!("an array literal stays an array literal"),
            }
        };
        assert_eq!(
            record(ReferenceProfile::default()),
            IrKlibChecks {
                native: true,
                wasm: true
            }
        );
        assert_eq!(record(jvm_behavior()), IrKlibChecks::default());
    }

    #[test]
    fn a_null_receiver_goes_unchecked_on_both_klib_platforms_until_fixed() {
        let record = |profile| {
            let mut ir = IrFile {
                reference: profile,
                ..IrFile::default()
            };
            ir.record_klib_checks();
            ir.null_receiver_is_unchecked
        };
        assert_eq!(
            record(ReferenceProfile::default()),
            IrKlibChecks {
                native: true,
                wasm: true
            }
        );
        assert_eq!(record(jvm_behavior()), IrKlibChecks::default());
    }

    #[test]
    fn an_array_read_rejects_null_where_kotlinc_wasm_casts_the_element() {
        let record = |element: Ty| {
            let mut ir = IrFile::default();
            let array = ir.add_expr(IrExpr::Const(IrConst::Null));
            ir.set_logical_type(array, Ty::array(element));
            let index = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
            let read = ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Intrinsic {
                    operation: IrIntrinsic::array_get(),
                    ret: element,
                }),
                dispatch_receiver: Some(array),
                args: vec![index],
            });
            ir.record_klib_checks();
            match ir.expr(read) {
                IrExpr::Call { callee, .. } => match **callee {
                    Callee::Intrinsic {
                        operation:
                            IrIntrinsic::ArrayGet {
                                element_null_is_class_cast,
                                ..
                            },
                        ..
                    } => element_null_is_class_cast,
                    _ => panic!("an array read stays an array read"),
                },
                _ => panic!("an array read stays a call"),
            }
        };
        assert_eq!(
            record(Ty::String),
            IrKlibChecks {
                native: false,
                wasm: true
            }
        );
        assert_eq!(record(Ty::nullable(Ty::String)), IrKlibChecks::default());
    }
}
