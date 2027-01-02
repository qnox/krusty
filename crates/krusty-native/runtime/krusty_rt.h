/* krusty native runtime: the contract generated code is written against. Hand-written; build.rs
   compiles the runtime that implements it for every target. */
#ifndef KRUSTY_RT_H
#define KRUSTY_RT_H

/* Freestanding headers only: C11 guarantees these exist with no C library present, which is what
   lets one host compile for every target architecture without a sysroot. */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* The runtime defines these itself (`krusty_rt.c`), because a compiler may synthesize calls to
   them from ordinary assignments and loops even under -ffreestanding. Declared here so the
   runtime's other translation units can call them without a C library's `<string.h>`. */
void *memcpy(void *destination, const void *source, size_t length);
void *memset(void *destination, int value, size_t length);

typedef int8_t   kt_byte;
typedef int16_t  kt_short;
typedef int32_t  kt_int;
typedef int64_t  kt_long;
typedef uint16_t kt_char;
typedef float    kt_float;
typedef double   kt_double;
typedef bool     kt_boolean;

/* ---- object model ---------------------------------------------------------------------------- */

/* Every heap object begins with a pointer to its type. The type is what makes the heap PRECISELY
   traceable: it names the byte offset of every reference-typed field, so the collector follows
   exactly those and nothing else. A field holding an integer that happens to look like an address
   is never mistaken for a reference. */
/* A method implementation as stored in a vtable. Every slot is a function pointer of some exact
   signature; a call site casts to the signature it knows. A function-pointer-to-function-pointer
   cast is defined C, where a cast through `void *` is not. */
typedef void (*kt_fn)(void);

/* Named here so the walking members below can be typed; the reference typedefs come further on. */
struct KObject;

typedef struct KType {
    const char *name;                  /* qualified Kotlin name, for toString */
    uint32_t name_length;
    uint32_t instance_size;            /* bytes including the header; the fixed part, for arrays */
    uint32_t reference_count;          /* how many reference-typed fields */
    /* An array's element stride, or 0 for everything else. Elements begin at `instance_size`, so
       one object shape serves every array: the fixed part says where they start and this says how
       far apart they are. */
    uint32_t element_size;
    const uint32_t *reference_offsets; /* byte offset of each reference field */
    /* The superclass, or NULL for kotlin.Any only. `is` walks this chain. */
    const struct KType *super;
    /* Virtual dispatch: a class's table is its superclass's table with overridden slots replaced
       and newly declared methods appended, so a slot number assigned at the declaring class is
       valid for every subclass. The first three slots are kotlin.Any's (see KT_SLOT_*). */
    const kt_fn *vtable;
    uint32_t vtable_length;
    /* Whether an array's elements are references the collector must trace. Separate from
       `element_size` because a `LongArray`'s elements are the same width and must NOT be traced. */
    uint32_t element_references;
    /* Every interface this type implements, TRANSITIVELY — an interface's own bases included, and
       those of every superclass. `is` checks this list at each step of the super chain, which is
       why the list is flattened: an interface is not on the single-inheritance chain, so there is
       no second chain to walk. An interface's own descriptor carries its bases here too. */
    const struct KType *const *interfaces;
    uint32_t interface_count;
    /* On a CALLABLE REFERENCE's descriptor: the byte offset of the field holding the BOUND
       RECEIVER, or 0 when the reference binds none. Kept apart from `reference_offsets` because
       those are every reference-typed field the collector must trace, and a reference to a local
       function carries its ordinary captures among them — so the first of them is not the
       receiver, and equality reading it there compared a capture instead. 0 is unambiguous: no
       field can sit at offset 0, which is the type header. */
    uint32_t reference_receiver_offset;
    /* Non-NULL only on a CALLABLE REFERENCE's descriptor, where it is the identity of the
       declaration referred to, together with whether a receiver is bound. Two `Foo::bar` written
       in two places are different objects with different descriptors, and Kotlin says they are
       EQUAL — so equality cannot be identity and cannot be the descriptor either. This is the
       thing they share. A bound `foo::bar` gets a different one from an unbound `Foo::bar`,
       because those must not be equal however much else they have in common. */
    const void *reference_target;
    /* On a class of the PROGRAM that implements `kotlin.collections.Iterable` or
       `kotlin.collections.Iterator`: how to ask an object of it for its iterator, or that iterator
       for its next element. NULL where the type answers for neither, which is every type but such
       a class.

       This is how the runtime walks an object it did not make. Every walking entry point below —
       `withIndex`, `contains`, `map`, `joinToString` — reaches its elements through
       `kt_iterable_iterator` and the two iterator members, and those know only the shapes this
       runtime builds.

       A POINTER rather than a vtable slot, because a slot alone would not say how to call what is
       in it: an emitted method has the signature its DECLARATION states, so `hasNext` answers an
       unboxed machine value and `next` answers whatever the element type is, which for an
       `Iterator<Int>` is not a reference at all. Each of these is a small emitted thunk with the
       fixed signature written here, which dispatches to the member VIRTUALLY — so a subclass
       overriding it is reached through the same thunk — and hands back what this side can read. */
    struct KObject *(*walk_iterator)(struct KObject *self);
    kt_boolean (*walk_has_next)(struct KObject *self);
    struct KObject *(*walk_next)(struct KObject *self);
    /* The same for a class of the program that implements `kotlin.CharSequence`, which is walked
       by its LENGTH and its indexed read rather than by an iterator — Kotlin's `CharSequence`
       declares no `iterator` at all. `kt_string_length` and `kt_string_get` reach these for an
       object that is neither a string nor a builder, which is what lets every question this
       runtime answers about TEXT be asked of text the program wrote. */
    kt_int (*walk_length)(struct KObject *self);
    kt_char (*walk_char_at)(struct KObject *self, kt_int index);
    /* The class's reflection identity: what `KClass.qualifiedName` and `KClass.simpleName` answer,
       published by whoever emits the descriptor rather than reconstructed from `name`. `name` is
       the rendered name `toString` prints, and no split of it recovers the identity: a nested
       class and a backticked name holding a `$` or a `.` spell their separators alike, and a local
       or anonymous class has names Kotlin does not answer at all. `class_names` says which of the
       two this class has (`KT_CLASS_NAMES_*`); a name the kind does not include is NULL. Appended
       after every other field, and every descriptor names its fields, so no existing initializer
       moves. */
    const char *qualified_name;
    uint32_t qualified_name_length;
    const char *simple_name;
    uint32_t simple_name_length;
    uint32_t class_names;
    /* Exact Collection.size getter of a program class, through a typed virtual thunk. This is
       independent of the Iterable walk: a plain Iterable must never be sized by iteration. */
    kt_int (*collection_size)(struct KObject *self);
    /* Interface dispatch: one entry per interface member number of the module, the same number in
       every implementor whichever file declares it, so a call through an interface-typed receiver
       is `itable[number]`. A class's table ends after the highest number it implements, and a type
       implementing no interface of the program has none: nothing dispatches through it here.
       Appended, like the names above, so no existing initializer moves. */
    const kt_fn *itable;
    /* On a class of the PROGRAM that implements `kotlin.collections.Map`: its members, through
       typed virtual thunks, for the map entry points below to answer for an object they did not
       make. NULL for every other type. */
    const struct KMapMembers *map_members;
    /* On a CALLABLE REFERENCE's descriptor: the byte offsets of the fields holding the values it
       bound for the declaration's context parameters, `reference_context_count` of them, in
       parameter order. Equality and `hashCode` read them as they read the bound receiver, so two
       references to one declaration with different contexts are different. NULL, and a count of
       0, for a reference binding none. */
    const uint32_t *reference_context_offsets;
    uint32_t reference_context_count;
    /* Nonzero on a descriptor the compiler emits for a dependency class it names by identity alone
       (no layout of its own, or one a runtime type subclasses without the compiler's help). A
       check against it also accepts any type on an object's chain that publishes the same
       qualified name. */
    uint32_t nominal;
    /* On a class of the PROGRAM that implements `Map.Entry`: its `key` and `value`, through typed
       virtual thunks, for a map of this runtime's to read an entry it did not make. */
    const struct KEntryMembers *entry_members;
    /* The order the runtime itself defines for this type (`KT_ORDER_*`), or zero when it defines
       none: the program's own `Comparable` classes order themselves. Read by `kt_has_builtin_order`
       and `kt_compare_any` instead of comparing the descriptor against each built-in type. Appended
       last, and zero in every descriptor the compiler emits. */
    uint32_t order_kind;
} KType;

enum {
    KT_ORDER_NONE = 0,
    KT_ORDER_STRING,
    KT_ORDER_BYTE,
    KT_ORDER_SHORT,
    KT_ORDER_INT,
    KT_ORDER_LONG,
    KT_ORDER_CHAR,
    KT_ORDER_BOOLEAN,
    KT_ORDER_FLOAT,
    KT_ORDER_DOUBLE,
    KT_ORDER_UBYTE,
    KT_ORDER_USHORT,
    KT_ORDER_UINT,
    KT_ORDER_ULONG,
};

/* The read-only members of `Map` a program class answers, each a thunk with the fixed signature
   written here that dispatches to the class's override virtually, so a subclass overriding one is
   reached through the same thunk. A key or value crosses as a reference, as `Map` declares it. */
typedef struct KMapMembers {
    kt_int (*size)(struct KObject *self);
    kt_boolean (*is_empty)(struct KObject *self);
    kt_boolean (*contains_key)(struct KObject *self, struct KObject *key);
    kt_boolean (*contains_value)(struct KObject *self, struct KObject *value);
    struct KObject *(*get)(struct KObject *self, struct KObject *key);
    struct KObject *(*keys)(struct KObject *self);
    struct KObject *(*values)(struct KObject *self);
    struct KObject *(*entries)(struct KObject *self);
} KMapMembers;

/* The two members of `Map.Entry` a program class answers, as `KMapMembers` answers a map's. */
typedef struct KEntryMembers {
    struct KObject *(*key)(struct KObject *self);
    struct KObject *(*value)(struct KObject *self);
} KEntryMembers;

/* The compiler writes each descriptor field at a fixed offset (`ktype` in
   `codegen/lower/objects.rs`); these pin the C layout to the same numbers. */
_Static_assert(offsetof(KType, class_names) == 148, "KType.class_names moved");
_Static_assert(offsetof(KType, collection_size) == 152, "KType.collection_size moved");
_Static_assert(offsetof(KType, itable) == 160, "KType.itable moved");
_Static_assert(offsetof(KType, map_members) == 168, "KType.map_members moved");
_Static_assert(offsetof(KType, reference_context_offsets) == 176, "KType.reference_context_offsets moved");
_Static_assert(offsetof(KType, reference_context_count) == 184, "KType.reference_context_count moved");
_Static_assert(offsetof(KType, nominal) == 188, "KType.nominal moved");
_Static_assert(offsetof(KType, entry_members) == 192, "KType.entry_members moved");
_Static_assert(offsetof(KType, order_kind) == 200, "KType.order_kind moved");
_Static_assert(sizeof(KType) == 208, "KType changed size");

/* Marks a declaration whose function never leaves an exception pending: it does not call `kt_throw`
 * and nothing it calls does. Generated code skips the pending-exception check after a call to it.
 * The compiler reads this marker from this header, and a test checks the definitions, so remove
 * the marker from a function that starts to throw. The macro expands to nothing. */
#define KT_NEVER_THROWS

/* The walk member `field` of `type`, or of the nearest superclass that has one. A class of the
   program inherits the walk thunks of the class it extends, which dispatch VIRTUALLY on a slot
   every subclass table shares (see `KType::walk_iterator`), so a subclass of a library class is
   walked through its own `iterator()` or `get()` without a thunk of its own. NULL when no class
   up the chain has one. Identity is the `super` chain, never a name. */
#define KT_WALK(type, field)                                                                       \
    ({                                                                                             \
        const KType *kt_walk_type_ = (type);                                                       \
        while (kt_walk_type_ != NULL && kt_walk_type_->field == NULL) {                            \
            kt_walk_type_ = kt_walk_type_->super;                                                  \
        }                                                                                          \
        kt_walk_type_ == NULL ? NULL : kt_walk_type_->field;                                       \
    })
_Static_assert(offsetof(KMapMembers, entries) == 56, "KMapMembers.entries moved");

/* What a descriptor publishes about its class's names, in `KType.class_names`.

   UNPUBLISHED is the zero a descriptor gets by not saying: asking such a class for its names is a
   loud failure naming the descriptor, since any answer would be a guess. A MEMBER class — at top
   level or nested in another — has both names: `pkg.Outer.Inner` and `Inner`. A LOCAL class has
   only its simple name; Kotlin's `qualifiedName` is `null` for it. An ANONYMOUS object has
   neither. */
#define KT_CLASS_NAMES_UNPUBLISHED 0u
#define KT_CLASS_NAMES_MEMBER 1u
#define KT_CLASS_NAMES_LOCAL 2u
#define KT_CLASS_NAMES_ANONYMOUS 3u


