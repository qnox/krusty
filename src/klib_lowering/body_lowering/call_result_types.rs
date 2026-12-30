//! The type a serialized call has.
//!
//! A call's type is its callee's result type with the call's type arguments substituted. A
//! producer may serialize the result type unsubstituted instead: atomicfu's Native transformation
//! in KLIBs produced before Kotlin 2.4 types its field intrinsic calls by the intrinsic's own `T`
//! and its generated copies of inline functions by their own formals (`SegmentOrClosed<S>`), as
//! kotlinx-coroutines' published KLIBs show. Such a call is typed by those parameters' arguments,
//! which is the type a later producer serializes.

use super::{mismatch, BodyLowering, Lowered};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrMemberAccess, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::{CaptureId, Ty, TyKind, TypeName, TypeVariance};

/// A serialized result must agree with the applied result. A legacy atomic read erases the
/// receiver's class arguments, so it can also carry a written formal at its bound when the
/// callee itself declares the result as one of those class formals.
pub(super) fn checked_call_result(
    declared: Ty,
    erased_receiver_formals: &[String],
    applied: Ty,
    approximated: Option<Ty>,
    serialized: Ty,
    same_type: impl Fn(Ty, Ty) -> bool,
    variance: &dyn Fn(TypeName, usize) -> TypeVariance,
) -> Lowered<Ty> {
    let erased_class_formal = match declared.kind() {
        TyKind::TyParam(formal, _) => erased_receiver_formals
            .iter()
            .any(|identity| identity == formal.as_str()),
        _ => false,
    };
    if written_at_the_top_type(declared, applied, serialized) {
        return Ok(applied);
    }
    if (erased_class_formal
        && matches!(serialized.kind(), TyKind::TyParam(_, bound) if bound == applied))
        || same_type(applied, serialized)
        || approximated.is_some_and(|approximated| same_type(approximated, serialized))
        || writes_formal_arguments_as_one_representation(
            declared, applied, serialized, &same_type, variance,
        )
    {
        Ok(serialized)
    } else {
        Err(mismatch("a call is typed apart from its callee's result"))
    }
}

/// Whether a result the callee declares as a type parameter (`CopyableThrowable<T>.createCopy():
/// T?`) is serialized as the top type of its nullability. A call over a star-projected receiver
/// (`CopyableThrowable<*>`) is typed by the capture of that star, which a self-bounded parameter
/// (`T : CopyableThrowable<T>`) approximates to `Any?` in the producer's serialization although the
/// applied type is the bound's own face. `Any?` admits every instantiation, so it admits the applied
/// result, and the call keeps the applied type.
fn written_at_the_top_type(declared: Ty, applied: Ty, serialized: Ty) -> bool {
    matches!(declared.non_null().kind(), TyKind::TyParam(..))
        && applied.is_nullable() == serialized.is_nullable()
        && serialized.non_null() == Ty::obj("kotlin/Any")
}

/// The type of a call the KLIB serializes at `serialized` whose callee's checked result is
/// `applied`: the applied one where the serialization is only the top type of the same
/// nullability, which [`checked_call_result`] accepts for a type-parameter result.
pub(super) fn narrowed_top_result(serialized: Ty, applied: Ty) -> Ty {
    if applied.is_nullable() == serialized.is_nullable()
        && serialized.non_null() == Ty::obj("kotlin/Any")
    {
        applied
    } else {
        serialized
    }
}

