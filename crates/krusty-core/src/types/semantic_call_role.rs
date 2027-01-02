/// Semantic role attached by a declaration provider after exact callable selection. A target may
/// consume it when the selected language member has no ordinary dispatch on a chosen
/// representation. The role belongs to the checked cross-phase type contract; it is not provider
/// or target metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticCallRole {
    /// The platform stdlib's size-only array allocation constructor of `Array<T>` or of a signed
    /// primitive array class. Its initializer, when any, is already explicit in the serialized
    /// body surrounding this allocation.
    KotlinArrayAllocation,
    KotlinAnyEquals,
    KotlinAnyHashCode,
    KotlinAnyToString,
    /// The invocation operation declared by a compiler-provided Kotlin function classifier.
    KotlinFunctionInvoke,
    /// The `name` property declared by Kotlin's callable-reflection contract.
    KotlinCallableReferenceName,
    /// The `length` property `kotlin.String` declares, its count of UTF-16 code units. The
    /// declaration is `@IntrinsicConstEvaluation`: a read of a constant string is constant.
    KotlinStringLength,
    /// The lexicographic UTF-16 comparison declared by `kotlin.String`.
    KotlinStringCompareTo,
    /// A stdlib unsigned value class comparing two values of its own type.
    KotlinUnsignedCompareTo,
    /// The `name` property `kotlin.Enum` declares. A read on a direct entry is that entry's
    /// declaration name, a constant kotlinc evaluates without initializing the enum.
    KotlinEnumName,
    /// The `values()` every enum class declares implicitly: a fresh array of its constants, which
    /// the common enum realization of the declaring class answers.
    KotlinEnumValues,
    /// The `valueOf(value)` every enum class declares implicitly: its constant of that name.
    KotlinEnumValueOf,
    /// The getter of the `entries` property every enum class compiled for Kotlin 1.9 or later
    /// declares implicitly: the list of its constants.
    KotlinEnumEntries,
    /// A property-reference read with this many unbound receivers.
    KotlinPropertyReferenceGet(u8),
    /// A mutable property-reference write with this many unbound receivers.
    KotlinPropertyReferenceSet(u8),
    /// The standard library iterator declaration whose selected receiver is indexed as a
    /// `CharSequence` by Kotlin's for-loop lowering.
    KotlinCharSequenceIterator,
    /// The standard library's identity `operator fun <T> Iterator<T>.iterator(): Iterator<T>`,
    /// which answers its receiver. kotlinc's for-loop lowering iterates a receiver that is a
    /// class implementing `Iterator` through that class's own `next()` instead of calling it.
    KotlinIteratorIdentity,
    /// The compiler-synthesized `copy` declaration of a data class. Source declarations carry the
    /// equivalent stable declaration flag; dependency providers derive this role from Kotlin
    /// metadata's synthesized-member kind while that metadata is still authoritative.
    DataClassCopy,
    /// A stdlib numeric declaration eligible for constant evaluation whose operation no other
    /// role or compiler intrinsic names: an unsigned operation or conversion, or `floorDiv`/`mod`.
    /// kotlinc evaluates a call to it whose operands are constants.
    IntrinsicConstNumeric(ConstNumericOperation),
    /// A `kotlin.text` `String` extension kotlinc's constant evaluator knows by name from Kotlin
    /// 2.5 (`+IntrinsicConstEvaluation`): case mapping, whitespace trimming and indent trimming.
    /// The stdlib does not mark these declarations, so the provider names the operation from the
    /// complete declaration. kotlinc evaluates a call to one whose operands are constants.
    IntrinsicConstString(ConstStringOperation),
    /// The standard library's `kotlin.coroutines.suspendCoroutine`. kotlinc treats it as a
    /// coroutine intrinsic: the lambda passed to its `crossinline` block stays in the caller's
    /// scope, so that lambda's body reaches the caller's declarations as the caller does.
    KotlinSuspendCoroutine,
    /// The `element` getter of `kotlin.internal.SharedVariableBox<T>`, the shared storage cell
    /// holding a captured variable in serialized Kotlin IR.
    KotlinSharedVariableBoxElement,
}

/// The numeric operation of an [`SemanticCallRole::IntrinsicConstNumeric`] declaration. Operands
/// and result are read at the call's checked types: an operation on mixed widths computes at the
/// wider operand type, then converts to the declared result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstNumericOperation {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    /// Division rounding toward negative infinity.
    FloorDivide,
    /// The remainder of [`Self::FloorDivide`], with the divisor's sign.
    Modulo,
    /// `compareTo` between two unsigned values of different widths.
    CompareTo,
    /// Sub-word bitwise `&` (`UByte`/`UShort` `and`, `kotlin.experimental.and`).
    BitwiseAnd,
    /// Sub-word bitwise `|` (`UByte`/`UShort` `or`, `kotlin.experimental.or`).
    BitwiseOr,
    /// Sub-word bitwise `^` (`UByte`/`UShort` `xor`, `kotlin.experimental.xor`).
    BitwiseXor,
    /// Unary sub-word bitwise `~` (`UByte`/`UShort` `inv`, `kotlin.experimental.inv`).
    BitwiseNot,
}

/// A numeric builtin evaluated from the exact selected declaration's signature: a step (`inc()`,
/// `dec()`) or a conversion to the declared result type (`toUInt()`, `UInt.toLong()`). The checked
/// call carries the fact, not the declaration's role; it is recognized where the call is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstUnaryNumeric {
    Increment,
    Decrement,
    Conversion,
}

/// The operation of an [`SemanticCallRole::IntrinsicConstString`] declaration. Every operation
/// reads a `String` receiver and answers a `String`; only [`Self::TrimMargin`] takes an argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstStringOperation {
    /// `String.uppercase()`: the root-locale full case mapping.
    Uppercase,
    /// `String.lowercase()`: the root-locale full case mapping.
    Lowercase,
    /// `String.trim()`: drops leading and trailing whitespace.
    Trim,
    /// `String.trimStart()`: drops leading whitespace.
    TrimStart,
    /// `String.trimEnd()`: drops trailing whitespace.
    TrimEnd,
    /// `String.trimIndent()`.
    TrimIndent,
    /// `String.trimMargin(marginPrefix = "|")`. A blank prefix throws at run time, so it is not a
    /// constant.
    TrimMargin,
}
