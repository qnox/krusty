//! Well-known Kotlin declaration identities the compiler itself must name.
//!
//! Everything else about these declarations (members, their types, accessors) comes from the
//! providers; this module only fixes which classifier a compiler rule is about.

use super::{type_name, TypeName};
use std::sync::OnceLock;

macro_rules! names {
    ($($f:ident => $lit:literal),* $(,)?) => { $(
        #[inline]
        pub fn $f() -> TypeName {
            static S: OnceLock<TypeName> = OnceLock::new();
            *S.get_or_init(|| type_name($lit))
        }
    )* };
}

names! {
    kotlin_package => "kotlin",
    kotlin_coroutines_package => "kotlin/coroutines",
    kotlin_collections_package => "kotlin/collections",
    kotlin_collections_unsigned_package => "kotlin/collections/unsigned",
    kotlin_reflect_package => "kotlin/reflect",
    kotlin_ranges_package => "kotlin/ranges",
    kotlin_text_package => "kotlin/text",
    kotlin_internal_package => "kotlin/internal",
    implicit_integer_coercion => "kotlin/internal/ImplicitIntegerCoercion",
    kotlin_sequences_package => "kotlin/sequences",
    intrinsic_const_evaluation => "kotlin/internal/IntrinsicConstEvaluation",
    platform_dependent => "kotlin/internal/PlatformDependent",
    published_api => "kotlin/PublishedApi",
    must_use_return_values => "kotlin/MustUseReturnValues",
    ignorable_return_value => "kotlin/IgnorableReturnValue",
    errorprone_check_return_value => "com/google/errorprone/annotations/CheckReturnValue",
    errorprone_can_ignore_return_value => "com/google/errorprone/annotations/CanIgnoreReturnValue",
    jetbrains_check_return_value => "org/jetbrains/annotations/CheckReturnValue",
    spring_check_return_value => "org/springframework/lang/CheckReturnValue",
    jooq_check_return_value => "org/jooq/CheckReturnValue",
    findbugs_check_return_value => "edu/umd/cs/findbugs/annotations/CheckReturnValue",
    dsl_marker => "kotlin/DslMarker",
    extension_function_type => "kotlin/ExtensionFunctionType",
    context_function_type_params => "kotlin/ContextFunctionTypeParams",
    jvm_name => "kotlin/jvm/JvmName",
    jvm_record => "kotlin/jvm/JvmRecord",
    thread_local => "kotlin/native/concurrent/ThreadLocal",
    associated_object_key => "kotlin/reflect/AssociatedObjectKey",
    eager_initialization => "kotlin/EagerInitialization",
    native_eager_initialization => "kotlin/native/EagerInitialization",
    continuation => "kotlin/coroutines/Continuation",
    function_root => "kotlin/Function",
    any => "kotlin/Any",
    unsafe_variance => "kotlin/UnsafeVariance",
    kclass => "kotlin/reflect/KClass",
    ktype => "kotlin/reflect/KType",
    comparable => "kotlin/Comparable",
    array => "kotlin/Array",
    string => "kotlin/String",
    number => "kotlin/Number",
    char_sequence => "kotlin/CharSequence",
    string_builder => "kotlin/text/StringBuilder",
    iterable => "kotlin/collections/Iterable",
    iterator => "kotlin/collections/Iterator",
    collection => "kotlin/collections/Collection",
    list => "kotlin/collections/List",
    mutable_list => "kotlin/collections/MutableList",
    set => "kotlin/collections/Set",
    mutable_set => "kotlin/collections/MutableSet",
    map => "kotlin/collections/Map",
    mutable_map => "kotlin/collections/MutableMap",
    sequence => "kotlin/sequences/Sequence",
    indexed_value => "kotlin/collections/IndexedValue",
    unit => "kotlin/Unit",
    ubyte => "kotlin/UByte",
    ushort => "kotlin/UShort",
    nothing => "kotlin/Nothing",
    java_object => "java/lang/Object",
    java_void => "java/lang/Void",
    java_enum => "java/lang/Enum",
    kotlin_enum => "kotlin/Enum",
    kotlin_throwable => "kotlin/Throwable",
    uint => "kotlin/UInt",
    ulong => "kotlin/ULong",
    kotlin_jvm_intrinsics => "kotlin/jvm/internal/Intrinsics",
    closed_range => "kotlin/ranges/ClosedRange",
    closed_floating_point_range => "kotlin/ranges/ClosedFloatingPointRange",
    int_range => "kotlin/ranges/IntRange",
    long_range => "kotlin/ranges/LongRange",
    char_range => "kotlin/ranges/CharRange",
    uint_range => "kotlin/ranges/UIntRange",
    ulong_range => "kotlin/ranges/ULongRange",
    int_progression => "kotlin/ranges/IntProgression",
    long_progression => "kotlin/ranges/LongProgression",
    char_progression => "kotlin/ranges/CharProgression",
    uint_progression => "kotlin/ranges/UIntProgression",
    ulong_progression => "kotlin/ranges/ULongProgression",
    boolean_iterator => "kotlin/collections/BooleanIterator",
    byte_iterator => "kotlin/collections/ByteIterator",
    char_iterator => "kotlin/collections/CharIterator",
    short_iterator => "kotlin/collections/ShortIterator",
    int_iterator => "kotlin/collections/IntIterator",
    long_iterator => "kotlin/collections/LongIterator",
    float_iterator => "kotlin/collections/FloatIterator",
    double_iterator => "kotlin/collections/DoubleIterator",
}

