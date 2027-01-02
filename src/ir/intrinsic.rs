//! Compiler-supplied operations selected from semantic declarations.

use crate::types::Ty;

/// Whether an array access still has to check its index against the array's length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IrIndexCheck {
    /// The index may be outside the array.
    #[default]
    Required,
    /// The index is inside the array on every path that reaches the access
    /// ([`crate::backend::index_bounds`]).
    Proven,
}

/// A compiler-supplied operation selected from a real semantic declaration. This is an operation
/// identity, not a library name: backends implement it without recovering signature facts from text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrIntrinsic {
    /// Kotlin's checked `assert` operation. Arguments are the Boolean condition followed by its
    /// optional zero-argument message function. A backend must guard/elide the whole operation
    /// before evaluating either child according to `mode`.
    Assert {
        mode: crate::types::AssertionMode,
    },
    /// An array element read. Where `element_null_is_class_cast` holds for a platform, the read
    /// casts the element to the array's non-null element type, rejecting `null` with
    /// `ClassCastException` ([`crate::ir::IrFile::record_klib_checks`]).
    ArrayGet {
        element_null_is_class_cast: crate::ir::IrKlibChecks<bool>,
        index: IrIndexCheck,
    },
    /// An array element store.
    ArraySet {
        index: IrIndexCheck,
    },
    ArraySize,
    StringGet,
    StringLength,
    /// `kotlin.Enum.ordinal` of a constant, read by the shared enum lowering
    /// ([`crate::backend::enums`]) when it builds `values()`. Source reads of `ordinal` stay
    /// ordinary property reads.
    EnumOrdinal,
    /// `kotlin.Enum.name` of a constant, read where a plugin's generated code stores a constant by
    /// its name. Source reads of `name` stay ordinary property reads.
    EnumName,
    NullableAnyToString {
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    },
    /// Kotlin's compiler-supplied `enumValueOf<T>(name)`. `classifier` may remain a declaration-owned
    /// reified type parameter in the emitted inline template; call-site inline specialization turns
    /// it into the exact enum classifier without reopening resolution.
    EnumValueOf {
        classifier: Ty,
        /// The selected standard-library declaration, which a library body that holds this
        /// operation is serialized as a call of.
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    },
    /// Kotlin's compiler-supplied `enumValues<T>()`. `classifier` may remain a declaration-owned
    /// reified type parameter in the emitted inline template; call-site inline specialization turns
    /// it into the exact enum classifier without reopening resolution.
    EnumValues {
        classifier: Ty,
        /// The selected standard-library declaration, which a library body that holds this
        /// operation is serialized as a call of.
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    },
    /// Kotlin's compiler-supplied zero-argument `enumEntries<T>()`. `classifier` may remain a
    /// declaration-owned reified type parameter in the emitted inline template; call-site inline
    /// specialization turns it into the exact enum classifier without reopening resolution.
    EnumEntries {
        classifier: Ty,
    },
    /// Kotlin's compiler-supplied `typeOf<T>()`. `ty` is the complete selected type argument,
    /// including nullability, arguments, and projections. It may name a declaration-owned reified
    /// type parameter in an emitted inline template, which the target realizes as its reified
    /// marker; any other type parameter it names is described to the runtime as a classifier.
    TypeOf {
        ty: Ty,
    },
    /// Result of an exact builtin scalar `compareTo` declaration. `operand` is the semantic common
    /// carrier selected by the frontend, not a JVM descriptor type. `relational_operator` records
    /// that this call came from FIR's `ComparisonCall`; an explicit `.compareTo()` remains false
    /// even when its integer result is later compared with zero.
    PrimitiveCompare {
        operand: Ty,
        relational_operator: bool,
    },
    /// Three-way ordering of the selected unsigned scalar (`-1`, `0`, or `1`). The provider's
    /// exact `UnsignedCompare` identity authorized common lowering before this normalized role was
    /// published; targets own the scalar's physical representation.
    UnsignedCompare {
        operand: Ty,
    },
    /// Read the context from the current suspend continuation. The JVM coroutine pass replaces
    /// this operation with the continuation parameter's `Continuation.getContext()` call.
    CoroutineContext,
    UnsignedToString {
        source: Ty,
    },
    PrimitiveArrayNew {
        element: Ty,
    },
    /// Kotlin's IEEE-754 `==` between two operands of the floating type `operand`, at least one of
    /// them nullable: two nulls are equal, a null and a value are not, and two values compare as
    /// IEEE primitives. The arguments are the operands in source order, each with its own
    /// nullability; `!=` is the Boolean negation of this operation.
    Ieee754Equals {
        operand: Ty,
    },
    /// Generated-member equality of one property (a data class's, or a value class's sole one).
    /// Backends preserve Kotlin's scalar, floating-point, nullable, array-reference, and value-class
    /// equality semantics.
    GeneratedPropertyEquals {
        ty: Ty,
    },
    /// Generated-member hash of one property (a data class's, or a value class's sole one).
    GeneratedPropertyHash {
        ty: Ty,
    },
    /// Generated-member content rendering of one array property (a data class's, or a value
    /// class's sole one): `[1, 2]` rather than the array's identity, and `null` for a null one.
    GeneratedPropertyArrayToString {
        ty: Ty,
    },
}

impl IrIntrinsic {
    /// The enum whose constants `enumValueOf`, `enumValues` or `enumEntries` reads. In a reified
    /// declaration's own template it is still that declaration's parameter.
    pub fn enum_reflection_classifier(self) -> Option<Ty> {
        match self {
            Self::EnumValueOf { classifier, .. }
            | Self::EnumValues { classifier, .. }
            | Self::EnumEntries { classifier } => Some(classifier),
            _ => None,
        }
    }

    /// The enum and standard-library declaration of an `enumValueOf` or `enumValues`
    /// operation that a library body is serialized as a call of.
    pub fn enum_reflection_call(self) -> Option<(Ty, crate::fir::ExternalCallableId)> {
        match self {
            Self::EnumValueOf {
                classifier,
                inline_dependency: Some(identity),
            }
            | Self::EnumValues {
                classifier,
                inline_dependency: Some(identity),
            } => Some((classifier, identity)),
            _ => None,
        }
    }

    /// A store that checks its index.
    pub fn array_set() -> Self {
        Self::ArraySet {
            index: IrIndexCheck::Required,
        }
    }

    /// An array element read whose KLIB checks are yet to be recorded.
    pub fn array_get() -> Self {
        Self::ArrayGet {
            element_null_is_class_cast: crate::ir::IrKlibChecks::default(),
            index: IrIndexCheck::Required,
        }
    }
}