typedef struct KObjectHeader {
    const KType *type;
} KObjectHeader;

/* kotlin.Any's three members, in the order every vtable begins with. */
#define KT_SLOT_EQUALS 0u    /* kt_boolean (*)(KRef self, KRef other) */
#define KT_SLOT_HASH_CODE 1u /* kt_int (*)(KRef self) */
#define KT_SLOT_TO_STRING 2u /* KRef (*)(KRef self) — a kotlin.String */
/* The two slots after `Any`'s in the vtable of every `Throwable` and of every class extending one:
   the getters of `message` and `cause`, which a class of the program may override. */
#define KT_SLOT_THROWABLE_MESSAGE 3u /* KRef (*)(KRef self) — a kotlin.String, or NULL */
#define KT_SLOT_THROWABLE_CAUSE 4u   /* KRef (*)(KRef self) — a kotlin.Throwable, or NULL */
/* ---- memory ---------------------------------------------------------------------------------- */

/* Record where the program's stack begins, and attach the calling thread as the first one that
   runs Kotlin, holding the mutator lock (`krusty_threads.c`). Roots are found by scanning the stack
   from the collector's own frame up to this address, so it must be called from the outermost frame
   BEFORE anything allocates; the generated entry point does so with the address of a local. */
void kt_runtime_init(void *stack_bottom);

/* Allocate `size` zeroed bytes (at least the header) for an object of `type`, collecting first if
   enough has been allocated since the last collection. Never returns NULL: exhaustion exits. */
KT_NEVER_THROWS void *kt_gc_allocate(const KType *type, uint32_t size);

/* Run a collection now. Automatic collections happen inside kt_gc_allocate. */
void kt_gc_collect(void);
/* The standard library's `GC.collect`, by the symbol its `@GCUnsafeCall` names. */
void Kotlin_native_internal_GC_collect(void *receiver);
/* The Native standard library's `getTimeNanos`, by the symbol its `@GCUnsafeCall` names. */
kt_long Kotlin_system_getSteadyTimeNanos(void);
/* `GCInfoBuilder.fill`: hands the last collection's statistics to the builder's exported setters. */
void Kotlin_Internal_GC_GCInfoBuilder_Fill(void *builder, int32_t id);

/* Register a global slot that may hold a reference, so it is treated as a root. Static storage
   is not scanned — a freestanding program has no portable way to find its own data section. The
   slot may be declared as any pointer type: the collector reads a root, a stack word, a field or
   an element as bytes, never through an lvalue of a type the slot was not declared with. */
void kt_gc_add_global_root(void **slot);

/* Introspection, for tests: allocated objects, bytes mapped for the heap, bytes held by allocated
   objects, and global slots registered as roots. */
size_t kt_gc_live_objects(void);
size_t kt_gc_heap_bytes(void);
size_t kt_gc_live_bytes(void);
size_t kt_gc_global_roots(void);

/* ---- values ---------------------------------------------------------------------------------- */

/* Every Kotlin reference is one of these. `NULL` is Kotlin's `null`. */
typedef struct KObject KObject;
typedef KObject *KRef;
/* The weak-reference table: the runtime side of `getWeakReferenceImpl`, and the library's
   exported factory it calls back. */
KRef Konan_getWeakReferenceImpl(KRef referent);
KRef makePermanentWeakReferenceImpl(KRef referent);

/* A FUNCTION VALUE's `invoke` is no vtable slot: a call through a function type goes to a stub per
   physical operand count that the final link writes from the function every lambda, callable
   reference and class implementing a function type records (`native::interface_calls`). The
   runtime calls function values of up to two operands, and so names those three stubs; nothing but
   a function value is ever handed to something that does. */
KRef kt_itf__1_function_0(KRef self);
KRef kt_itf__1_function_1(KRef self, KRef first);
KRef kt_itf__1_function_2(KRef self, KRef first, KRef second);

/* ---- classes ----------------------------------------------------------------------------------- */

/* The root of every class, defined by the runtime. Its vtable holds the defaults: `equals` is
   reference identity, `hashCode` derives from the object's address (valid because the collector
   never moves an object), `toString` is `<qualified name>@<hex hashCode>`. */
extern const KType kt_type_any;

/* The runtime's built-in value types, so emitted code can test `is String` and `as Int?`. */
extern const KType kt_type_string;
extern const KType kt_type_byte;
extern const KType kt_type_short;
extern const KType kt_type_int;
extern const KType kt_type_long;
extern const KType kt_type_char;
extern const KType kt_type_boolean;
extern const KType kt_type_float;
extern const KType kt_type_double;
extern const KType kt_type_unit;
/* `Nothing` has no instances; its descriptor exists for the classifier of a `KType` that names it. */
extern const KType kt_type_nothing;

/* The companion object of a built-in type. Declared in no file krusty compiles and carrying no
   state — every member of one is a constant the frontend folds — so the only observable thing about
   it is its IDENTITY, which `o === Int.Companion` asks about. One static object per companion, with
   a descriptor of its own so that `Int.Companion === Long.Companion` is false. */
extern const KType kt_type_byte_companion;
extern const KType kt_type_short_companion;
extern const KType kt_type_int_companion;
extern const KType kt_type_long_companion;
extern const KType kt_type_char_companion;
extern const KType kt_type_boolean_companion;
extern const KType kt_type_float_companion;
extern const KType kt_type_double_companion;
extern const KType kt_type_string_companion;
extern const KType kt_type_ubyte_companion;
extern const KType kt_type_ushort_companion;
extern const KType kt_type_uint_companion;
extern const KType kt_type_ulong_companion;

KRef kt_byte_companion(void);
KRef kt_short_companion(void);
KRef kt_int_companion(void);
KRef kt_long_companion(void);
KRef kt_char_companion(void);
KRef kt_boolean_companion(void);
KRef kt_float_companion(void);
KRef kt_double_companion(void);
KRef kt_string_companion(void);
KRef kt_ubyte_companion(void);
KRef kt_ushort_companion(void);
KRef kt_uint_companion(void);
KRef kt_ulong_companion(void);

/* `kotlin.Number` and `kotlin.Comparable` exist only as descriptors to point at: no value has one
   as its own type, and an `is` against either is answered by the interface list of the box. */
extern const KType kt_type_number;
extern const KType kt_type_comparable;
/* `kotlin.CharSequence`, which a `String` and a `StringBuilder` both point at. */
extern const KType kt_type_char_sequence;
/* `kotlin.text.Appendable`, which a `StringBuilder` points at. */
extern const KType kt_type_appendable;
/* `kotlin.ranges.ClosedRange`, which each of the runtime's ranges points at. */
extern const KType kt_type_closed_range;
/* The four unsigned integers. Each is a value class over a signed primitive and is carried as the
   machine integer it wraps, so a descriptor of its own is the only thing keeping a BOXED one from
   being an `Int`: `1u as? Int` must fail, and printing one must not print the signed number sharing
   its bits. */
extern const KType kt_type_ubyte;
extern const KType kt_type_ushort;
extern const KType kt_type_uint;
extern const KType kt_type_ulong;

/* An owning array: the header, the length, then `element_size` bytes per element beginning at the
   type's `instance_size`. Unsigned value-class views share this prefix, retaining an owning array
   instead of inline elements. */
typedef struct KArray {
    KObjectHeader header;
    kt_int length;
} KArray;

/* Allocate a zeroed array of `length` elements. Zero is the right initial value for every element
   kind Kotlin has here: `0`, `false`, `\u0000`, `0.0` and `null` are all zero bits. A negative
   length raises `IllegalArgumentException` and answers NULL, as Kotlin/Native's allocation does. */
KRef kt_array_new(const KType *type, kt_int length);

/* The owning signed/reference array, or the original signed array an unsigned value class wraps.
   Ordinary arrays are returned unchanged. */
KRef kt_array_storage(KRef array);

/* Wrap the selected unsigned array's exact signed carrier without copying or retagging it.
   A NULL carrier is preserved as NULL. */
KRef kt_unsigned_array_wrap(const KType *type, KRef storage);

/* Copy `source`'s elements into `destination` at `at`, answering where the next element goes. What
   a spread needs: `f(a, *xs, b)` builds one array whose size only run time knows. */
kt_int kt_array_copy_into(KRef destination, kt_int at, KRef source);

/* Kotlin/Native's `arrayCopy` of one specialized primitive array or `Array<Any?>`: `count` elements of `source`
   from `from` into `destination` at `to`. A range outside either array raises its
   `ArrayIndexOutOfBoundsException`, with no message, before anything is copied. The ranges may
   overlap within one array. */
void kt_array_copy_range(KRef source, kt_int from, KRef destination, kt_int to, kt_int count);

/* Kotlin/Native's `arrayFill`: write `value` to `from until to` of `array`. A range outside the
   array raises `IndexOutOfBoundsException`, and a start past the end `IllegalArgumentException`,
   before anything is written.
   One function per array kind; `Kotlin_Array_fillImpl` is the reference array's. */
void Kotlin_Array_fillImpl(KRef array, kt_int from, kt_int to, KRef value);
void Kotlin_BooleanArray_fillImpl(KRef array, kt_int from, kt_int to, kt_boolean value);
/* `ByteArray.decodeToString` over `start until start + size`: the bytes as a `String`, each maximal
   ill-formed subpart written as U+FFFD. */
KRef Kotlin_ByteArray_unsafeStringFromUtf8(KRef array, kt_int start, kt_int size);
KRef Kotlin_ByteArray_unsafeStringFromUtf8OrThrow(KRef array, kt_int start, kt_int size);
void Kotlin_ByteArray_fillImpl(KRef array, kt_int from, kt_int to, kt_byte value);
void Kotlin_CharArray_fillImpl(KRef array, kt_int from, kt_int to, kt_char value);
void Kotlin_ShortArray_fillImpl(KRef array, kt_int from, kt_int to, kt_short value);
void Kotlin_IntArray_fillImpl(KRef array, kt_int from, kt_int to, kt_int value);

/* The regex engine's canonical-decomposition seams (`kotlin.text.regex`), defined in
   `krusty_regex_decomposition.c`. The decomposition is the full canonical one of the code point;
   Hangul syllables have none here, the engine decomposes them itself. */
kt_int kt_regex_canonical_class(kt_int code_point);
kt_boolean kt_regex_has_single_codepoint_decomposition(kt_int code_point);
KRef kt_regex_decomposition(kt_int code_point);
kt_int kt_regex_decompose_string(KRef input, kt_int input_length, KRef output);
kt_int kt_regex_decompose_code_point(kt_int code_point, KRef output, kt_int from_index);
void Kotlin_LongArray_fillImpl(KRef array, kt_int from, kt_int to, kt_long value);
void Kotlin_FloatArray_fillImpl(KRef array, kt_int from, kt_int to, kt_float value);
void Kotlin_DoubleArray_fillImpl(KRef array, kt_int from, kt_int to, kt_double value);

/* An index outside `0 until size`: raises Kotlin's `IndexOutOfBoundsException`, with the JVM's
   wording, and returns; the caller returns too. */
void kt_index_out_of_bounds(kt_int index, kt_int size);

/* `Enum.toString()`: the constant's name, read from the storage `kotlin.Enum` contributes. */
KRef kt_enum_to_string(KRef self);

/* The `kotlin.Enum` marker every enum class descriptor has as its `super`. */
extern const KType kt_type_enum;

/* An exhaustive `when` none of whose branches matched after all: Kotlin's
   `NoWhenBranchMatchedException`, raised and returned from. */
void kt_no_when_branch_matched(void);

/* The failure `Color.valueOf` makes when no constant has that name. */
void kt_no_such_enum_constant(KRef name);

/* The array types, all runtime-owned: an array's descriptor depends on its element WIDTH, not on
   the element type a program wrote, so `Array<String>` and `Array<Foo>` share one. */
extern const KType kt_type_array; /* Array<T>: references */
extern const KType kt_type_byte_array;
extern const KType kt_type_short_array;
extern const KType kt_type_int_array;
extern const KType kt_type_long_array;
extern const KType kt_type_char_array;
extern const KType kt_type_boolean_array;
extern const KType kt_type_float_array;
extern const KType kt_type_double_array;
extern const KType kt_type_ubyte_array;
extern const KType kt_type_ushort_array;
extern const KType kt_type_uint_array;
extern const KType kt_type_ulong_array;

/* ---- lists --------------------------------------------------------------------------------- */

/* `kotlin.Function` and its arities. A function value is an object of a type of its own — one per
   lambda or callable reference — so an `is` against a function type cannot ask about that type. It
   asks about these markers, which every function value's descriptor names.

   Arity is what separates them: `f is Function0<*>` must be false of a `Function1`. Both the arity
   and the bare `Function` are named on each descriptor, because `KType.interfaces` is flattened
   and an interface's own bases are not walked. */