/// The element type of the `kotlin.collections` primitive iterator class `name`
/// (`IntIterator` iterates `Int`), if `name` is one.
pub fn primitive_iterator_element(name: TypeName) -> Option<super::Ty> {
    use super::Ty;
    [
        (boolean_iterator(), Ty::Boolean),
        (byte_iterator(), Ty::Byte),
        (char_iterator(), Ty::Char),
        (short_iterator(), Ty::Short),
        (int_iterator(), Ty::Int),
        (long_iterator(), Ty::Long),
        (float_iterator(), Ty::Float),
        (double_iterator(), Ty::Double),
    ]
    .into_iter()
    .find_map(|(iterator, element)| (iterator == name).then_some(element))
}

/// The nested class of `Intrinsics` kotlinc's callable-reference reflection names as the owner of a
/// package builtin the compiler implements, which has no file facade.
pub const KOTLIN_INTRINSICS_REFLECTION_OWNER: &str = "Kotlin";

/// `Intrinsics.Kotlin`: see [`KOTLIN_INTRINSICS_REFLECTION_OWNER`].
pub fn kotlin_intrinsics_reflection_owner() -> TypeName {
    static S: OnceLock<TypeName> = OnceLock::new();
    *S.get_or_init(|| kotlin_jvm_intrinsics().nested_child(KOTLIN_INTRINSICS_REFLECTION_OWNER))
}

/// How kotlinc's `ForLoopsLowering` treats a `kotlin.ranges` progression class. Its constructors
/// are internal, so no other class is a subtype of one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProgressionClass {
    /// A `*Range`: its step is 1, so a loop over it increases and never reads `step`.
    Range,
    /// Any other progression, whose direction a loop learns from its `step` at run time.
    Progression,
}

/// Every progression class of `kotlin.ranges`.
pub fn progression_classes() -> [TypeName; 10] {
    [
        int_range(),
        long_range(),
        char_range(),
        uint_range(),
        ulong_range(),
        int_progression(),
        long_progression(),
        char_progression(),
        uint_progression(),
        ulong_progression(),
    ]
}

/// The progression class `name` identifies, if any. The element type and the `first`, `last` and
/// `step` members are the declaration's own and are never implied by this identity.
pub fn progression_class(name: TypeName) -> Option<ProgressionClass> {
    let ranges = [
        int_range(),
        long_range(),
        char_range(),
        uint_range(),
        ulong_range(),
    ];
    let progressions = [
        int_progression(),
        long_progression(),
        char_progression(),
        uint_progression(),
        ulong_progression(),
    ];
    if ranges.contains(&name) {
        Some(ProgressionClass::Range)
    } else if progressions.contains(&name) {
        Some(ProgressionClass::Progression)
    } else {
        None
    }
}

/// A `kotlin.ranges` function kotlinc's `ForLoopsLowering` reads as part of a loop's progression
/// (`ProgressionHandlers`) rather than as a call. Its receiver, parameters and result are checked
/// against the declaration by the provider that normalizes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProgressionBuilder {
    DownTo,
    Until,
    Step,
    Reversed,
}

/// The progression builder the top-level function `name` in `package` identifies, if any.
pub fn progression_builder(package: TypeName, name: &str) -> Option<ProgressionBuilder> {
    if package != kotlin_ranges_package() {
        return None;
    }
    match name {
        "downTo" => Some(ProgressionBuilder::DownTo),
        "until" => Some(ProgressionBuilder::Until),
        "step" => Some(ProgressionBuilder::Step),
        "reversed" => Some(ProgressionBuilder::Reversed),
        _ => None,
    }
}

/// `kotlin.internal.getProgressionLastElement`, the runtime function kotlinc calls for the last
/// element a stepped progression reaches (`getProgressionLastElementByReturnType`). Its overloads
/// come from the provider's declarations.
pub const PROGRESSION_LAST_ELEMENT: &str = "getProgressionLastElement";

/// `kotlin.internal.throwNoWhenBranchMatchedException`, the function an exhaustive subject `when`
/// without an `else` fails through under `+NoWhenBranchMatchedExceptionWithMessage`. It takes the
/// subject and returns `Nothing`.
pub const THROW_NO_WHEN_BRANCH_MATCHED: &str = "throwNoWhenBranchMatchedException";

/// The `withIndex()` extension of `kotlin.collections`, `kotlin.text` and `kotlin.sequences` that
/// kotlinc's `ForLoopsLowering` (`WithIndexHandler`) iterates through instead of calling, when a
/// `for` loop destructures the `IndexedValue` it yields.
pub const WITH_INDEX: &str = "withIndex";

/// The `IndexedValue` property holding an element's index: the first component.
pub const INDEXED_VALUE_INDEX: &str = "index";

/// The `IndexedValue` property holding the element itself: the second component.
pub const INDEXED_VALUE_VALUE: &str = "value";

/// The `kotlin.CharSequence` property kotlinc's `CharSequenceIterationHandler` bounds an indexed
/// loop over a `CharSequence` with.
pub const CHAR_SEQUENCE_LENGTH: &str = "length";

/// The `indices` extension property of `kotlin.collections` (arrays, `Collection`) and
/// `kotlin.text` (`CharSequence`) that kotlinc's `ForLoopsLowering` (`IndicesHandler`) counts
/// through instead of reading.
pub const INDICES: &str = "indices";

/// The `size` property an array or a `kotlin.collections.Collection` declares, which kotlinc's
/// `ArrayIndicesHandler` and `CollectionIndicesHandler` bound an `indices` loop with.
pub const SIZE: &str = "size";

/// The indexed-access operator convention (`OperatorNameConventions.GET`).
pub const INDEXED_GET: &str = "get";
