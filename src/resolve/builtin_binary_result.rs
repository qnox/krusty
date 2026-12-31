//! The result type of a builtin binary operator: pure algebra with no scope, no diagnostics and no
//! checker. The checker turns each refusal into its exact diagnostic.

use super::*;

/// Why a binary operator has no result type. The checker turns each into its exact diagnostic;
/// signature evaluation only needs to know that the operator does not apply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BinaryRefusal {
    /// An operand is ALREADY an error. This is silent propagation, not a mismatch: reporting it
    /// would add a second diagnostic for a failure that was already reported at its own source.
    ErrorOperand,
    Mismatch,
    ProhibitedIdentity,
}

/// Result type of a builtin binary operator, parameterized on the lookup context its value-class
/// check needs. Pure algebra: no scope, no diagnostics, no checker.
pub(crate) fn binary_result(
    source: &dyn SymbolSource,
    op: BinOp,
    lt: Ty,
    rt: Ty,
) -> Result<Ty, BinaryRefusal> {
    let oracle = crate::symbol_resolver::SourceOracle(source);
    binary_result_with(
        &|t| identity_prohibited_operand(source, t),
        &|left, right| equality_types_compatible(&oracle, left, right),
        op,
        lt,
        rt,
    )
}

/// Same algebra, with the `===`/`!==` operand test supplied by the caller so each caller can use the
/// classifier view it already trusts.
pub(crate) fn binary_result_with(
    prohibited_identity: &dyn Fn(Ty) -> bool,
    equality_compatible: &dyn Fn(Ty, Ty) -> bool,
    op: BinOp,
    lt: Ty,
    rt: Ty,
) -> Result<Ty, BinaryRefusal> {
    // Arithmetic/ordering on `T!` commits its non-null lower bound. Equality must retain the
    // flexible reference domain: Java `<T> T echo(T)` specialized with `Boolean` yields
    // `Boolean!`, for which `value != null` is valid before a later `!value` commits Boolean.
    let (lt, rt) = if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::RefEq | BinOp::RefNe) {
        (lt, rt)
    } else {
        (lt.platform_lower_bound(), rt.platform_lower_bound())
    };
    if lt == Ty::Error || rt == Ty::Error {
        return Err(BinaryRefusal::ErrorOperand);
    }
    // Unsigned arithmetic: both operands the same unsigned library integer type. `Ty` owns which
    // types those are; mixed signed/unsigned falls through to the ordinary type error.
    if lt.is_unsigned() && lt == rt {
        return Ok(match op {
            // `UByte`/`UShort` have no arithmetic of their own — Kotlin defines each operator as
            // `toInt()` followed by the `UInt` one, so both yield `UInt` (`Ty` owns the promotion).
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                lt.unsigned_op_type().unwrap_or(lt)
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne => Ty::Boolean,
            BinOp::And | BinOp::Or | BinOp::RefEq | BinOp::RefNe => {
                return Err(BinaryRefusal::Mismatch)
            }
        });
    }
    Ok(match op {
        BinOp::And | BinOp::Or => {
            if (lt == Ty::Boolean && matches!(rt, Ty::Boolean | Ty::Nothing))
                || (rt == Ty::Boolean && lt == Ty::Nothing)
                || (lt == Ty::Nothing && rt == Ty::Nothing)
            {
                Ty::Boolean
            } else {
                return Err(BinaryRefusal::Mismatch);
            }
        }
        BinOp::Add => {
            // `+` concatenates through `String.plus(Any?)`, `String?.plus(Any?)` and
            // `Char.plus(String)`: the receiver decides, so a numeric or `Any` receiver with a
            // `String` operand has no `plus`.
            if lt.non_null() == Ty::String
                || lt.non_null() == Ty::Nothing
                || lt == Ty::Null
                || (lt == Ty::Char && rt == Ty::String)
            {
                Ty::String // concat
            } else if lt == Ty::Char && rt == Ty::Int {
                Ty::Char // `Char.plus(Int)` → Char (wraps mod 2^16)
            } else if let Some(t) = Ty::promote(lt, rt) {
                t
            } else {
                return Err(BinaryRefusal::Mismatch);
            }
        }
        BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
            // `Char` arithmetic: `Char - Int` → Char, `Char - Char` → Int (Kotlin's only
            // `Char.minus` overloads; there is no `Char + Char`, `Char * …`, etc.).
            if op == BinOp::Sub && lt == Ty::Char {
                if rt == Ty::Int {
                    return Ok(Ty::Char);
                }
                if rt == Ty::Char {
                    return Ok(Ty::Int);
                }
            }
            match Ty::promote(lt, rt) {
                Some(promoted) => promoted,
                None => return Err(BinaryRefusal::Mismatch),
            }
        }
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            if Ty::promote(lt, rt).is_some() || (lt == Ty::Char && rt == Ty::Char) {
                Ty::Boolean
            } else {
                return Err(BinaryRefusal::Mismatch);
            }
        }
        BinOp::Eq | BinOp::Ne => {
            // Structural equality accepts reference-vs-value comparisons: Kotlin boxes the value
            // operand and calls null-safe equality (`Any? == 5`, `x.getOrNull() == 42`). Ordering and
            // arithmetic remain stricter.
            // A nullable-primitive wrapper (`Int?`/`Double?`) compares with its primitive (`a == 5.0`):
            // the lowerer null-checks the wrapper, then UNBOXES it and does a primitive `==` (`dcmp`/
            // `fcmp` for Float/Double — IEEE-754, so `-0.0 == 0.0`, `NaN != NaN`), never boxed `equals`.
            // Java wrapper spellings are normalized to flexible semantic primitive types when
            // metadata enters the compiler, so equality has no platform wrapper case here.
            let wrapper_vs_prim = |wrapper: Ty, primitive: Ty| {
                matches!(
                    wrapper.kind(),
                    TyKind::Nullable(inner) | TyKind::PlatformNullable(inner)
                        if inner == primitive
                            || inner.unboxed_primitive() == Some(primitive)
                )
            };
            let is_unit = |t: Ty| t.non_null() == Ty::Unit;
            let has_boxable_value_equality = |t: Ty| {
                matches!(
                    t,
                    Ty::Int
                        | Ty::Byte
                        | Ty::Short
                        | Ty::Long
                        | Ty::Boolean
                        | Ty::Char
                        | Ty::UInt
                        | Ty::ULong
                )
            };
            if lt == rt
                // `null` participates in structural equality with every Kotlin value type. For a
                // statically non-null operand the result is constant, but it remains a valid
                // expression (`Byte != null`) and commonly appears after flow narrowing.
                || lt == Ty::Null
                || rt == Ty::Null
                || Ty::promote(lt, rt).is_some()
                || (lt.is_reference() && rt.is_reference())
                || (lt.is_erased_top() && has_boxable_value_equality(rt))
                || (rt.is_erased_top() && has_boxable_value_equality(lt))
                || lt.is_erased_top()
                || rt.is_erased_top()
                || equality_compatible(lt, rt)
                || wrapper_vs_prim(lt, rt)
                || wrapper_vs_prim(rt, lt)
                || (is_unit(lt) && is_unit(rt))
            {
                Ty::Boolean
            } else {
                return Err(BinaryRefusal::Mismatch);
            }
        }
        BinOp::RefEq | BinOp::RefNe => {
            // Referential identity is independent of a reference's classifier. In particular,
            // `String` operands remain ordinary references here. Whether a constant String is
            // folded and interned is a backend constant-emission concern, not a reason to reject a
            // valid checked expression in the common frontend.
            if prohibited_identity(lt)
                || prohibited_identity(rt)
                // Two plain scalar operands use value comparison, but Kotlin permits that form
                // only when their semantic types agree. Letting unlike scalars through would make
                // the backend select its JVM comparison family from the left operand alone: e.g.
                // `Int === Long` could emit an int-category branch over an int and a two-slot long.
                // Reject at the semantic boundary, matching the reference compiler, while leaving
                // mixed reference/scalar identity to the object path that boxes the scalar.
                || (lt.is_jvm_scalar() && rt.is_jvm_scalar() && lt != rt)
            {
                // kotlinc: "identity equality for arguments of types 'X' and 'Y' is prohibited."
                // An unsigned/value-class operand has no stable boxed identity, and two unlike
                // scalar types do not share an identity-comparison domain. kotlinc makes either a
                // hard ERROR (not the "unstable because of implicit boxing" warning a compatible
                // plain primitive gets). Reject before lowering so the backend never compares an
                // unboxed value-class carrier or mismatched JVM scalar categories.
                return Err(BinaryRefusal::ProhibitedIdentity);
            } else {
                Ty::Boolean
            }
        }
    })
}