extern const KType kt_type_function;
extern const KType kt_type_function0;
extern const KType kt_type_function1;
extern const KType kt_type_function2;
extern const KType kt_type_function3;
extern const KType kt_type_function4;
extern const KType kt_type_function5;
extern const KType kt_type_function6;
extern const KType kt_type_function7;
extern const KType kt_type_function8;
extern const KType kt_type_function9;
extern const KType kt_type_function10;
extern const KType kt_type_function11;
extern const KType kt_type_function12;
extern const KType kt_type_function13;
extern const KType kt_type_function14;
extern const KType kt_type_function15;
extern const KType kt_type_function16;
extern const KType kt_type_function17;
extern const KType kt_type_function18;
extern const KType kt_type_function19;
extern const KType kt_type_function20;
extern const KType kt_type_function21;
extern const KType kt_type_function22;

/* Semantic source-arity markers for Kotlin suspend function types. */
extern const KType kt_type_suspend_function0;
extern const KType kt_type_suspend_function1;
extern const KType kt_type_suspend_function2;
extern const KType kt_type_suspend_function3;
extern const KType kt_type_suspend_function4;
extern const KType kt_type_suspend_function5;
extern const KType kt_type_suspend_function6;
extern const KType kt_type_suspend_function7;
extern const KType kt_type_suspend_function8;
extern const KType kt_type_suspend_function9;
extern const KType kt_type_suspend_function10;
extern const KType kt_type_suspend_function11;
extern const KType kt_type_suspend_function12;
extern const KType kt_type_suspend_function13;
extern const KType kt_type_suspend_function14;
extern const KType kt_type_suspend_function15;
extern const KType kt_type_suspend_function16;
extern const KType kt_type_suspend_function17;
extern const KType kt_type_suspend_function18;
extern const KType kt_type_suspend_function19;
extern const KType kt_type_suspend_function20;
extern const KType kt_type_suspend_function21;
extern const KType kt_type_suspend_function22;

/* Kotlin's reflection hierarchy, as far as a PROPERTY REFERENCE wears it. Each reference object
   has a type of its own — one per property — so an `is` against `KProperty0` cannot ask about that
   type and asks about these instead. The whole chain is named on each descriptor, because
   `KType.interfaces` is flattened and an interface's own bases are not walked. */
extern const KType kt_type_kannotated_element;
extern const KType kt_type_kdeclaration_container;
extern const KType kt_type_kcallable;
extern const KType kt_type_kfunction;
extern const KType kt_type_kproperty;
extern const KType kt_type_kproperty0;
extern const KType kt_type_kproperty1;
extern const KType kt_type_kproperty2;
extern const KType kt_type_kmutable_property;
extern const KType kt_type_kmutable_property0;
extern const KType kt_type_kmutable_property1;
extern const KType kt_type_kmutable_property2;

/* The collection interfaces as an `is` asks about them. A check names an interface, never the
   class of the list it holds, so every list class the runtime builds lists these (transitively, as
   `KType.interfaces` requires) and a class of the program that implements one names it too. None
   has instances of its own; each lists its own bases. */
extern const KType kt_type_iterator_interface;
extern const KType kt_type_list_iterator_interface;
extern const KType kt_type_mutable_iterator_interface;
extern const KType kt_type_mutable_list_iterator_interface;
extern const KType kt_type_iterable_interface;
extern const KType kt_type_mutable_iterable_interface;
extern const KType kt_type_collection_interface;
extern const KType kt_type_mutable_collection_interface;
extern const KType kt_type_list_interface;
extern const KType kt_type_mutable_list_interface;
extern const KType kt_type_random_access_interface;
extern const KType kt_type_set_interface;
extern const KType kt_type_mutable_set_interface;
extern const KType kt_type_map_interface;
extern const KType kt_type_platform_mutable_iterator_interface;
extern const KType kt_type_platform_mutable_list_iterator_interface;
extern const KType kt_type_platform_mutable_iterable_interface;
extern const KType kt_type_platform_mutable_collection_interface;
extern const KType kt_type_platform_mutable_list_interface;
extern const KType kt_type_platform_mutable_set_interface;
extern const KType kt_type_platform_mutable_map_interface;
extern const KType kt_type_platform_mutable_map_entry;
extern const KType kt_type_mutable_map_interface;

/* `listOf(...)` as a value: an immutable list over the `Array<T>` a vararg call already built,
   which is what Kotlin's own `listOf(vararg)` wraps too. Being immutable is what makes sharing
   that array sound — nothing a program can write through reaches it. It is a `List`, a
   `Collection`, an `Iterable` and `RandomAccess`, and not a `MutableList`: Kotlin/Native's
   `listOf(vararg)` answers an anonymous read-only `AbstractList`, which this class stands for. */
extern const KType kt_type_list;
/* The classes of the iterators of the runtime's lists, in one array; see its definition. */
enum {
    KT_LIST_ITERATOR,
    KT_ARRAY_LIST_ITERATOR,
    KT_READ_ONLY_LIST_ITERATOR,
    KT_ABSTRACT_LIST_ITERATOR,
    KT_LIST_ITERATOR_TYPE_COUNT,
};
extern const KType kt_list_iterator_types[KT_LIST_ITERATOR_TYPE_COUNT];
/* The view `List.subList` answers: the range of a list, reading the list as it is. A `List`, not a
   `MutableList`; its size is fixed, and a growable parent that changes shape after it was made
   makes each read raise `ConcurrentModificationException`. */
extern const KType kt_type_sub_list;
extern const KType kt_type_mutable_sub_list;

KRef kt_list_of(KRef elements);
/* The same list over an array the program can still write, whose writes the list shows. */
KRef kt_list_viewing(KRef elements);
KRef kt_list_empty(void);
/* `E.entries`: the read-only list over a fresh array of the constants, as a
   `kotlin.enums.EnumEntriesList`. Each enum's initializer builds one and keeps it. An `is` against
   `kotlin.enums.EnumEntries` names the interface descriptor. */
extern const KType kt_type_enum_entries_interface;
KRef kt_enum_entries_of(KRef values);
/* `xs.toList()` and `xs.reversed()` on an ARRAY: a snapshot of its elements as a list, each boxed
   on the way in. A snapshot rather than a view, which is Kotlin's own answer and is observable —
   writing through the array afterwards leaves the list as it was. */
KRef kt_array_to_list(KRef array);
KRef kt_array_reversed(KRef array);

/* `xs.reversedArray()`: a new ARRAY of the same element type, backwards, elements copied by the
   descriptor's stride so a primitive array stays primitive. */
KRef kt_array_reversed_array(KRef array);
/* An annotation member's array, by CONTENT — what Kotlin gives an annotation instance's `equals`,
   `hashCode` and `toString` for an array member, and what separates it from a data class's (that
   one compares arrays by identity). Each element is read through its box, so a `Float` element is
   compared and hashed on the total order. */
kt_boolean kt_array_content_equals(KRef left, KRef right);
kt_int kt_array_content_hash_code(KRef array);
KRef kt_array_content_to_string(KRef array);
KRef kt_list_single(KRef value);
kt_int kt_list_size(KRef list);
kt_boolean kt_list_is_empty(KRef list);
/* `Collection.size`: a list's, a set's or a map view's, decided by the descriptor. */
kt_int kt_collection_size(KRef collection);
kt_int kt_collection_size_or_default(KRef iterable, kt_int fallback);
/* Whether `value` is a collection this runtime made -- a list, a view of one, a list's iterator, a
   map, a set or a view of a map -- rather than an object of a class of the program, whichever unit laid that
   class out. A call through a collection interface asks this first: the runtime's entry point
   answers for what the runtime made, and the interface's own dispatch for everything else. */
KT_NEVER_THROWS kt_boolean kt_is_runtime_collection(KRef value);
kt_boolean kt_is_unsigned_array(KRef value);
kt_boolean kt_collection_is_empty(KRef collection);
kt_boolean kt_collection_contains_all(KRef self, KRef elements);
/* `MutableCollection`'s members over a growable list or a set (or a map view, which removes and
   clears through to its map); a read-only list throws `UnsupportedOperationException`. */
kt_boolean kt_mutable_collection_add(KRef self, KRef value);
kt_boolean kt_mutable_collection_remove(KRef self, KRef value);
kt_boolean kt_mutable_collection_remove_all(KRef self, KRef elements);
kt_boolean kt_mutable_collection_retain_all(KRef self, KRef elements);
void kt_mutable_collection_clear(KRef self);
kt_boolean kt_mutable_collection_add_all(KRef self, KRef elements);
kt_boolean kt_mutable_collection_add_all_reading_first(KRef self, KRef elements);
KRef kt_list_get(KRef list, kt_int index);
kt_int kt_list_get_int(KRef list, kt_int index);
kt_int kt_iterator_next_int(KRef iterator);
KRef kt_list_sub_list(KRef list, kt_int from, kt_int to);
/* `first()` / `last()`; both raise `NoSuchElementException` on an empty list, as Kotlin does. */
KRef kt_list_first(KRef list);
KRef kt_list_last(KRef list);
kt_int kt_list_index_of(KRef list, KRef value);
kt_int kt_list_last_index_of(KRef list, KRef value);
kt_boolean kt_list_contains(KRef list, KRef value);
KRef kt_list_iterator(KRef list);
KRef kt_list_list_iterator(KRef list, kt_int index);
KRef kt_list_list_iterator_from_start(KRef list);

/* ---- a growable list -------------------------------------------------------------------------

   `ArrayList`/`MutableList`: the same shape as an immutable list with a SIZE beside the storage,
   so every read above serves both. See the note on the definition. */
extern const KType kt_type_mutable_list;

kt_boolean kt_is_mutable_list(KRef value);
KRef kt_mutable_list_new(void);
KRef kt_mutable_list_with_capacity(kt_int capacity);
/* `ArrayList.build()`: the list a `buildList` block filled. */
KRef kt_mutable_list_build(KRef self);
/* A growable list holding a COPY of an array's elements. */
KRef kt_mutable_list_of(KRef elements);
KRef kt_mutable_list_single(KRef value);
KRef kt_iterable_read_only_list(KRef iterable);
/* `ArrayList(elements)`: a growable list holding a copy of any collection's elements. */
KRef kt_mutable_list_copy_of(KRef elements);
kt_boolean kt_mutable_list_add(KRef self, KRef value);
kt_boolean kt_mutable_list_add_int(KRef self, kt_int value);
kt_boolean kt_mutable_collection_add_int(KRef self, kt_int value);
void kt_mutable_list_add_at(KRef self, kt_int index, KRef value);
void kt_mutable_list_ensure_capacity(KRef self, kt_int minimum);
void kt_mutable_list_trim_to_size(KRef self);
/* Answers the element that was there, as Kotlin's `set` does. */
KRef kt_mutable_list_set(KRef self, kt_int index, KRef value);
KRef kt_mutable_list_remove_at(KRef self, kt_int index);
kt_boolean kt_mutable_list_remove(KRef self, KRef value);
/* `removeAll` / `retainAll`: whether the list changed. See the definitions. */
kt_boolean kt_mutable_list_remove_all(KRef self, KRef elements);
kt_boolean kt_mutable_list_retain_all(KRef self, KRef elements);
void kt_mutable_list_clear(KRef self);
void kt_mutable_list_add_all(KRef self, KRef elements);
/* `addAll(index, elements)`: whether the argument held any element. */
kt_boolean kt_mutable_list_add_all_at(KRef self, kt_int index, KRef elements);
kt_boolean kt_mutable_list_add_all_at_reading_first(KRef self, kt_int index, KRef elements);
kt_boolean kt_list_iterator_has_next(KRef iterator);
KRef kt_list_iterator_next(KRef iterator);
/* `ListIterator`'s members over a list's iterator. `kt_list_iterator_at` is `listIterator(index)`. */
KRef kt_list_iterator_at(KRef list, kt_int index);
kt_boolean kt_list_iterator_has_previous(KRef iterator);
KRef kt_list_iterator_previous(KRef iterator);
kt_int kt_list_iterator_next_index(KRef iterator);
kt_int kt_list_iterator_previous_index(KRef iterator);
void kt_list_iterator_set(KRef iterator, KRef element);
void kt_iterator_remove(KRef iterator);
kt_boolean kt_is_map_iterator(KRef value);
void kt_map_iterator_remove(KRef iterator);
void kt_list_iterator_add(KRef iterator, KRef element);

/* Iteration through a receiver the generator could only type by the INTERFACE, where either of the
   two iterable things this runtime has may turn up. The descriptor decides which, and `next`
   answers a reference because an interface-typed receiver has its element type erased. */
KRef kt_iterable_iterator(KRef iterable);
KRef kt_iterable_iterator_in_frame(void *frame, KRef iterable);
kt_boolean kt_iterator_has_next(KRef iterator);
KRef kt_iterator_next(KRef iterator);

/* The two walks a program hands a function value. Declared on `Iterable`, so they are answered for
   whichever iterable the receiver holds, by the same dispatch iteration itself goes through. */
KRef kt_iterable_map(KRef iterable, KRef transform);