/// Whether `serialized` is `applied` with the arguments that the callee's own declaration leaves
/// to a type parameter written as the representation a producer emits for them. A call's
/// declared result says which arguments those are, so another callee's result never matches:
///
/// - an argument the declaration spells as a nullable type parameter (`arrayOfNulls<T>(n)`
///   answers `Array<T?>`) may be serialized without the `?` the call's type argument carries,
///   as the inlined `Array(n) { ... }` constructor does once its elements are stored;
/// - an argument the declaration spells as a type parameter may be serialized projected out
///   (`getContextual<T>(KClass<T>)` answers `KSerializer<T>?`, which a star-captured `KClass<*>`
///   argument leaves as the `KSerializer<out Any>?` of the producer);
/// - an argument the declaration spells as a nullable type parameter (`val <T : Any>
///   KSerializer<T>.nullable: KSerializer<T?>`) may be serialized as `in Nothing?`, the
///   approximation of the capture of an out-projected receiver (`KSerializer<out Any>`);
/// - an argument may be serialized as a star, whatever the declaration spells and the call applies
///   (the serialization plugin's `serializer(vararg)` is declared `KSerializer<*>`, and the
///   plugin types the call it synthesizes to a serializer such as `JsonNull.serializer()` by the
///   star-projected `KSerializer`): a star projection is a supertype of every instantiation, so
///   the serialized call type still admits the applied result.
///
/// Each argument is compared on its own with `same_type`; a nested argument is never tolerated.
fn writes_formal_arguments_as_one_representation(
    declared: Ty,
    applied: Ty,
    serialized: Ty,
    same_type: &impl Fn(Ty, Ty) -> bool,
    variance: &dyn Fn(TypeName, usize) -> TypeVariance,
) -> bool {
    if applied.is_nullable() != serialized.is_nullable() {
        return false;
    }
    let (
        TyKind::Obj(declared_name, declared_arguments),
        TyKind::Obj(applied_name, applied_arguments),
        TyKind::Obj(name, arguments),
    ) = (
        declared.non_null().kind(),
        applied.non_null().kind(),
        serialized.non_null().kind(),
    )
    else {
        return false;
    };
    applied_name == name
        && declared_name == name
        && declared_arguments.len() == arguments.len()
        && applied_arguments.len() == arguments.len()
        && declared_arguments
            .iter()
            .zip(applied_arguments.iter())
            .zip(arguments.iter())
            .enumerate()
            .all(|(index, ((&declared, &applied), &serialized))| {
                same_type(applied, serialized)
                    || match (declared.kind(), serialized.kind()) {
                        // The capture of an out-projected receiver argument, spelled `T?` by the
                        // declaration, is serialized as the shared approximation of that capture
                        // in this classifier's slot.
                        (TyKind::Nullable(inner), TyKind::InProjection(_))
                            if matches!(inner.kind(), TyKind::TyParam(..)) =>
                        {
                            applied.is_nullable()
                                && approximated_nullable_capture(
                                    name,
                                    applied_arguments.as_slice(),
                                    index,
                                    inner,
                                    variance,
                                ) == Some(serialized)
                        }
                        (TyKind::Nullable(inner), _)
                            if matches!(inner.kind(), TyKind::TyParam(..)) =>
                        {
                            applied.is_nullable() && same_type(applied.non_null(), serialized)
                        }
                        (TyKind::TyParam(..), TyKind::OutProjection(inner)) => {
                            same_type(applied, inner)
                        }
                        (TyKind::Fun(_), TyKind::OutProjection(inner)) => {
                            approximates_starred_function(applied, inner, &same_type)
                        }
                        (_, TyKind::StarProjection(_)) => true,
                        _ => false,
                    }
            })
}

/// Whether `serialized` is the approximation of the function type `applied`, an argument the call
/// applies over a receiver whose own arguments are stars: each parameter that mentions such a
/// star is a capture in a contravariant position, which the approximation reads as `Nothing` (or
/// leaves a star), and the whole argument is projected out. A parameter without a star is
/// serialized as it is, and so is the result.
fn approximates_starred_function(
    applied: Ty,
    serialized: Ty,
    same_type: &impl Fn(Ty, Ty) -> bool,
) -> bool {
    let (TyKind::Fun(applied), TyKind::Fun(serialized)) = (applied.kind(), serialized.kind())
    else {
        return false;
    };
    applied.params.len() == serialized.params.len()
        && applied.context_count == serialized.context_count
        && applied.has_receiver == serialized.has_receiver
        && applied.suspend == serialized.suspend
        && same_type(applied.ret, serialized.ret)
        && applied
            .params
            .iter()
            .zip(serialized.params.iter())
            .all(|(&applied, &serialized)| {
                same_type(applied, serialized)
                    || (applied.mentions_projection()
                        && (serialized == Ty::Nothing
                            || matches!(serialized.kind(), TyKind::StarProjection(_))))
            })
}