/* `xs.joinToString()` with every parameter left at its default: `", "` between the elements,
   nothing around them, no limit, and each element rendered by its own `toString`. Only that form
   is realized; a call that passes anything declines at the call site, where the argument it passed
   is still visible. */
KRef kt_iterable_join_to_string(KRef iterable);

/* `xs.withIndex()` and the pair it yields.
   The result is an ITERABLE, not a list: `withIndex` is lazy in Kotlin, and the walk it wraps may
   be one a program stops early. Iterating it counts as it goes and yields one `IndexedValue` per
   element — a Kotlin data class, so its `equals`, `hashCode` and `toString` are the data class's
   and not identity's. */
KRef kt_iterable_with_index(KRef iterable);

/* `xs.isEmpty()` / `xs.isNotEmpty()` on an ARRAY, and `xs.toTypedArray()` on anything walkable. */
kt_boolean kt_array_is_empty(KRef array);
kt_boolean kt_array_is_not_empty(KRef array);
KRef kt_iterable_to_typed_array(KRef iterable);

/* `xs.asSequence()`: the source, kept until somebody asks for an iterator. Lazy like `withIndex`,
   and its own type — what separates a `Sequence` from an `Iterable` here is which members may be
   asked of it. Every walk this runtime has is EAGER, and an eager `map` on a sequence is not
   Kotlin's, so a sequence is offered only its iterator and the lazy `withIndex`; the rest decline
   at the call site. `equals`/`hashCode` are identity, which is what `Sequence` answers. */
extern const KType kt_type_sequence;
KRef kt_sequence_of(KRef source);
kt_boolean kt_is_sequence(KRef value);
KRef kt_indexed_value(kt_int index, KRef value);
kt_int kt_indexed_value_index(KRef self);
KRef kt_indexed_value_value(KRef self);
void kt_iterable_for_each(KRef iterable, KRef action);

/* The other walks Kotlin declares over `Iterable`. Each takes the receiver and, where it has one,
   the function value the program wrote — whose answer arrives boxed, because a function value's
   `invoke` hands back a reference whatever its declared return type is.

   `any`, `all` and `none` stop at the first element that settles the question, which Kotlin
   promises and a predicate with a side effect can observe. `filter` asks its predicate once per
   element for the same reason. `first`/`last` with a predicate raise `NoSuchElementException` when
   nothing matches; the `OrNull` form answers NULL. */
kt_boolean kt_iterable_any(KRef iterable, KRef predicate);
kt_boolean kt_iterable_all(KRef iterable, KRef predicate);
kt_boolean kt_iterable_none(KRef iterable, KRef predicate);
kt_boolean kt_iterable_is_not_empty(KRef iterable);
kt_boolean kt_iterable_is_empty(KRef iterable);
kt_int kt_iterable_count(KRef iterable);
kt_int kt_iterable_count_matching(KRef iterable, KRef predicate);
KRef kt_iterable_filter(KRef iterable, KRef predicate);
KRef kt_iterable_filter_not(KRef iterable, KRef predicate);
KRef kt_iterable_first_matching(KRef iterable, KRef predicate);
KRef kt_iterable_first_or_null(KRef iterable, KRef predicate);
KRef kt_iterable_first(KRef iterable);
KRef kt_iterable_last(KRef iterable);
KRef kt_iterable_last_matching(KRef iterable, KRef predicate);
KRef kt_iterable_fold(KRef iterable, KRef initial, KRef operation);
void kt_iterable_for_each_indexed(KRef iterable, KRef action);
KRef kt_iterable_to_list(KRef iterable);
KRef kt_iterable_reversed(KRef iterable);
kt_int kt_iterable_index_of(KRef iterable, KRef value);
kt_boolean kt_iterable_contains(KRef iterable, KRef value);

/* `xs.sumOf { … }`, one per width the selector may answer: the answer's type is the selector's,
   and summing at one width and narrowing afterwards would give a different answer on overflow. */
kt_int kt_iterable_sum_of_int(KRef iterable, KRef selector);
kt_long kt_iterable_sum_of_long(KRef iterable, KRef selector);
kt_double kt_iterable_sum_of_double(KRef iterable, KRef selector);

/* `xs + x` and `xs + ys`: a NEW read-only list. Which one a call means is decided by the CALLER
   from the declaration's physical parameter, as it is for `plusAssign`. */
KRef kt_iterable_plus_element(KRef iterable, KRef element);
KRef kt_iterable_plus_all(KRef iterable, KRef tail);

/* ---- pairs --------------------------------------------------------------------------------- */

/* `a to b`: two references, with the three `kotlin.Any` members answering componentwise the way
   Kotlin's data class does. A member whose first component's call throws returns with that
   exception pending and never asks the second. `Triple` is not one of these and is not realized. */
extern const KType kt_type_pair;

KRef kt_pair_of(KRef first, KRef second);
KRef kt_pair_first(KRef pair);
KRef kt_pair_second(KRef pair);

/* ---- ranges ---------------------------------------------------------------------------------- */

/* `1..3`, `a..<b`, `'a'..'z'` as a VALUE. The three closed integral ranges share one shape — two
   bounds — and differ only by descriptor, which is what `equals`, `hashCode` and `toString` read to
   answer the way the Kotlin declaration each stands for does. The bounds are kept at 64 bits for
   all three so one struct serves them; the narrower two are stored sign- or zero-extended exactly
   as their Kotlin type reads them, so a comparison at this width answers what one at their own
   width would. */
typedef struct KRange {
    KObjectHeader header;
    kt_long first;
    /* The last ELEMENT, already brought onto the step: `1..10 step 3` ends at 10 and `1..9 step 3`
       ends at 7, so iterating is "walk from `first` by `step` until past `last`" with no remainder
       to think about at each turn. Kotlin normalizes the same way, and it is observable —
       `(1..9 step 3).last` is 7. */
    kt_long last;
    /* Never zero. `1` for a plain range, so one struct serves a range and a progression and every
       reader below serves both; `a downTo b` and `reversed()` make it negative. */
    kt_long step;
} KRange;

/* The DESCRIPTOR says whether a `KRange` is a range — what `..` and `until` answer — or a
   progression — what `step`, `downTo` and `reversed()` answer. The step cannot say so: `1..3 step
   1` steps by one and is an `IntProgression`, which renders `1..3 step 1`. Each range's `super` is
   its element's progression, as `IntRange : IntProgression` is in Kotlin. */
extern const KType kt_type_int_progression;
extern const KType kt_type_long_progression;
extern const KType kt_type_char_progression;
extern const KType kt_type_uint_progression;
extern const KType kt_type_ulong_progression;
extern const KType kt_type_int_range;
extern const KType kt_type_long_range;
extern const KType kt_type_char_range;
/* Kotlin declares only these two unsigned ranges: `UByte.rangeTo` and `UShort.rangeTo` both answer
   a `UIntRange`, so the four unsigned scalars need no more than the pair. Their bounds are read
   UNSIGNED, which for `ULongRange` is the difference between `18446744073709551615uL` and `-1`. */
extern const KType kt_type_uint_range;
extern const KType kt_type_ulong_range;

/* `first..last`. An empty range is one whose `first` exceeds its `last`, which is a value, not an
   error: `3..1` is the empty range and Kotlin says so. */
KRef kt_int_range(kt_int first, kt_int last);
KRef kt_long_range(kt_long first, kt_long last);
KRef kt_char_range(kt_char first, kt_char last);

/* `IntProgression(first, last, step)` and its kin, with Kotlin's constructor checks: a zero step,
   or the step type's minimum, is its `IllegalArgumentException`. `last` is normalized to the last
   element on the step, as `IntProgression.last` is. */
KRef kt_int_progression(kt_int first, kt_int last, kt_int step);
KRef kt_long_progression(kt_long first, kt_long last, kt_long step);
KRef kt_char_progression(kt_char first, kt_char last, kt_int step);
KRef kt_uint_progression(kt_int first, kt_int last, kt_int step);
KRef kt_ulong_progression(kt_long first, kt_long last, kt_long step);

/* `first..<last` / `first until last`. Kotlin answers the EMPTY range rather than wrapping when
   `last` is the element type's minimum, so the half-open form is a function and not `last - 1`. */
KRef kt_int_range_until(kt_int first, kt_int last);
KRef kt_long_range_until(kt_long first, kt_long last);
KRef kt_char_range_until(kt_char first, kt_char last);

/* The unsigned pair, bounds already zero-extended by the caller. `until` answers the empty range
   at a last bound of ZERO — an unsigned type's minimum — rather than at the signed minimum. */
KRef kt_uint_range(kt_int first, kt_int last);
KRef kt_ulong_range(kt_long first, kt_long last);
KRef kt_uint_range_until(kt_int first, kt_int last);
KRef kt_ulong_range_until(kt_long first, kt_long last);

/* `value in range`. The caller widens its own element to 64 bits — signed for `Int` and `Long`,
   unsigned for `Char`, `UInt` and `ULong` — which is the same widening the bounds were stored
   with. On a PROGRESSION this is Kotlin's `Iterable.contains`: a question its `Int`-indexed walk
   cannot answer before index 2^31 throws `ArithmeticException("Index overflow has happened.")`,
   with `false` returned beside it. */
kt_boolean kt_range_contains(KRef range, kt_long value);
/* `range.first` / `range.last` / `range.start` / `range.endInclusive`, at the range's own width. */
kt_long kt_range_first(KRef range);
kt_long kt_range_last(KRef range);
kt_long kt_range_step_value(KRef range);
kt_boolean kt_range_is_empty(KRef range);


/* `for (x in range)` over a range the program materialized. The iterator is its own object because
   the loop reads it twice per step; a range iterated straight from a literal never becomes one,
   because checked common IR preserves that literal as a range-loop operation for this backend to
   realize directly, without materializing a range object. */
KRef kt_range_iterator(KRef range);

/* ---- progressions ---------------------------------------------------------------------------

   `step`, `downTo` and `reversed` answer a PROGRESSION: the same struct as a range under its own
   descriptor (`kt_type_int_progression` and its kin), so `first`, `last`, `isEmpty` and iteration
   are the ones above, and only the three `kotlin.Any` members and class identity differ. The
   iterator either hands out is Kotlin's concrete `IntProgressionIterator` (or its Long, Char,
   UInt or ULong twin). A step of zero is
   Kotlin's `IllegalArgumentException`, and the step given to `step` is its magnitude — `a downTo b
   step 2` descends by two, because the receiver's direction is what decides. */
KRef kt_range_step(KRef range, kt_long step);
KRef kt_range_reversed(KRef range);
KRef kt_int_range_down_to(kt_int first, kt_int last);
KRef kt_long_range_down_to(kt_long first, kt_long last);
KRef kt_char_range_down_to(kt_char first, kt_char last);
KRef kt_uint_range_down_to(kt_int first, kt_int last);
KRef kt_ulong_range_down_to(kt_long first, kt_long last);
kt_int kt_progression_last_int(kt_int first, kt_int last, kt_int step);
kt_long kt_progression_last_long(kt_long first, kt_long last, kt_long step);
kt_int kt_progression_last_uint(kt_int first, kt_int last, kt_int step);
kt_long kt_progression_last_ulong(kt_long first, kt_long last, kt_long step);
kt_boolean kt_range_iterator_has_next(KRef iterator);
kt_long kt_range_iterator_next(KRef iterator);

/* Defaults, callable directly for `super.toString()` and friends. */
kt_boolean kt_any_equals(KRef self, KRef other);
kt_int kt_any_hash_code(KRef self);
/* The standard library's `identityHashCode`, by the symbol its `@GCUnsafeCall` names. */
kt_int Kotlin_Any_hashCode(KRef self);
KRef kt_any_to_string(KRef self);

/* `a.equals(b)` and `a.hashCode()` through the receiver's vtable; null-safe in Kotlin's sense
   (`null` equals only `null`, and hashes to 0). */
kt_boolean kt_equals(KRef a, KRef b);
kt_boolean kt_equals_of_receiver(KRef a, KRef b);
kt_int kt_hash_code(KRef value);

/* `obj is type`: false for null, else true when `type` is on the object's superclass chain. */
KT_NEVER_THROWS kt_boolean kt_is_instance(KRef object, const KType *type);
/* `obj as type?` — null passes; `obj as type` — null fails; `obj as? type` — the object or null.
   A failed cast raises `ClassCastException` naming both classes, and `null as T` for a non-null
   `T` raises `NullPointerException` naming the target, both with kotlinc's wording; each returns
   its operand, which the caller never reads before it checks the pending slot. */
KRef kt_cast(KRef object, const KType *type);
KRef kt_cast_non_null(KRef object, const KType *type);
/* A non-null cast to an erased type parameter: `null` fails with the rendered `target` in the
   message, and anything else passes, since no descriptor is left to test against. */
KRef kt_cast_non_null_erased(KRef object, const char *target, kt_int target_length);
KRef kt_safe_cast(KRef object, const KType *type);

/* `x!!` — yields `x`, or, when it is null, raises Kotlin's `NullPointerException` and returns the
   null, which the caller never reads before it checks the pending slot. */
KRef kt_not_null(KRef value);

/* The vtable entry for an abstract method: never reached in a type-correct program, but a loud
   failure rather than a jump through NULL. */
void kt_abstract_method_called(void);

/* The standard-library throws a program writes on purpose: `TODO()`, `error(message)`, and a
   failed `require`/`check`. Each raises the exception Kotlin specifies — `NotImplementedError`,
   `IllegalStateException`, `IllegalArgumentException` — with Kotlin's own message, the program's
   message rendered the way `"$message"` renders it, and returns. A message whose `toString` raises
   propagates that exception instead, which is what Kotlin's does. */
void kt_not_implemented(void);
void kt_not_implemented_reason(KRef reason);
void kt_illegal_state(KRef message);
void kt_require(kt_boolean value);
void kt_check(kt_boolean value);

/* `kotlin.collections.throwIndexOverflow()`, which an inline stdlib body splices into its caller:
   `throw ArithmeticException("Index overflow has happened.")`. */
void kt_throw_index_overflow(void);
/* Kotlin's `assert`, on the FAILING side only: the caller branches on the condition, which is what
   keeps `lazyMessage` from being computed on the passing path. The message arrives as the FUNCTION
   and is invoked here; NULL is the form that wrote none, whose text Kotlin fixes. */
void kt_assertion_failed(KRef lazy_message);
void kt_nothing_value_returned(void);
/* A member access on `null`: raises Kotlin's `NullPointerException`, with no message, and returns;
   the caller returns too, and its caller's check of the pending slot propagates it. */
void kt_null_receiver(void);

static inline const KType *kt_type_of(KRef object) {
    return ((const KObjectHeader *)object)->type;
}

/* The implementation of `slot` for `receiver`'s dynamic type; for a `null` receiver, NULL, with
   `NullPointerException` raised and nothing read through the null.

   The emitter's obligation, at EVERY call through a dispatched member: dispatch; then check the
   pending slot, and when an exception is pending, propagate it and make no call; only then cast
   the result to the slot's own signature and call it, passing `receiver` as the first argument.
   So nothing is ever called through NULL, and no call is made through a function type other than
   the member's own, which C leaves undefined. The NULL is a sentinel for the check to stop at, not
   a member: a call site that skipped the check would jump to address zero. */
static inline kt_fn kt_dispatch(KRef receiver, uint32_t slot) {
    if (receiver == NULL) {
        kt_null_receiver();
        return NULL;
    }
    return kt_type_of(receiver)->vtable[slot];
}

/* Construct a `String` over a UTF-8 literal. The bytes are borrowed, not copied: emitted code only
   ever passes string literals with static storage duration, and the string records that it owns
   no heap text. */
KRef kt_string_utf8(const char *bytes, kt_int byte_length);
void *kt_string_to_c(KRef text);
void Kotlin_interop_free(void *address);

/* `a + b` on strings, after both operands have been rendered. */
KRef kt_string_plus(KRef a, KRef b);

/* `String.length` — a count of UTF-16 CODE UNITS, which a UTF-8 string does not store. */
kt_int kt_string_length(KRef self);

/* Whether this is the runtime's own string or builder. */
kt_boolean kt_has_text_storage(KRef object);

/* Whether the runtime can index this text through its storage or an installed thunk. */
kt_boolean kt_has_text_index(KRef object);

/* `s[index]` — the UTF-16 code unit at `index`, walking the UTF-8 bytes to find it. */
kt_char kt_string_get(KRef self, kt_int index);

/* `s.substring(start, end)` and `s.subSequence(start, end)`, both by UTF-16 unit as Kotlin indexes,
   on a `String` or a `StringBuilder`. A string's result SHARES its storage — a substring is a view,
   and the text it names is already there; a builder's is a copy, because the next `append` may
   rewrite what a view would name. A bound BETWEEN the halves of a surrogate pair answers the half
   on its side of the bound, stored as the three bytes its code unit encodes to, as on the JVM. */
KRef kt_string_substring(KRef self, kt_int start, kt_int end);

/* Kotlin/Native's `unsafeStringFromCharArray(chars, start, size)`: the string of `size` UTF-16
   units of the `CharArray` from `start`, whose bounds the caller has proven. */
KRef kt_string_from_char_array(KRef chars, kt_int start, kt_int size);

/* Kotlin/Native's `toCharArray(string, destination, destinationOffset, start, size)`: the `size`
   UTF-16 units of `string` from `start`, written into the `CharArray` `destination` from
   `destinationOffset`, and `destination` itself, whose bounds the caller has proven. It allocates
   nothing. */
KRef kt_string_to_char_array(KRef text, KRef destination, kt_int destination_offset, kt_int start,
                             kt_int size);

/* Kotlin/Native's `Kotlin_String_replace`: `self` with every UTF-16 unit equal to `old_char`
   replaced by `new_char`; a string holding none comes back as itself. */
KRef kt_string_replace_char(KRef self, kt_char old_char, kt_char new_char);

/* `s.substring(start)`: from there to the end. */
KRef kt_string_substring_from(KRef self, kt_int start);

/* `a.compareTo(b)`, by UTF-16 code unit: the difference of the first units that differ, or of the
   lengths when one string is a prefix of the other, or only its sign where the program reproduces
   kotlinc-native's library (`KT_LIBRARY_STRING_ORDER_IS_SIGN`). */
kt_int kt_string_compare_to(KRef a, KRef b);

/* The selected kotlinc-native stdlib behaviours, one bit each. A generated program sets them
   before initialization. Standalone runtime users start with KT_DEFAULT_LIBRARY_QUIRKS. */
enum {
    /* `Quirk::StringCompareToAnswersOnlyTheSign`. */
    KT_LIBRARY_STRING_ORDER_IS_SIGN = 1,
    /* `Quirk::StringBuilderReversedRangeIsIllegalArgument`. */
    KT_LIBRARY_BUILDER_REVERSED_RANGE_IS_ILLEGAL_ARGUMENT = 2,
    /* `Quirk::FunctionReferenceEqualityAsksItsReceiver`. */
    KT_LIBRARY_REFERENCE_EQUALITY_ASKS_RECEIVER = 4,
    /* The integral ranges inherit progression equality and hashing from Kotlin 2.5. */
    KT_LIBRARY_RANGES_USE_PROGRESSION_MEMBERS = 8,
    /* `Quirk::NativeEncodesALoneSurrogateAsTheReplacementCharacter`. */
    KT_LIBRARY_ENCODES_LONE_SURROGATE_AS_REPLACEMENT = 16,
    /* `Quirk::ArrayListAddAllAsksItsArgumentsSize`. */
    KT_LIBRARY_ADD_ALL_ASKS_ITS_ARGUMENTS_SIZE = 32,
    /* `Quirk::NativeListKeepsBoxedInts`: a list keeps the box it was given, never raw numbers. */
    KT_LIBRARY_LISTS_KEEP_BOXED_INTS = 64,
};

/* The library behaviours `kt_runtime_library_quirks` set. */
kt_boolean kt_library_quirk(kt_int quirk);
void kt_runtime_library_quirks(kt_int quirks);

/* Whether `length` UTF-16 units of `self` from `self_offset` equal `other`'s from `other_offset`;
   both ranges are already within their strings (Kotlin/Native's `unsafeRangeEquals`). */
kt_boolean kt_string_range_equals(KRef self, kt_int self_offset, KRef other, kt_int other_offset,
                                  kt_int length);

/* Kotlin/Native's `indexOfString` and `indexOfChar`: the first UTF-16 unit offset at or after
   `from` (a negative start counts from zero) where `other` or `ch` occurs, or -1. */
kt_int kt_string_index_of_string(KRef self, KRef other, kt_int from);
kt_int kt_string_index_of_char(KRef self, kt_char ch, kt_int from);
kt_int kt_string_last_index_of_char(KRef self, kt_char ch, kt_int from);

/* `s.removeSuffix(suffix)`: the receiver without it, cut by UTF-16 unit as `endsWith` and
   `substring` are; either may be a `StringBuilder`. A string that does not end there comes back
   as itself, and a builder as a copy of its text. */
KRef kt_string_remove_suffix(KRef self, KRef suffix);

/* `s.isEmpty()` / `s.isNotEmpty()`: a text has zero UTF-16 units exactly when it has zero bytes. */
kt_boolean kt_string_is_empty(KRef self);
kt_boolean kt_string_is_not_empty(KRef self);

/* `s.isBlank()` / `s.isNotBlank()`: empty, or whitespace all the way through. Whitespace is
   Kotlin's `Char.isWhitespace()`, which is the UNION of Java's `isWhitespace` and `isSpaceChar`. */
kt_boolean kt_string_is_blank(KRef self);
kt_boolean kt_string_is_not_blank(KRef self);

/* `s.trim()`, `s.trimStart()`, `s.trimEnd()`: the receiver without whitespace at the named end.
   Like `substring`, the result shares a STRING receiver's storage; a builder's text is copied,
   because a later `append` may replace the array it lives in. */
KRef kt_string_trim(KRef self);
KRef kt_string_trim_start(KRef self);
KRef kt_string_trim_end(KRef self);

/* `s.startsWith(prefix)`, `s.endsWith(suffix)`, `s.contains(other)`, by UTF-16 unit: `"😀"` holds
   and ends with its own low half. Bytes settle them while neither text holds a lone surrogate.
   Only the case-SENSITIVE forms arrive: the generator declines `ignoreCase = true`, which asks
   about Unicode case folding rather than about text. */
kt_boolean kt_string_starts_with(KRef self, KRef prefix);
kt_boolean kt_string_ends_with(KRef self, KRef suffix);
kt_boolean kt_string_contains(KRef self, KRef other);

/* `s.repeat(n)`; a negative count is Kotlin's `IllegalArgumentException`. */
KRef kt_string_repeat(KRef self, kt_int count);

/* `s.reversed()`, by CHARACTER — a surrogate pair stays together, as Kotlin's own answer does. */
KRef kt_string_reversed(KRef self);

/* `s.first()` / `s.last()`; both raise `NoSuchElementException` on empty text, as Kotlin does. */
kt_char kt_string_first(KRef self);
kt_char kt_string_last(KRef self);

/* A string LITERAL, interned: equal literals are ONE object, as Kotlin promises. `slot` is a static
   per distinct text; see the definition for why the root is registered before the allocation. */
KT_NEVER_THROWS KRef kt_string_literal(const char *bytes, kt_int length, KRef *slot);

/* `Any?.toString()` — also what a string template calls on each interpolated value. */
KRef kt_to_string(KRef value);

/* ---- string builders ------------------------------------------------------------------------ */

/* `kotlin.text.StringBuilder`: a growable UTF-8 buffer. Its `equals` and `hashCode` are identity,
   which is what Kotlin answers -- only `toString` is its own. Every question about its CONTENT --
   `length`, `sb[i]`, iterating it, comparing it -- goes through the `String` entry points, which
   answer for either shape. */
extern const KType kt_type_string_builder;

/* `StringBuilder()` and `StringBuilder(capacity)`. A capacity is a hint; a negative one throws
   `IllegalArgumentException` with no message, as Kotlin/Native's builder does. */
KRef kt_string_builder_new(void);
KRef kt_string_builder_with_capacity(kt_int capacity);

/* `StringBuilder(text)`: a builder holding a COPY of it. When `text` is the program's own
   `CharSequence` and its `length` or `get` throws, no builder is made: NULL, exception pending. */
KRef kt_string_builder_with_text(KRef text);

/* `sb.append(value)`, answering the RECEIVER so a chain of them reads as one expression. The value
   is rendered the way `"$value"` would render it, through its own `toString`. */
KRef kt_string_builder_append(KRef self, KRef value);
KRef kt_string_builder_append_chars(KRef self, KRef chars);

/* `sb.appendLine(value)` and `sb.appendLine()`. The line separator is `\n` on every target, which
   is what Kotlin specifies rather than the platform's. When the value's `toString` throws, neither
   the value nor the newline is added. */
KRef kt_string_builder_append_line(KRef self, KRef value);
KRef kt_string_builder_append_line_chars(KRef self, KRef chars);
KRef kt_string_builder_append_new_line(KRef self);

/* `sb.append(value, startIndex, endIndex)`: the UTF-16 units of `value ?: "null"` in that range,
   bounds-checked as Kotlin/Native's builder checks them, answering the receiver. The bounds arrive
   boxed. When a bound is refused, or the value's own `length` or `get` throws, the exception is
   pending and the builder holds what it held. */
KRef kt_string_builder_append_range(KRef self, KRef value, KRef start_index, KRef end_index);

/* `sb.insert(index, value)`: the value's text placed at the UTF-16 unit `index`, answering the
   receiver; an index outside `0..length` raises with the builder unchanged. */
KRef kt_string_builder_insert(KRef self, kt_int index, KRef value);
KRef kt_string_builder_insert_chars(KRef self, kt_int index, KRef chars);