/// The argument at `index` of the result `owner<..., T?, ...>` over a receiver whose argument there
/// is projected out, as a library's signature text writes it in that classifier's slot. The
/// receiver argument's capture stands for the type parameter `formal` that `applied`, the argument
/// the call applies to `T?`, was solved from.
fn approximated_nullable_capture(
    owner: TypeName,
    applied_arguments: &[Ty],
    index: usize,
    formal: Ty,
    variance: &dyn Fn(TypeName, usize) -> TypeVariance,
) -> Option<Ty> {
    let capture = Ty::captured(
        CaptureId(0),
        Ty::out_projection(applied_arguments.get(index)?.non_null()),
        formal.ty_param_bound()?,
    );
    // An invariant formal holding the nullable form of a capture of `out X` admits exactly what
    // the capture admits, which is nothing but null: kotlinc writes it `in Nothing?` in a
    // library's signature text, not the `out Any?` its upper bound would read as. That is the
    // answer for a library body's call result only; the frontend types the same shape by the
    // shared approximation, which `kotlinc` keeps for source.
    if variance(owner, index) == TypeVariance::Invariant {
        return Some(Ty::in_projection(Ty::nullable(Ty::Nothing)));
    }
    let mut arguments = applied_arguments.to_vec();
    arguments[index] = Ty::nullable(capture);
    let approximated =
        Ty::obj_args_name(owner, &arguments).approximate_result_captures_with(variance);
    match approximated.kind() {
        TyKind::Obj(_, arguments) => arguments.get(index).copied(),
        _ => None,
    }
}

/// Whether `ty` names, at any depth, a type parameter of the declaration `callee`.
fn names_formal_of(arena: &KlibIrArena, ty: KlibIrTypeId, callee: &KlibPublicIdSignature) -> bool {
    let KlibIrType::Simple {
        classifier,
        arguments,
        ..
    } = arena.ty(ty)
    else {
        return false;
    };
    matches!(&classifier.signature, KlibIrSignature::TypeParameter { owner, .. } if owner == callee)
        || arguments.iter().any(|argument| match argument {
            KlibIrTypeArgument::Type { ty, .. } => names_formal_of(arena, *ty, callee),
            KlibIrTypeArgument::Star => false,
        })
}

impl BodyLowering<'_> {
    /// The semantic type of a call of `access` serialized with the type `ty`. Each type parameter
    /// of the callee that `ty` names, and that the body does not declare itself, is read as the
    /// argument the call applies to it, as the substituted type is; every other type is read as
    /// serialized.
    pub(super) fn call_result_semantic(
        &self,
        arena: &KlibIrArena,
        ty: KlibIrTypeId,
        access: &KlibIrMemberAccess,
    ) -> Lowered<Ty> {
        let KlibIrSignature::Public(callee) = &access.symbol.signature else {
            return self.semantic(ty);
        };
        if !names_formal_of(arena, ty, callee) {
            return self.semantic(ty);
        }
        let mut types = self.types.clone();
        for (index, argument) in access.type_arguments.iter().enumerate() {
            let (Some(argument), Ok(index)) = (argument, u32::try_from(index)) else {
                continue;
            };
            let formal = KlibIrSymbol {
                kind: KlibIrSymbolKind::TypeParameter,
                signature: KlibIrSignature::TypeParameter {
                    owner: callee.clone(),
                    index,
                },
            };
            // A formal the body declares is the argument's own name for it: a call of the body
            // itself names its formals unchanged, and the argument is already in terms of them.
            if types.binds(&formal) && !types.binds_erasure(&formal) {
                continue;
            }
            types.bind(&formal, self.semantic(*argument)?);
        }
        super::super::klib_types::semantic_type_in(arena, &types, ty, &|signature| {
            self.linker.local_class(signature)
        })
    }
}

#[cfg(test)]
mod tests {
    fn invariant(_: TypeName, _: usize) -> TypeVariance {
        TypeVariance::Invariant
    }

    use super::*;
    use crate::klib_lowering::KlibBodyDeclineReason;