/* `sb.deleteAt(index)`: the UTF-16 unit at `index` removed, answering the receiver; an index outside
   `0 until length` raises with the builder unchanged. */
KRef kt_string_builder_delete_at(KRef self, kt_int index);

/* `sb.setLength(n)`, by UTF-16 unit as Kotlin counts: shorter truncates, longer pads with NUL. */
void kt_string_builder_set_length(KRef self, kt_int length);

/* `sb[index] = value`: the UTF-16 unit at `index` replaced; an index outside `0 until length`
   raises with the builder unchanged. */
void kt_string_builder_set(KRef self, kt_int index, kt_char value);
KRef kt_string_builder_reverse(KRef self);

/* Whether a value is one, for the entry points that serve both shapes. */
kt_boolean kt_is_string_builder(KRef value);

/* ---- maps and sets ---------------------------------------------------------------------------

   Kotlin/Native's `HashMap` and `HashSet`, which `LinkedHashMap` and `LinkedHashSet` are type
   aliases for: keys and values in insertion order, found through an open-addressed hash array. A
   lookup asks the key's `hashCode` and then each probed STORED key's `equals` of it; every map
   iterates in insertion order. `keys`, `values` and `entries` are live views, and an entry is an
   `EntryRef` onto the map. `krusty_maps.c` says which calls into the program each member makes.
   With nothing to hold, `mapOf` and `setOf` answer the stdlib's shared read-only `EmptyMap` and
   `EmptySet` instead, which every read-only member here answers for too. */
/* `HashMap`, what `mapOf` of at least one pair, `mutableMapOf`, `hashMapOf` and `linkedMapOf`
   answer. */
extern const KType kt_type_hash_map;
/* `HashSet`, what `setOf` of at least one element, `mutableSetOf`, `hashSetOf` and `linkedSetOf`
   answer. */
extern const KType kt_type_hash_set;
/* `Map.Entry` and `MutableMap.MutableEntry`, the interfaces an entry implements. */
extern const KType kt_type_map_entry;
extern const KType kt_type_map_entry_ref;
extern const KType kt_type_mutable_map_entry;

/* A `HashMap` or `EmptyMap`. */
kt_boolean kt_is_map(KRef value);
/* A set, `EmptySet`, or a map's `keys` or `entries`. */
kt_boolean kt_is_set(KRef value);
/* What a map, a set or a view holds, in iteration order, as a fresh list: a map's keys, and what a
   set or a view yields. */
KRef kt_map_keys_list(KRef self);

/* `LinkedHashMap()`, `LinkedHashSet()`, `HashMap()`, `HashSet()` -- one class each pair -- and the
   latter two with an initial capacity, which Kotlin rejects when negative. */
KRef kt_map_new(void);
KRef kt_set_new(void);
KRef kt_hash_map_new(void);
KRef kt_hash_set_new(void);
KRef kt_hash_map_with_capacity(kt_int capacity);
KRef kt_hash_set_with_capacity(kt_int capacity);
KRef kt_hash_set_build(KRef self);
kt_boolean kt_set_check_mutable(KRef self);
KRef kt_hash_map_build(KRef self);
/* `emptyMap()` and `emptySet()`, and so `mapOf()` and `setOf()`: the one read-only `EmptyMap` and
   `EmptySet`, the same object on every call. Neither is a `MutableMap` or `MutableSet`, so no
   member that writes is ever handed one. */
KRef kt_map_empty(void);
KRef kt_set_empty(void);
/* `mapOf(a to b, …)` / `setOf(a, …)` / `hashMapOf(…)` / `hashSetOf(…)`, from the array a vararg
   call already packed. The contents are copied in: the array belongs to the caller, and a map can
   be written through. `mapOf` and `setOf` of an empty array answer `EmptyMap` and `EmptySet`, as
   Kotlin's do; `hashMapOf` and `hashSetOf` always answer a new map or set. */
KRef kt_map_of(KRef pairs);
KRef kt_set_of(KRef elements);
KRef kt_hash_map_of(KRef pairs);
KRef kt_hash_set_of(KRef elements);
/* `mapOf(a to b)`: the one-pair form Kotlin declares beside the vararg one. */
KRef kt_map_of_pair(KRef pair);

/* The size of a map, a set or a view. */
kt_int kt_map_size(KRef self);
kt_boolean kt_map_is_empty(KRef self);
/* `m[k]`, NULL for an absent key — which is why Kotlin declares `Map.get` nullable. */
KRef kt_map_get(KRef self, KRef key);
KRef kt_map_get_or_default(KRef self, KRef key, KRef fallback);
/* `put` answers the value that was there; `set` is `m[k] = v` and answers `Unit`. An existing key
   keeps its index, and so its position. */
KRef kt_map_put(KRef self, KRef key, KRef value);
void kt_map_set(KRef self, KRef key, KRef value);
void kt_map_put_all(KRef self, KRef other);
KRef kt_map_remove(KRef self, KRef key);
void kt_map_clear(KRef self);
kt_boolean kt_map_contains_key(KRef self, KRef key);
kt_boolean kt_map_contains_value(KRef self, KRef value);
/* `get` and `containsKey` at a site whose key is a number not yet boxed: the answer the generic
   entry gives for that number's box, without making one where the map can be asked without. */
KRef kt_map_get_long(KRef self, kt_long key);
KRef kt_map_get_int(KRef self, kt_int key);
kt_boolean kt_map_contains_key_long(KRef self, kt_long key);
kt_boolean kt_map_contains_key_int(KRef self, kt_int key);
/* The views, the same object on every call. */
KRef kt_map_keys(KRef self);
KRef kt_map_values(KRef self);
KRef kt_map_entries(KRef self);

/* A set's members, which a map's views answer too: `keys` by key, `entries` by entry and `values`
   by value. A view has no `add`. */
kt_boolean kt_set_contains(KRef self, KRef value);
/* `contains` at a site whose element is a number not yet boxed; see `kt_map_get_long`. */
kt_boolean kt_set_contains_long(KRef self, kt_long value);
kt_boolean kt_set_contains_int(KRef self, kt_int value);
kt_boolean kt_set_add(KRef self, KRef value);
kt_boolean kt_set_remove(KRef self, KRef value);
kt_boolean kt_set_remove_all(KRef self, KRef elements);
kt_boolean kt_set_retain_all(KRef self, KRef elements);

/* An entry's halves, read from its map: `ConcurrentModificationException` once the map has changed
   structurally since the entry was handed out. */
KRef kt_map_entry_key(KRef entry);
KRef kt_map_entry_value(KRef entry);

/* ---- exceptions ---------------------------------------------------------------------------- */

/* The `Throwable` hierarchy a `catch` clause names. Each link is Kotlin's own, so matching a clause
   is `kt_is_instance` against the clause's type and nothing more. */
extern const KType kt_type_throwable;
extern const KType kt_type_error;
extern const KType kt_type_not_implemented_error;
extern const KType kt_type_exception;
extern const KType kt_type_runtime_exception;
extern const KType kt_type_illegal_state_exception;
extern const KType kt_type_illegal_argument_exception;
extern const KType kt_type_assertion_error;
extern const KType kt_type_exception_in_initializer_error;
extern const KType kt_type_no_class_def_found_error;
extern const KType kt_type_null_pointer_exception;
extern const KType kt_type_class_cast_exception;
extern const KType kt_type_index_out_of_bounds_exception;
/* Kotlin/Native's `ArrayIndexOutOfBoundsException`, a subclass of the one above: what its runtime
   throws for an index outside a `String`. */
extern const KType kt_type_array_index_out_of_bounds_exception;
extern const KType kt_type_arithmetic_exception;
extern const KType kt_type_unsupported_operation_exception;
extern const KType kt_type_number_format_exception;
extern const KType kt_type_no_such_element_exception;
extern const KType kt_type_concurrent_modification_exception;
extern const KType kt_type_uninitialized_property_access_exception;
extern const KType kt_type_no_when_branch_matched_exception;
/* What `readln()` raises at the end of standard input. */
extern const KType kt_type_read_after_eof_exception;

/* Allocate one. `message` may be NULL, which is Kotlin's `null` message. */
KRef kt_throwable_new(const KType *type, KRef message);

/* Stack traces. `kt_throwable_capture_stack` stores the stack of the caller's caller on a
   throwable whose message and cause are written, as Kotlin/Native's `Throwable` does when it is
   constructed. `kt_stack_capture(skip)` is the `NativePtrArray` of the return addresses of the
   frames above its own, `skip` of them dropped. `kt_throwable_stack_frames` is the throwable's
   `stackTraceStrings`. The `Kotlin_*` entries are the ones the standard library's `@GCUnsafeCall`
   declarations name: `Throwable.getCurrentStackTrace`, `getStackTraceStrings` and the three
   `NativePtrArray` members. */
void kt_throwable_capture_stack(KRef self);
KRef kt_throwable_stack_frames(KRef self);
KRef kt_stack_capture(kt_int skip);
KRef Kotlin_getCurrentStackTrace(void);
KRef Kotlin_getStackTraceStrings(KRef trace);
void *Kotlin_NativePtrArray_get(KRef array, kt_int index);
void Kotlin_NativePtrArray_set(KRef array, kt_int index, void *address);
kt_int Kotlin_NativePtrArray_getArrayLength(KRef array);
extern const KType kt_type_native_ptr_array;

/* `Throwable(message, cause)` and `Throwable(cause)`. The second fills the message from the cause,
   as Kotlin does, so the two one-argument constructors are not one function with a flag. */
KRef kt_throwable_new_with_cause(const KType *type, KRef message, KRef cause);
KRef kt_throwable_new_from_cause(const KType *type, KRef cause);

/* A construction that leaves every parameter to its declared default. Only `NotImplementedError`
   declares one among the runtime's throwables -- its message -- and the runtime, which is that
   class's implementation here, owns the value; any other type gets Kotlin's `null` message. */
KRef kt_throwable_new_defaulted(const KType *type);

/* `kotlin.Result`'s failed state, and kotlin-test's `checkResultIsFailure` over one. */
extern const KType kt_type_result_failure;
KRef kt_result_failure_new(KRef exception);
KRef kt_result_failure_exception(KRef failure);
KRef kt_check_result_is_failure(KRef expected, KRef message, KRef result);
/* An address held as an object, with its platform pointer class as the descriptor. */
extern const KType kt_type_native_ptr;
extern const KType kt_type_c_pointer;
KRef kt_address_box(kt_long address, const KType *type);
kt_long kt_address_unbox(KRef box, const KType *type);

/* A `Result` held where its class is not known statically, and the value back out of one. */
extern const KType kt_type_result;
KRef kt_result_box(KRef value);
KRef kt_result_unbox(KRef box);

/* The message derived by `Throwable(cause)` and `AssertionError(message)`. */
KRef kt_throwable_render_message(KRef object);

/* The cause retained by `AssertionError(message)`, the nullable Throwable cast of its argument. */
KRef kt_throwable_cause_of_message(KRef object);

/* Its `message`, or NULL. */
KRef kt_throwable_message(KRef self);

/* `Throwable.cause`, or NULL where the constructor was given none. */
KRef kt_throwable_cause(KRef self);

/* `Throwable.toString()`: the qualified name, and `: message` after it when there is one. A class
   the SOURCE declares as a subclass of one of these inherits it through its own vtable, which is
   why it is published rather than private to this file. */
KRef kt_throwable_to_string(KRef self);

/* Reading a `lateinit` property before anything assigned it, named for the message Kotlin gives. */
void kt_uninitialized_property(KRef name);

/* `assertFailsWith<T> { … }` whose block threw the wrong thing, or nothing. `was` is what it threw,
   or NULL when it completed; `message` is the caller's prefix, or NULL. */
void kt_assert_failed_to_throw(KRef message, const KType *expected, KRef was);

/* `throw e`: record the exception in the one pending slot and RETURN. The caller's next act is
   `kt_pending_exception`, and that check is what turns the return into propagation. The slot is a
   GC root, because between the throw and the `catch` that names it the exception is reachable from
   no frame. */
void kt_throw(KRef thrown);

/* The exception in flight, or NULL. Generated code LOADS this slot after every call rather than
   calling the accessor below: a call would clobber the caller-saved registers, and one after every
   call doubles what a frame keeps alive across a call boundary — which a deep enough recursion
   pays for in stack. */
extern KRef kt_pending;

/* The same slot through a call, for the runtime's own use. */
KRef kt_pending_exception(void);
void kt_wrap_initialization_failure(void);
void kt_wrap_legacy_file_initialization_failure(void);
void kt_throw_legacy_initializer_failure(kt_boolean first_attempt);
void kt_throw_failed_initialization(KRef message);

/* A clause took it; nothing is in flight any more. */
void kt_clear_pending(void);

/* Nothing handled it: report it on stderr and end the program with 134, as Kotlin does. The
   generated entry calls this where it is about to treat `main`'s answer as an answer. */
void kt_check_uncaught(void);

/* ---- kotlin.test ------------------------------------------------------------------------------

   The assertions the box corpus checks itself with. Each raises the `AssertionError` Kotlin
   specifies, with Kotlin's wording, so a failing assertion reports what kotlinc would report.
   `message` may be NULL, which is the form without one; given, it prefixes the report as
   `message. `, except for `assertTrue`/`assertFalse`, whose report it replaces. */
void kt_assert_equals(KRef expected, KRef actual, KRef message);
/* `assertSame`/`assertNotSame`: IDENTITY, which is what separates them from `assertEquals` — two
   strings with the same text are equal and are not the same object. */
void kt_assert_same(KRef expected, KRef actual, KRef message);
void kt_assert_not_same(KRef illegal, KRef actual, KRef message);
void kt_assert_true(kt_boolean actual, KRef message);
void kt_assert_false(kt_boolean actual, KRef message);

/* ---- callable references --------------------------------------------------------------------

   `kotlin.Any`'s identity equality is wrong for a callable reference: Kotlin promises that
   `Foo::bar == Foo::bar` and that `foo::bar == foo::bar`, while `foo::bar != bar::bar` and a bound
   reference never equals an unbound one. These answer all four from the descriptor's
   `reference_target` and the bound receiver, and they sit in the object's own vtable so a
   comparison through `Any` — which is how `x != y` on two `Any` parameters reaches here — gets the
   same answer as a comparison through the reference's own type. */
kt_boolean kt_reference_equals(KRef self, KRef other);
kt_int kt_reference_hash_code(KRef self);
kt_int kt_reference_declaration_hash_code(KRef self);

/* `x::class` and `String::class`: a `kotlin.reflect.KClass` over one type descriptor.
   Two objects are EQUAL when they describe the same type, which is what Kotlin promises and what
   `x::class == String::class` asks; identity is not promised and is not relied on, so no table of
   canonical instances has to exist. The descriptor itself lives in static storage, so the object
   holds a pointer the collector neither traces nor needs to. */
extern const KType kt_type_kclass;
/* The type a `KClass` stands for. */
const KType *kt_class_type(KRef literal);
KRef kt_class_of(KRef value);
/* Named for the FORM rather than for what it takes: `kt_class_for` is the collector's own
   size-class helper, and a freestanding program links one namespace. */
KRef kt_class_literal(const KType *type);
/* `simpleName` and `qualifiedName`, as the descriptor publishes them (`KType.class_names`): `null`
   where Kotlin answers `null` — the qualified name of a local class, both names of an anonymous
   object. A descriptor that publishes no names, or publishes a kind without the names it needs,
   fails loudly and names itself. */
KRef kt_class_simple_name(KRef self);
KRef kt_class_qualified_name(KRef self);
kt_boolean kt_class_is_instance(KRef self, KRef value);

/* `typeOf<T>()`: a `kotlin.reflect.KType`. Each is a static object the generator emits whole
   (see `krusty_type_reflection.c` for its layout) wearing `kt_type_ktype_impl`, which names the `KType` marker
   among its interfaces. Equality is structural, and `toString` prints what Kotlin/Native's
   `KTypeImpl` does. `classifier` answers the class literal of the type's class. */
extern const KType kt_type_ktype;
extern const KType kt_type_ktype_impl;
extern const KType kt_type_kclassifier;
extern const KType kt_type_ktype_parameter;
extern const KType kt_type_ktype_parameter_impl;
KRef kt_ktype_parameter_name(KRef self);
KRef kt_ktype_parameter_upper_bounds(KRef self);
kt_boolean kt_ktype_parameter_is_reified(KRef self);
KRef kt_ktype_classifier(KRef self);
KRef kt_ktype_argument_variances(KRef self);
KRef kt_ktype_argument_types(KRef self);
kt_boolean kt_ktype_is_marked_nullable(KRef self);

/* `Double.toString`/`Float.toString`: the shortest decimal that reads back as exactly this value,
   written into `out` (32 bytes is always enough). Returns the number of bytes written. Defined in
   `krusty_fp.c`, which is where the whole of that question lives. */
kt_int kt_render_double(kt_double value, char *out);
kt_int kt_render_float(kt_float value, char *out);

/* Kotlin/Native `FloatingPointParser` seams: parse an unsigned decimal digit string `digits`
   multiplied by `10^exponent` to the exact IEEE-754 round-to-nearest-ties-to-even `Double` or
   `Float`. Defined in `krusty_fp.c`. */
kt_double kt_parse_double_impl(KRef digits, kt_int exponent);
kt_float  kt_parse_float_impl(KRef digits, kt_int exponent);

/* `@GCUnsafeCall("Kotlin_native_int_bits_to_float")` and `("Kotlin_native_long_bits_to_double")`:
   the Kotlin/Native 2.4 hex-string parser reads a bit pattern as the `Float` or `Double` it is.
   Defined in `krusty_fp.c`. */
kt_float  Kotlin_native_int_bits_to_float(kt_int bits);
kt_double Kotlin_native_long_bits_to_double(kt_long bits);

KT_NEVER_THROWS KRef kt_box_byte(kt_byte value);
KT_NEVER_THROWS KRef kt_box_short(kt_short value);
KT_NEVER_THROWS KRef kt_box_int(kt_int value);
KT_NEVER_THROWS KRef kt_box_long(kt_long value);
KT_NEVER_THROWS KRef kt_box_char(kt_char value);
KT_NEVER_THROWS KRef kt_box_boolean(kt_boolean value);
KT_NEVER_THROWS KRef kt_box_float(kt_float value);
KT_NEVER_THROWS KRef kt_box_double(kt_double value);
KT_NEVER_THROWS KRef kt_box_ubyte(kt_byte value);
KT_NEVER_THROWS KRef kt_box_ushort(kt_short value);
KT_NEVER_THROWS KRef kt_box_uint(kt_int value);
KT_NEVER_THROWS KRef kt_box_ulong(kt_long value);

kt_byte    kt_unbox_byte(KRef value);
kt_short   kt_unbox_short(KRef value);
/* Throws `ClassCastException`: `object` is not an instance of `type`. */
void       kt_fail_cast(KRef object, const KType *type);
kt_int     kt_unbox_int(KRef value);
kt_long    kt_unbox_long(KRef value);
kt_char    kt_unbox_char(KRef value);
kt_boolean kt_unbox_boolean(KRef value);
kt_float   kt_unbox_float(KRef value);
kt_double  kt_unbox_double(KRef value);
kt_byte    kt_unbox_ubyte(KRef value);
kt_short   kt_unbox_ushort(KRef value);
kt_int     kt_unbox_uint(KRef value);
kt_long    kt_unbox_ulong(KRef value);

/* `kotlin.Number`'s six conversions, on a value reached as an OBJECT.
   The site could type it only as a `Number`, so which primitive is in the box is the DESCRIPTOR's
   answer and not the call's — reading the bits as the wrong one is what these exist to prevent.
   Kotlin's own rules are kept: a floating-point source saturates and `NaN` answers zero, and a
   narrower integer target goes through `Int` first. Not a number at all is a loud failure; the
   frontend selected a member of `kotlin.Number`, so nothing else can be in the box. */
kt_byte   kt_number_to_byte(KRef value);
kt_short  kt_number_to_short(KRef value);
kt_int    kt_number_to_int(KRef value);
kt_long   kt_number_to_long(KRef value);
kt_float  kt_number_to_float(KRef value);
kt_double kt_number_to_double(KRef value);
kt_char   kt_number_to_char(KRef value);

/* `toString` on each of the four, reading the bits as the value they stand for. */
KRef kt_ubyte_to_string(kt_byte value);
KRef kt_ushort_to_string(kt_short value);
KRef kt_uint_to_string(kt_int value);
KRef kt_ulong_to_string(kt_long value);

/* An `Int`/`Long` in a radix of 2..36, lowercase, as `Kotlin_Long_toStringRadix` renders it. */
KRef kt_int_to_string_radix(kt_int value, kt_int radix);
KRef kt_long_to_string_radix(kt_long value, kt_int radix);

/* The monotonic clock in the unit of `kotlin.system.getTimeMillis`, `getTimeMicros`, `getTimeNanos`. */
kt_long kt_steady_time_millis(void);
kt_long kt_wall_clock_nanos(void);
kt_long kt_steady_time_micros(void);
kt_long kt_steady_time_nanos(void);

/* Integer division, remainder and shifts. Kotlin defines all three; C leaves the interesting cases
   undefined. Division by zero throws in Kotlin and is undefined in C; `Int.MIN_VALUE / -1` overflows
   and is undefined in C but wraps in Kotlin; and a shift count outside 0..31 is undefined in C while
   Kotlin masks it to the low five (or six) bits. */
kt_int  kt_div_int(kt_int a, kt_int b);
kt_int  kt_rem_int(kt_int a, kt_int b);
kt_long kt_div_long(kt_long a, kt_long b);
kt_long kt_rem_long(kt_long a, kt_long b);
/* Generated-code variants require a nonzero divisor. */
KT_NEVER_THROWS kt_int  kt_div_int_nonzero(kt_int a, kt_int b);
KT_NEVER_THROWS kt_int  kt_rem_int_nonzero(kt_int a, kt_int b);
KT_NEVER_THROWS kt_long kt_div_long_nonzero(kt_long a, kt_long b);
KT_NEVER_THROWS kt_long kt_rem_long_nonzero(kt_long a, kt_long b);
/* The unsigned pair. Only division by zero is undefined for unsigned operands — there is no
   `MIN_VALUE / -1` to wrap — so these are the signed helpers minus that case. */
kt_int  kt_div_uint(kt_int a, kt_int b);
kt_int  kt_rem_uint(kt_int a, kt_int b);
kt_long kt_div_ulong(kt_long a, kt_long b);
kt_long kt_rem_ulong(kt_long a, kt_long b);
/* `a.mod(b)` — the remainder carrying the DIVISOR's sign, where `%` carries the dividend's. Kotlin
   declares `mod` for every numeric pair; the narrow integers reach these two at `Int` width, which
   is exact because the answer's magnitude is below the divisor's. */
kt_int  kt_mod_int(kt_int a, kt_int b);
kt_long kt_mod_long(kt_long a, kt_long b);
kt_int  kt_shl_int(kt_int a, kt_int bits);
kt_int  kt_shr_int(kt_int a, kt_int bits);
kt_int  kt_ushr_int(kt_int a, kt_int bits);
kt_long kt_shl_long(kt_long a, kt_int bits);
kt_long kt_shr_long(kt_long a, kt_int bits);
kt_long kt_ushr_long(kt_long a, kt_int bits);

/* `kotlin.math.abs`. The integral ones WRAP at the minimum, as Kotlin's do — there is no positive
   value to answer with. The floating ones clear the SIGN BIT rather than negating, so `abs(-0.0)` is
   `0.0`: `-0.0 < 0.0` is false, and a comparison-driven negation hands back what it was given. */
kt_int kt_abs_int(kt_int value);
kt_long kt_abs_long(kt_long value);
kt_float kt_abs_float(kt_float value);
kt_double kt_abs_double(kt_double value);

/* The `kotlin.math` functions Kotlin/Native answers from the platform's libm, which this runtime
   does not link: `krusty_math_*.c` carries them under the entry names the standard library binds
   them to with `@GCUnsafeCall`. Each takes and answers its own width. */