    #[test]
    fn an_erased_receiver_can_only_represent_its_declared_class_formal() {
        let class_formals = ["fixture.Cell.E".to_owned()];
        let class_formal = Ty::ty_param(&class_formals[0], Ty::String);
        let method_formal = Ty::ty_param("fixture.Cell.read.E", Ty::String);
        let caller_formal = Ty::ty_param("fixture.Holder.E", Ty::String);
        let exact_type = |left, right| left == right;

        assert_eq!(
            checked_call_result(
                class_formal,
                &class_formals,
                Ty::String,
                None,
                caller_formal,
                exact_type,
                &invariant,
            ),
            Ok(caller_formal),
        );
        let disagreement = Err(KlibBodyDeclineReason::SignatureMismatch(
            "a call is typed apart from its callee's result".to_owned(),
        ));
        for declared in [Ty::String, method_formal] {
            assert_eq!(
                checked_call_result(
                    declared,
                    &class_formals,
                    Ty::String,
                    None,
                    caller_formal,
                    exact_type,
                    &invariant,
                ),
                disagreement,
            );
        }
        assert_eq!(
            checked_call_result(
                class_formal,
                &[],
                Ty::String,
                None,
                caller_formal,
                exact_type,
                &invariant
            ),
            disagreement,
        );
        assert_eq!(
            checked_call_result(
                class_formal,
                &class_formals,
                Ty::Int,
                None,
                caller_formal,
                exact_type,
                &invariant,
            ),
            disagreement,
        );
        assert_eq!(
            checked_call_result(
                Ty::String,
                &class_formals,
                Ty::String,
                None,
                Ty::String,
                exact_type,
                &invariant,
            ),
            Ok(Ty::String),
        );
    }

    #[test]
    fn a_call_may_write_its_formal_arguments_as_the_same_representation() {
        let exact_type = |left, right| left == right;
        let result = |declared: Ty, applied: Ty, serialized: Ty| {
            checked_call_result(
                declared,
                &[],
                applied,
                None,
                serialized,
                exact_type,
                &invariant,
            )
        };
        let disagreement = Err(KlibBodyDeclineReason::SignatureMismatch(
            "a call is typed apart from its callee's result".to_owned(),
        ));
        let any = Ty::obj("kotlin/Any");
        let formal = Ty::ty_param("T", any);
        let array = |argument| Ty::obj_args("kotlin/Array", &[argument]);
        // `arrayOfNulls<String>` is declared `Array<T?>`, answers `Array<String?>`, and is
        // serialized as `Array<String>`.
        let declared = array(Ty::nullable(formal));
        let nullable_elements = array(Ty::nullable(Ty::String));
        let elements = array(Ty::String);
        assert_eq!(result(declared, nullable_elements, elements), Ok(elements));
        assert_eq!(
            result(declared, elements, nullable_elements),
            disagreement,
            "the reverse direction"
        );
        assert_eq!(
            result(declared, array(Ty::Int), elements),
            disagreement,
            "another element type"
        );
        assert_eq!(
            result(declared, nullable_elements, Ty::nullable(elements)),
            disagreement,
            "a dropped outer `?`"
        );
        // An unrelated callee declares `List<T>`: its `String?` argument is not `String`.
        let list = |argument| Ty::obj_args("kotlin/collections/List", &[argument]);
        assert_eq!(
            result(
                list(formal),
                list(Ty::nullable(Ty::String)),
                list(Ty::String)
            ),
            disagreement
        );
        // A nested argument is compared whole.
        assert_eq!(
            result(
                array(Ty::nullable(formal)),
                array(array(Ty::nullable(Ty::String))),
                array(array(Ty::String)),
            ),
            disagreement
        );
        // A star-captured argument leaves the serialized result projected out.
        let serializer = |argument| Ty::nullable(Ty::obj_args("fixture/Serializer", &[argument]));
        let declared = serializer(formal);
        let applied = serializer(any);
        let projected = serializer(Ty::out_projection(any));
        assert_eq!(result(declared, applied, projected), Ok(projected));
        assert_eq!(
            result(declared, applied, projected.non_null()),
            disagreement,
            "a nullable result stays nullable"
        );
        assert_eq!(
            result(declared, serializer(Ty::String), projected),
            disagreement,
            "another argument under the projection"
        );
        assert_eq!(
            result(declared, projected, applied),
            disagreement,
            "the reverse direction"
        );
        assert_eq!(
            result(
                serializer(Ty::String),
                serializer(Ty::String),
                serializer(Ty::out_projection(Ty::String))
            ),
            disagreement,
            "a declared concrete argument is never projected"
        );
        assert_eq!(
            result(declared, applied, serializer(Ty::in_projection(any))),
            disagreement,
            "`in` is not `out`"
        );
        assert_eq!(
            result(declared, applied, serializer(Ty::star_projection(any))),
            Ok(serializer(Ty::star_projection(any))),
            "a star admits the applied argument"
        );
    }