kt_double Kotlin_math_exp(kt_double x);
kt_double Kotlin_math_ln(kt_double x);
kt_float Kotlin_math_lnf(kt_float x);
kt_float Kotlin_math_expf(kt_float x);
kt_double Kotlin_math_Double_pow(kt_double x, kt_double y);
kt_float Kotlin_math_Float_pow(kt_float x, kt_float y);
kt_double Kotlin_math_atan(kt_double x);
kt_double Kotlin_math_atan2(kt_double y, kt_double x);
kt_double Kotlin_math_floor(kt_double x);
kt_double Kotlin_math_ceil(kt_double x);
kt_float Kotlin_math_floorf(kt_float x);
kt_float Kotlin_math_ceilf(kt_float x);
kt_double Kotlin_math_round(kt_double x);
kt_float Kotlin_math_roundf(kt_float x);
kt_double Kotlin_math_log10(kt_double x);
kt_float Kotlin_math_log10f(kt_float x);
kt_double Kotlin_math_log2(kt_double x);
kt_float Kotlin_math_log2f(kt_float x);
kt_double Kotlin_math_ln1p(kt_double x);
kt_float Kotlin_math_ln1pf(kt_float x);
kt_double Kotlin_math_expm1(kt_double x);
kt_float Kotlin_math_expm1f(kt_float x);
kt_double Kotlin_math_cbrt(kt_double x);
kt_float Kotlin_math_cbrtf(kt_float x);
kt_double Kotlin_math_sinh(kt_double x);
kt_float Kotlin_math_sinhf(kt_float x);
kt_double Kotlin_math_cosh(kt_double x);
kt_float Kotlin_math_coshf(kt_float x);
kt_double Kotlin_math_tanh(kt_double x);
kt_float Kotlin_math_tanhf(kt_float x);
kt_double Kotlin_math_asinh(kt_double x);
kt_float Kotlin_math_asinhf(kt_float x);
kt_double Kotlin_math_acosh(kt_double x);
kt_float Kotlin_math_acoshf(kt_float x);
kt_double Kotlin_math_atanh(kt_double x);
kt_float Kotlin_math_atanhf(kt_float x);
kt_double Kotlin_math_hypot(kt_double x, kt_double y);
kt_float Kotlin_math_hypotf(kt_float x, kt_float y);
kt_double Kotlin_math_sin(kt_double x);
kt_float Kotlin_math_sinf(kt_float x);
kt_double Kotlin_math_cos(kt_double x);
kt_float Kotlin_math_cosf(kt_float x);
kt_double Kotlin_math_tan(kt_double x);
kt_float Kotlin_math_tanf(kt_float x);
kt_double Kotlin_math_asin(kt_double x);
kt_float Kotlin_math_asinf(kt_float x);
kt_double Kotlin_math_acos(kt_double x);
kt_float Kotlin_math_acosf(kt_float x);
kt_float Kotlin_math_atanf(kt_float x);
kt_float Kotlin_math_atan2f(kt_float y, kt_float x);
kt_double Kotlin_math_sqrt(kt_double x);
kt_float Kotlin_math_sqrtf(kt_float x);
kt_double Kotlin_math_Double_IEEErem(kt_double x, kt_double divisor);
kt_float Kotlin_math_Float_IEEErem(kt_float x, kt_float divisor);
kt_double Kotlin_math_Double_withSign(kt_double x, kt_double sign);
kt_float Kotlin_math_Float_withSign(kt_float x, kt_float sign);
kt_double Kotlin_math_Double_nextTowards(kt_double x, kt_double to);
kt_float Kotlin_math_Float_nextTowards(kt_float x, kt_float to);
kt_boolean Kotlin_math_Double_signBit(kt_double x);
kt_boolean Kotlin_math_Float_signBit(kt_float x);

/* `countLeadingZeroBits`: the zero bits above the highest set one; the whole width for zero. */
kt_int kt_count_leading_zero_bits_int(kt_int value);
kt_int kt_count_one_bits_int(kt_int value);
kt_int kt_count_one_bits_long(kt_long value);
kt_int kt_count_leading_zero_bits_long(kt_long value);
kt_int Kotlin_Int_countTrailingZeroBits(kt_int value);
kt_int Kotlin_Long_countTrailingZeroBits(kt_long value);

/* `compareTo` on scalars. Separate functions rather than an emitted `a < b ? -1 : ...` so neither
   operand is evaluated twice, and so the floating-point cases can implement Kotlin's TOTAL order
   (NaN above everything, -0.0 below 0.0) rather than C's comparison operators. */
KT_NEVER_THROWS kt_int kt_compare_byte(kt_byte a, kt_byte b);
KT_NEVER_THROWS kt_int kt_compare_short(kt_short a, kt_short b);
KT_NEVER_THROWS kt_int kt_compare_int(kt_int a, kt_int b);
KT_NEVER_THROWS kt_int kt_compare_long(kt_long a, kt_long b);
KT_NEVER_THROWS kt_int kt_compare_char(kt_char a, kt_char b);
KT_NEVER_THROWS kt_int kt_compare_boolean(kt_boolean a, kt_boolean b);
/* `a % b` on floating point — IEEE's remainder truncated toward zero, which is what Kotlin's `%`
   means and what no instruction on some targets provides. Defined in `krusty_fp.c`. */
kt_float  kt_rem_float(kt_float a, kt_float b);
kt_double kt_rem_double(kt_double a, kt_double b);
/* `a.mod(b)` on floating point: the same remainder brought onto the DIVISOR's sign. Defined beside
   them in `krusty_fp.c`, because the sign it compares is Kotlin's `sign` — which answers NaN, and
   so is not the sign bit. */
kt_float  kt_mod_float(kt_float a, kt_float b);
kt_double kt_mod_double(kt_double a, kt_double b);
/* `kotlin.math.nextUp` and `nextDown`: the adjacent representable value toward positive or negative
   infinity. Defined in `krusty_fp.c`. */
kt_float  kt_next_up_float(kt_float value);
kt_float  kt_next_down_float(kt_float value);
kt_double kt_next_up_double(kt_double value);
kt_double kt_next_down_double(kt_double value);

kt_int kt_compare_float(kt_float a, kt_float b);
kt_int kt_compare_double(kt_double a, kt_double b);

/* `a.compareTo(b)` where the static type says only `Comparable`. The DESCRIPTOR says what to
   compare, and only the orders the runtime defines are here: a boxed primitive at its own width
   (Kotlin's TOTAL order for the floating ones), a string by UTF-16 unit, the unsigned integers read
   unsigned. The interface dispatcher routes program classes to their linked implementations.
   Two runtime values of different types raise `ClassCastException`, as the JVM does. */
KT_NEVER_THROWS kt_boolean kt_has_builtin_order(KRef object);
KT_NEVER_THROWS kt_boolean kt_has_no_interface_table(KRef object);
kt_int kt_compare_any(KRef a, KRef b);

/* The `kotlin.Unit` singleton. */
KT_NEVER_THROWS KRef kt_unit(void);

/* kotlin.io. The scalar overloads exist because Kotlin's do: `println(1)` selects `println(Int)`,
   and routing it through the `Any?` overload would box for no reason. */
void kt_print_any(KRef value);
void kt_print_byte(kt_byte value);
void kt_print_short(kt_short value);
void kt_print_int(kt_int value);
void kt_print_long(kt_long value);
void kt_print_char(kt_char value);
void kt_print_boolean(kt_boolean value);
void kt_print_float(kt_float value);
void kt_print_double(kt_double value);
void kt_print_ubyte(kt_byte value);
void kt_print_ushort(kt_short value);
void kt_print_uint(kt_int value);
void kt_print_ulong(kt_long value);

void kt_println_any(KRef value);
/* `kotlin.io.printlnToStdErr`, the entry the standard library's `@GCUnsafeCall` names. */
void Kotlin_io_Console_printlnToStdErr(KRef message);
void kt_println_byte(kt_byte value);
void kt_println_short(kt_short value);
void kt_println_int(kt_int value);
void kt_println_long(kt_long value);
void kt_println_char(kt_char value);
void kt_println_boolean(kt_boolean value);
void kt_println_float(kt_float value);
void kt_println_double(kt_double value);
void kt_println_ubyte(kt_byte value);
void kt_println_ushort(kt_short value);
void kt_println_uint(kt_int value);
void kt_println_ulong(kt_long value);
void kt_println_unit(void);

/* The generated entry point calls this after running the program's `main`. */
void kt_exit(kt_int status);

/* ---- the process boundary ---------------------------------------------------------------------- */

/* `main(args)`'s `args`: an `Array<String>` of the arguments the program was started with, without
   its own name, each decoded from UTF-8 with U+FFFD for what is ill-formed. */
KRef kt_program_arguments(void);

/* `readLine()` and `readlnOrNull()`: the next line of standard input without its `\n` or `\r\n`,
   or NULL at the end of input. A last line with no terminator is still a line. */
KRef kt_read_line(void);

/* `kotlin.native.Platform`'s two process facts: how many processors the process may use, and the
   KOTLIN_NATIVE_AVAILABLE_PROCESSORS override (NULL where unset). */
kt_int kt_platform_available_processors(void);
KRef kt_platform_available_processors_env(void);

/* `readln()`: the same line, raising `ReadAfterEOFException` where `kt_read_line` answers NULL. */
KRef kt_read_line_or_throw(void);

/* ---- threads ----------------------------------------------------------------------------------

   Every thread that runs Kotlin shares one heap, and one MUTATOR LOCK keeps it consistent: a thread
   holds the lock while it runs Kotlin or the runtime and releases it while it runs foreign code. So
   a call from Kotlin into C that may block is bracketed by `kt_native_enter`/`kt_native_leave`, and
   a call from C into Kotlin (a callback, or the start routine of a thread C created) by
   `kt_callback_enter`/`kt_callback_leave`. A static program's threads are the runtime's own
   (`kt_thread_start`). */

/* How many callee-saved registers a released thread records: the most any supported architecture
   has (RISC-V's s0-s11). */
#define KT_SAVED_REGISTERS 12

typedef struct KThread KThread;

/* Explicit embedding lifetime. A foreign host calls begin once at OS-thread routine entry, and
   end with its returned token after the routine's final callback, immediately before thread exit.
   Both run outside Kotlin, without holding the mutator lock. Begin is not nestable and rejects
   an existing registration; the token is valid only until its one matching end on the same thread.
   They do not detect OS exit and must not bracket individual callbacks. Main and kt_thread_start
   threads are already managed and must not be registered or ended by the host.
   Unregistered hosts retain the existing temporary callback behavior, without persistent slots. */
KThread *kt_thread_lifetime_begin(void);
void kt_thread_lifetime_end(KThread *thread);

/* A declaration's reference slot in the current managed/registered OS-thread lifetime. The caller
   holds the mutator lock. The nonnull token must identify the same exact declaration in every
   module; the runtime never interprets it. The stable zero-initialized slot is a GC root until
   the declared thread end, including gaps between callbacks. Allocation/initialization of its
   value belongs to the caller. An unregistered temporary callback cannot use this operation. */
KRef *kt_thread_object_slot(const void *canonical_declaration_token);

/* Release the lock for a call into foreign code, recording the caller's callee-saved registers and
   stack pointer so its frames stay roots while it is away. Pass the answer to `kt_native_leave`
   when the foreign call returns. */
KThread *kt_native_enter(void);
void kt_native_leave(KThread *thread);

/* ---- unlocked windows ---------------------------------------------------------------------------
   A thread that holds the lock can open a WINDOW: it lets go of the lock but goes on running runtime
   and Kotlin code that touches no shared state but the chunks it has leased, so several threads run
   at once. A window is a stretch of code that allocates from the thread's own leases with
   `kt_gc_allocate_in_window` and calls `kt_window_poll` often enough that a collection is not kept
   waiting. It never blocks, never calls foreign code and never takes a runtime entry that needs the
   lock; a thread that needs any of those closes the window first.

   A collection stops the world with `kt_world_stop`: it asks every thread in a window to park at its
   next poll and waits until none is open. Only a poll or a close parks a thread, and neither lies
   inside an allocation, so every object is complete (its slot taken and its type stamped) when the
   world is stopped. A parked thread has recorded the stack pointer and spilled the callee-saved
   registers, which makes it a released thread like one in a foreign call; it takes the lock back
   after the collector, which holds the lock throughout, lets go of it. */
KThread *kt_window_open(void);
void kt_window_poll(KThread *thread);
void kt_window_close(KThread *thread);
/* The object, or NULL when the thread must close its window and allocate with the lock: the size is
   large, the lease has no room, or the thread has no lease for the size class. */
void *kt_gc_allocate_in_window(KThread *thread, const KType *type, uint32_t size);
/* Add bytes a window allocated to the count that decides when the next collection comes. */
void kt_gc_count_allocated(uint64_t bytes);

/* What a callback keeps on its own frame between entering Kotlin and leaving it. */
typedef struct KThreadEntry {
    KThread *thread;
    /* Whether this entry attached the thread, and so detaches it on the way out. */
    bool attached;
    /* An explicitly registered thread was outside every callback, with no Kotlin stack. */
    bool outer_dormant;
    /* A thread that was already attached, in a `kt_native_enter`: its released state, put back on
       the way out. */
    uintptr_t outer_registers[KT_SAVED_REGISTERS];
    uintptr_t outer_sp;
    KRef outer_pending;
} KThreadEntry;

/* Enter Kotlin from foreign code, taking the lock. `stack_bottom` is the address of a local in the
   caller's frame, above every Kotlin frame the callback will run; it matters only for a thread the
   runtime has not seen, which is attached for the callback's duration, or a registered
   thread reentering after its previous callback returned. */
void kt_callback_enter(KThreadEntry *entry, void *stack_bottom);

/* Leave Kotlin for the foreign code that called in, releasing the lock. An exception the callback
   left in flight ends the process, reported on the thread's name (`main`, or `Thread-<n>` for a
   thread foreign code started) as Kotlin reports one nothing caught: no Kotlin reference ever
   crosses back into foreign code, where no root would hold it. */
void kt_callback_leave(KThreadEntry *entry);

/* A thread the runtime started, until it is joined. */
typedef struct KThreadHandle KThreadHandle;

/* Start a thread that runs `routine(argument)` as Kotlin, holding the lock as every attached thread
   does, and ends when it returns. An exception it leaves in flight ends the process, reported as
   Kotlin reports one nothing caught, on a thread named `Thread-<n>`. The caller holds the lock. */
KThreadHandle *kt_thread_start(void (*routine)(KRef), KRef argument);

/* Wait, with the lock released, for the thread to end, and free what it ran on. */
void kt_thread_join(KThreadHandle *handle);

#endif /* KRUSTY_RT_H */