    #[test]
    fn a_call_declared_starred_may_be_serialized_starred_argument_by_argument() {
        let exact_type = |left, right| left == right;
        let result = |declared: Ty, applied: Ty, serialized: Ty| {
            checked_call_result(
                declared,
                &[],
                applied,
                None,
                serialized,
                exact_type,
                &invariant,
            )
        };
        let disagreement = Err(KlibBodyDeclineReason::SignatureMismatch(
            "a call is typed apart from its callee's result".to_owned(),
        ));
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let star = Ty::star_projection(any);
        let serializer = |argument| Ty::obj_args("fixture/Serializer", &[argument]);
        // `serializer(vararg)` is declared `Serializer<*>`; the object's own serializer is applied.
        let declared = serializer(star);
        assert_eq!(
            result(declared, serializer(Ty::String), declared),
            Ok(declared)
        );
        assert_eq!(
            result(declared, serializer(Ty::String), serializer(Ty::String)),
            Ok(serializer(Ty::String)),
            "an exactly written result is as before"
        );
        assert_eq!(
            result(declared, serializer(Ty::String), serializer(Ty::Int)),
            disagreement,
            "another argument is not the star"
        );
        // A nullable result stays nullable, in either direction.
        assert_eq!(
            result(
                Ty::nullable(declared),
                Ty::nullable(serializer(Ty::String)),
                Ty::nullable(declared)
            ),
            Ok(Ty::nullable(declared))
        );
        assert_eq!(
            result(
                Ty::nullable(declared),
                Ty::nullable(serializer(Ty::String)),
                declared
            ),
            disagreement
        );
        assert_eq!(
            result(declared, serializer(Ty::String), Ty::nullable(declared)),
            disagreement
        );
        // The serialization plugin types the call it synthesizes by the star-projected serializer
        // although its callee declares the argument concretely
        // (`JsonNull.serializer(vararg)` calls `JsonNull.serializer(): KSerializer<JsonNull>`).
        assert_eq!(
            result(serializer(Ty::String), serializer(Ty::String), declared),
            Ok(declared)
        );
        // Each argument is its own: `Pair<String, Int>` is `Pair<*, Int>` where the callee declares
        // the first argument starred, and not `Pair<*, Long>`.
        let pair = |first, second| Ty::obj_args("fixture/Pair", &[first, second]);
        let declared = pair(star, Ty::Int);
        assert_eq!(
            result(declared, pair(Ty::String, Ty::Int), declared),
            Ok(declared)
        );
        assert_eq!(
            result(declared, pair(Ty::String, Ty::Int), pair(star, Ty::Long)),
            disagreement
        );
        assert_eq!(
            result(
                pair(star, Ty::Long),
                pair(Ty::String, Ty::Int),
                pair(star, Ty::Long)
            ),
            disagreement,
            "the second argument is applied as an Int"
        );
    }

    #[test]
    fn a_call_on_an_out_projected_receiver_may_be_typed_by_an_in_nothing_argument() {
        let exact_type = |left, right| left == right;
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let serializer = |argument| Ty::obj_args("fixture/Serializer", &[argument]);
        let formal = Ty::ty_param("T", any);
        // `val <T : Any> Serializer<T>.nullable: Serializer<T?>` on a `Serializer<out Any>`.
        let declared = serializer(Ty::nullable(formal));
        let applied = serializer(any);
        let approximated = serializer(Ty::in_projection(Ty::nullable(Ty::Nothing)));
        assert_eq!(
            checked_call_result(
                declared,
                &[],
                applied,
                None,
                approximated,
                exact_type,
                &invariant
            ),
            Ok(approximated),
        );
        // Another declared argument keeps the exact result.
        let plain = serializer(formal);
        assert_eq!(
            checked_call_result(
                plain,
                &[],
                applied,
                None,
                approximated,
                exact_type,
                &invariant
            ),
            Err(KlibBodyDeclineReason::SignatureMismatch(
                "a call is typed apart from its callee's result".to_owned(),
            )),
        );
    }
    #[test]
    fn a_type_parameter_result_may_be_serialized_at_the_top_type() {
        let exact_type = |left, right| left == right;
        let any = Ty::obj("kotlin/Any");
        let throwable = Ty::obj("kotlin/Throwable");
        let formal = Ty::ty_param("T", throwable);
        let result = |declared: Ty, applied: Ty, serialized: Ty| {
            checked_call_result(
                declared,
                &[],
                applied,
                None,
                serialized,
                exact_type,
                &invariant,
            )
        };
        // `createCopy(): T?` over a `CopyableThrowable<*>` is serialized `Any?`.
        assert_eq!(
            result(
                Ty::nullable(formal),
                Ty::nullable(throwable),
                Ty::nullable(any)
            ),
            Ok(Ty::nullable(throwable))
        );
        // Neither another supertype, nor a lost nullability, nor a result no parameter declares.
        let disagreement = Err(KlibBodyDeclineReason::SignatureMismatch(
            "a call is typed apart from its callee's result".to_owned(),
        ));
        assert_eq!(
            result(
                Ty::nullable(formal),
                Ty::nullable(throwable),
                Ty::nullable(Ty::obj("kotlin/CharSequence"))
            ),
            disagreement
        );
        assert_eq!(
            result(Ty::nullable(formal), Ty::nullable(throwable), any),
            disagreement
        );
        assert_eq!(
            result(
                Ty::nullable(throwable),
                Ty::nullable(throwable),
                Ty::nullable(any)
            ),
            disagreement
        );
    }

    #[test]
    fn a_function_argument_over_a_starred_receiver_may_be_serialized_approximated() {
        let exact_type = |left, right| left == right;
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let star = Ty::star_projection(any);
        let context = |argument| Ty::obj_args("fixture/Context", &[argument]);
        let function =
            |context, subject, ret| Ty::fun_with_shape(vec![context, subject], ret, 0, true, true);
        let list = |element| Ty::obj_args("kotlin/collections/MutableList", &[element]);
        let formal = Ty::ty_param("S", Ty::obj("kotlin/Any"));
        // `interceptors(): MutableList<suspend Context<S>.(S) -> Unit>` over a `Pipeline<*>`.
        let declared = list(function(context(formal), formal, Ty::Unit));
        let applied = list(function(context(star), star, Ty::Unit));
        let approximated = list(Ty::out_projection(function(Ty::Nothing, star, Ty::Unit)));
        assert_eq!(
            checked_call_result(
                declared,
                &[],
                applied,
                None,
                approximated,
                exact_type,
                &invariant
            ),
            Ok(approximated)
        );
        // The result of the function is not approximated.
        let other_result = list(Ty::out_projection(function(Ty::Nothing, star, Ty::Int)));
        assert_eq!(
            checked_call_result(
                declared,
                &[],
                applied,
                None,
                other_result,
                exact_type,
                &invariant
            ),
            Err(KlibBodyDeclineReason::SignatureMismatch(
                "a call is typed apart from its callee's result".to_owned(),
            )),
        );
        // Neither is a parameter the receiver's stars never reached.
        let plain = list(function(context(Ty::String), Ty::String, Ty::Unit));
        let wrong = list(Ty::out_projection(function(
            Ty::Nothing,
            Ty::Nothing,
            Ty::Unit,
        )));
        assert_eq!(
            checked_call_result(declared, &[], plain, None, wrong, exact_type, &invariant),
            Err(KlibBodyDeclineReason::SignatureMismatch(
                "a call is typed apart from its callee's result".to_owned(),
            )),
        );
    }
}
