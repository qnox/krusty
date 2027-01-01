/* krusty native runtime: the object model, strings and builders, boxing, class literals, `lazy`,
   pairs and ranges. Hand-written freestanding C; build.rs compiles it for every target. */
#include "krusty_internal.h"

/* ---- kernel interface ---------------------------------------------------------------------- */

void kt_exit(kt_int status) { kt_exit_process((int)status); }

/* ---- freestanding C support --------------------------------------------------------------- */

/* A compiler may synthesize calls to these from ordinary assignments and loops even under
   -ffreestanding, so they have to exist as real symbols. */
void *memcpy(void *destination, const void *source, size_t length) {
    unsigned char *out = (unsigned char *)destination;
    const unsigned char *in = (const unsigned char *)source;
    for (size_t index = 0; index < length; index++) {
        out[index] = in[index];
    }
    return destination;
}

void *memset(void *destination, int value, size_t length) {
    unsigned char *out = (unsigned char *)destination;
    for (size_t index = 0; index < length; index++) {
        out[index] = (unsigned char)value;
    }
    return destination;
}

/* ---- object model -------------------------------------------------------------------------- */

/* Every built-in value type shares one vtable: value equality, Kotlin's hash for that value, and
   the runtime's own rendering as toString. */
static const kt_fn kt_builtin_vtable[] = {(kt_fn)kt_builtin_equals, (kt_fn)kt_builtin_hash_code,
                                          (kt_fn)kt_to_string};

const kt_fn kt_any_vtable[3] = {(kt_fn)kt_any_equals, (kt_fn)kt_any_hash_code,
                                      (kt_fn)kt_any_to_string};

/* kotlin.Any itself is never instantiated; the descriptor exists as the root of every `super`
   chain and the owner of the three default slots. */
const KType kt_type_any = {KT_NAMED("kotlin.", "Any"),
                           .instance_size = sizeof(KObjectHeader),
                           .vtable = kt_any_vtable,
                           .vtable_length = 3};

/* A type with no instances of its own: the root's three slots, `kotlin.Any` as its super, and
   nothing else. Every descriptor names its fields, because a positional initializer silently
   shifts when `KType` gains a field and leaves every field after the last one written to a
   default nobody chose. */
#define KT_MARKER_TYPE(identifier, package, simple)                                                \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = sizeof(KObjectHeader),                              \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_any_vtable,                                             \
                              .vtable_length = 3};

/* `kotlin.Number` and `kotlin.Comparable` have no instances of their OWN — every value that is one
   is a boxed primitive or a string. They exist as descriptors for those to point at, so that an `is`
   against them has something to compare. Kotlin's own hierarchy decides which points at which, and
   it is asymmetric: `Char` and `Boolean` are `Comparable` and not `Number`, and an unsigned integer
   is `Comparable` and not `Number` either (it is a value class, not a `java.lang.Number`). */
KT_MARKER_TYPE(kt_type_number, "kotlin.", "Number")
KT_MARKER_TYPE(kt_type_comparable, "kotlin.", "Comparable")
KT_MARKER_TYPE(kt_type_enum, "kotlin.", "Enum")

/* `kotlin.CharSequence` is the same kind of thing: no instances of its own, and TWO types point at
   it — a `String` and a `StringBuilder`. Both are needed. Answering this question with
   `kt_type_string` would have been sound while a string was the only text this runtime made, and
   stopped being sound the moment there was a builder. */
KT_MARKER_TYPE(kt_type_char_sequence, "kotlin.", "CharSequence")
KT_MARKER_TYPE(kt_type_appendable, "kotlin.text.", "Appendable")

/* `kotlin.ranges.ClosedRange` has no instances of its own either: each of the runtime's ranges
   (`IntRange`, `LongRange`, ...) points at it, so a cast or `is` against the interface asks the
   one marker, as it does of a class of the program that implements the interface. */
KT_MARKER_TYPE(kt_type_closed_range, "kotlin.ranges.", "ClosedRange")
static const KType *const kt_range_interfaces[] = {&kt_type_closed_range};

/* `kotlin.Function` and each arity of it. A function value is an object of a type of its own —
   the generator emits one per lambda and per callable reference — so an `is` against a function
   type has no single descriptor to compare against. These are that descriptor: each function
   value's own type names its arity's marker and the bare `Function` beside it.

   None of them has instances, exactly like `Number` and `Comparable` above. 22 is Kotlin's largest
   function arity, so the set is complete rather than open-ended. */
KT_MARKER_TYPE(kt_type_function, "kotlin.", "Function")

#define KT_FUNCTION_TYPE(arity) \
    KT_MARKER_TYPE(kt_type_function##arity, "kotlin.", "Function" #arity) \
    KT_MARKER_TYPE(kt_type_kfunction##arity, "kotlin.reflect.", "KFunction" #arity)

KT_FUNCTION_TYPE(0)
KT_FUNCTION_TYPE(1)
KT_FUNCTION_TYPE(2)
KT_FUNCTION_TYPE(3)
KT_FUNCTION_TYPE(4)
KT_FUNCTION_TYPE(5)
KT_FUNCTION_TYPE(6)
KT_FUNCTION_TYPE(7)
KT_FUNCTION_TYPE(8)
KT_FUNCTION_TYPE(9)
KT_FUNCTION_TYPE(10)
KT_FUNCTION_TYPE(11)
KT_FUNCTION_TYPE(12)
KT_FUNCTION_TYPE(13)
KT_FUNCTION_TYPE(14)
KT_FUNCTION_TYPE(15)
KT_FUNCTION_TYPE(16)
KT_FUNCTION_TYPE(17)
KT_FUNCTION_TYPE(18)
KT_FUNCTION_TYPE(19)
KT_FUNCTION_TYPE(20)
KT_FUNCTION_TYPE(21)
KT_FUNCTION_TYPE(22)

/* Suspend function markers use source arity. Their values also wear the ordinary FunctionN marker
   for the physical invoke signature, which includes the continuation parameter. */
#define KT_SUSPEND_FUNCTION_TYPE(arity) \
    KT_MARKER_TYPE(kt_type_suspend_function##arity, "kotlin.coroutines.", "SuspendFunction" #arity) \
    KT_MARKER_TYPE(kt_type_ksuspend_function##arity, "kotlin.reflect.", "KSuspendFunction" #arity)

KT_SUSPEND_FUNCTION_TYPE(0)
KT_SUSPEND_FUNCTION_TYPE(1)
KT_SUSPEND_FUNCTION_TYPE(2)
KT_SUSPEND_FUNCTION_TYPE(3)
KT_SUSPEND_FUNCTION_TYPE(4)
KT_SUSPEND_FUNCTION_TYPE(5)
KT_SUSPEND_FUNCTION_TYPE(6)
KT_SUSPEND_FUNCTION_TYPE(7)
KT_SUSPEND_FUNCTION_TYPE(8)
KT_SUSPEND_FUNCTION_TYPE(9)
KT_SUSPEND_FUNCTION_TYPE(10)
KT_SUSPEND_FUNCTION_TYPE(11)
KT_SUSPEND_FUNCTION_TYPE(12)
KT_SUSPEND_FUNCTION_TYPE(13)
KT_SUSPEND_FUNCTION_TYPE(14)
KT_SUSPEND_FUNCTION_TYPE(15)
KT_SUSPEND_FUNCTION_TYPE(16)
KT_SUSPEND_FUNCTION_TYPE(17)
KT_SUSPEND_FUNCTION_TYPE(18)
KT_SUSPEND_FUNCTION_TYPE(19)
KT_SUSPEND_FUNCTION_TYPE(20)
KT_SUSPEND_FUNCTION_TYPE(21)
KT_SUSPEND_FUNCTION_TYPE(22)

/* Kotlin's reflection hierarchy, as far as a PROPERTY REFERENCE wears it. None has instances of
   its own — a reference object's type is one the generator emits per property — so these are what
   an `is` against `KProperty0` or `KMutableProperty` compares with. */
#define KT_REFLECT_TYPE(identifier, simple) KT_MARKER_TYPE(identifier, "kotlin.reflect.", simple)

KT_REFLECT_TYPE(kt_type_kannotated_element, "KAnnotatedElement")
KT_REFLECT_TYPE(kt_type_kdeclaration_container, "KDeclarationContainer")
KT_REFLECT_TYPE(kt_type_kcallable, "KCallable")
KT_REFLECT_TYPE(kt_type_ktype, "KType")
KT_REFLECT_TYPE(kt_type_kclassifier, "KClassifier")
KT_REFLECT_TYPE(kt_type_ktype_parameter, "KTypeParameter")
KT_REFLECT_TYPE(kt_type_kfunction, "KFunction")
KT_REFLECT_TYPE(kt_type_kproperty, "KProperty")
KT_REFLECT_TYPE(kt_type_kproperty0, "KProperty0")
KT_REFLECT_TYPE(kt_type_kproperty1, "KProperty1")
KT_REFLECT_TYPE(kt_type_kproperty2, "KProperty2")
KT_REFLECT_TYPE(kt_type_kmutable_property, "KMutableProperty")
KT_REFLECT_TYPE(kt_type_kmutable_property0, "KMutableProperty0")
KT_REFLECT_TYPE(kt_type_kmutable_property1, "KMutableProperty1")
KT_REFLECT_TYPE(kt_type_kmutable_property2, "KMutableProperty2")

/* Flattened and transitive, as `KType.interfaces` requires: a `Number` is also `Comparable`, so a
   numeric box names both rather than relying on a walk that does not exist. */
static const KType *const kt_number_interfaces[] = {&kt_type_number, &kt_type_comparable};
static const KType *const kt_comparable_interfaces[] = {&kt_type_comparable};
static const KType *const kt_text_interfaces[] = {&kt_type_comparable, &kt_type_char_sequence};
static const KType *const kt_string_builder_interfaces[] = {&kt_type_char_sequence,
                                                            &kt_type_appendable};

#define KT_TYPE_WITH(identifier, package, simple, size, count, offsets, ifaces)                    \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = size,                                               \
                              .reference_count = count,                                            \
                              .reference_offsets = offsets,                                        \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_builtin_vtable,                                         \
                              .vtable_length = 3,                                                  \
                              .interfaces = ifaces,                                                \
                              .interface_count = (uint32_t)(sizeof(ifaces) / sizeof((ifaces)[0]))};

#define KT_ORDERED_TYPE(identifier, package, simple, size, count, offsets, ifaces, order)         \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = size,                                               \
                              .reference_count = count,                                            \
                              .reference_offsets = offsets,                                        \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_builtin_vtable,                                         \
                              .vtable_length = 3,                                                  \
                              .interfaces = ifaces,                                                \
                              .interface_count = (uint32_t)(sizeof(ifaces) / sizeof((ifaces)[0])), \
                              .order_kind = order};

#define KT_TYPE(identifier, package, simple, size, count, offsets)                                 \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = size,                                               \
                              .reference_count = count,                                            \
                              .reference_offsets = offsets,                                        \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_builtin_vtable,                                         \
                              .vtable_length = 3};

/* An array type. Its members are compared by IDENTITY, which is what Kotlin's `==` on arrays means,
   so it takes `kotlin.Any`'s vtable rather than the built-in value one. */
#define KT_ARRAY_TYPE(identifier, package, simple, stride, references)                             \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = sizeof(KArray),                                     \
                              .element_size = stride,                                              \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_any_vtable,                                             \
                              .vtable_length = 3,                                                  \
                              .element_references = references};

/* Every array, including the raw bytes behind a string's text. `KArray` says where the elements
   begin; the type says how wide they are and whether the collector looks inside. */
KT_ARRAY_TYPE(kt_type_array, "kotlin.", "Array", sizeof(void *), 1)
KT_ARRAY_TYPE(kt_type_byte_array, "kotlin.", "ByteArray", 1, 0)
KT_ARRAY_TYPE(kt_type_short_array, "kotlin.", "ShortArray", 2, 0)
KT_ARRAY_TYPE(kt_type_int_array, "kotlin.", "IntArray", 4, 0)
KT_ARRAY_TYPE(kt_type_long_array, "kotlin.", "LongArray", 8, 0)
KT_ARRAY_TYPE(kt_type_char_array, "kotlin.", "CharArray", 2, 0)
KT_ARRAY_TYPE(kt_type_boolean_array, "kotlin.", "BooleanArray", 1, 0)
KT_ARRAY_TYPE(kt_type_float_array, "kotlin.", "FloatArray", 4, 0)
KT_ARRAY_TYPE(kt_type_double_array, "kotlin.", "DoubleArray", 8, 0)
/* `kotlin.native.internal.NativePtrArray`: raw machine words the collector never looks inside. The
   runtime allocates it for a throwable's stack; Kotlin code only reads and writes its slots. */
KT_ARRAY_TYPE(kt_type_native_ptr_array, "kotlin.native.internal.", "NativePtrArray", sizeof(void *),
              0)

/* A NEGATIVE length is `IllegalArgumentException`, which a program may catch, with the JVM's
   message, the length; no array is made and the NULL answered is never read, the caller checking
   the pending slot first. The type is Kotlin/Native's, whose array constructors allocate through
   `AllocArrayInstance` and its `ThrowIllegalArgumentException`, as `StringBuilder(-1)` does here
   too; Kotlin/JVM throws Java's `NegativeArraySizeException`, a type Kotlin does not declare. */
KRef kt_array_new(const KType *type, kt_int length) {
    const KType *carrier = kt_unsigned_array_carrier(type);
    if (carrier != NULL) {
        KRef storage = kt_array_new(carrier, length);
        return storage == NULL ? NULL : kt_unsigned_array_wrap(type, storage);
    }
    if (length < 0) {
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception,
                                  kt_to_string(kt_box_int(length))));
        return NULL;
    }
    /* Sized in 64 bits: a length Kotlin allows can need more bytes than the allocator's 32-bit
       request holds, and a size that wrapped would hand back an array far smaller than its length
       says. Memory the request cannot express is memory the runtime cannot provide. */
    uint64_t size = (uint64_t)sizeof(KArray) + (uint64_t)length * type->element_size;
    if (size > UINT32_MAX) {
        kt_fail_oom();
    }
    KArray *array = (KArray *)kt_gc_allocate(type, (uint32_t)size);
    array->length = length;
    return (KRef)array;
}

/* `<a><first><b><second>`, then `<c><third>` when `c` is not NULL: the JVM's wording of an index
   exception, the numbers rendered in decimal. */
KRef kt_bounds_text(const char *a, kt_int first, const char *b, kt_int second, const char *c,
                    kt_int third) {
    const char *parts[] = {a, b, c};
    kt_int values[] = {first, second, third};
    KRef text = kt_string_utf8("", 0);
    for (int at = 0; at < 3 && parts[at] != NULL; at++) {
        kt_int length = 0;
        while (parts[at][length] != 0) {
            length++;
        }
        text = kt_string_plus(kt_string_plus(text, kt_string_utf8(parts[at], length)),
                              kt_box_int(values[at]));
    }
    return text;
}

/* An index outside `0 until size` raised as `type`, which a program may catch, in the JVM's
   wording, which is what the corpus reads where it reads one at all. */
static void kt_raise_index(const KType *type, kt_int index, kt_int size) {
    KRef message = kt_bounds_text("Index ", index, " out of bounds for length ", size, NULL, 0);
    kt_throw(kt_throwable_new(type, message));
}

void kt_index_out_of_bounds(kt_int index, kt_int size) {
    kt_raise_index(&kt_type_index_out_of_bounds_exception, index, size);
}

/* An index outside a text. The type is Kotlin/Native's: its runtime reads a `String` in
   `KString.cpp`, which throws `ArrayIndexOutOfBoundsException`, and its `StringBuilder` checks
   through `AbstractList.checkElementIndex`, which throws `IndexOutOfBoundsException`. The wording
   is the JVM's, whose `StringIndexOutOfBoundsException` both answer. */
static void kt_text_index_out_of_bounds(KRef text, kt_int index, kt_int size) {
    kt_raise_index(((const KObjectHeader *)text)->type == &kt_type_string
                       ? &kt_type_array_index_out_of_bounds_exception
                       : &kt_type_index_out_of_bounds_exception,
                   index, size);
}

/* `kotlin.Enum`'s own storage, which every enum class carries ahead of its own fields. The
   generator writes both when it builds a constant; the layout is here because the base class is
   the language's, not any file's. */
typedef struct KEnum {
    KObjectHeader header;
    KRef name;
    kt_int ordinal;
} KEnum;

/* Kotlin's `Enum.toString()` is the constant's name, and `kotlin.Any`'s identity rendering is not.
   This sits in the `toString` slot of every enum class's table. */
KRef kt_enum_to_string(KRef self) { return ((KEnum *)self)->name; }

/* An exhaustive `when` used as a value has no `else` to fall into. Kotlin's own answer for the
   case its exhaustiveness check missed -- an enum constant or a sealed subclass added after the
   `when` was compiled -- is `NoWhenBranchMatchedException`, which a program may catch. */
void kt_no_when_branch_matched(void) {
    kt_throw(kt_throwable_new(&kt_type_no_when_branch_matched_exception, NULL));
}

/* `Color.valueOf("NOPE")` — Kotlin's `IllegalArgumentException`, naming the constant asked for in
   Kotlin/Native's own words (`valueOfForEnum`). */
void kt_no_such_enum_constant(KRef name) {
    KRef message = kt_string_plus(kt_string_utf8("Invalid enum value name: ", 25), name);
    kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception, message));
}

KByteArray *kt_bytes_new(kt_int length) {
    return (KByteArray *)kt_array_new(&kt_type_byte_array, length);
}

static const uint32_t kt_string_references[] = {offsetof(KObject, as.string.storage),
                                                offsetof(KString, checkpoints)};

KT_ORDERED_TYPE(kt_type_string, "kotlin.", "String", sizeof(KString), 2, kt_string_references, kt_text_interfaces, KT_ORDER_STRING)
KT_ORDERED_TYPE(kt_type_byte, "kotlin.", "Byte", sizeof(KObject), 0, NULL, kt_number_interfaces, KT_ORDER_BYTE)
KT_ORDERED_TYPE(kt_type_short, "kotlin.", "Short", sizeof(KObject), 0, NULL, kt_number_interfaces, KT_ORDER_SHORT)
KT_ORDERED_TYPE(kt_type_int, "kotlin.", "Int", sizeof(KObject), 0, NULL, kt_number_interfaces, KT_ORDER_INT)
KT_ORDERED_TYPE(kt_type_long, "kotlin.", "Long", sizeof(KObject), 0, NULL, kt_number_interfaces, KT_ORDER_LONG)
KT_ORDERED_TYPE(kt_type_char, "kotlin.", "Char", sizeof(KObject), 0, NULL, kt_comparable_interfaces, KT_ORDER_CHAR)
KT_ORDERED_TYPE(kt_type_boolean, "kotlin.", "Boolean", sizeof(KObject), 0, NULL, kt_comparable_interfaces, KT_ORDER_BOOLEAN)
KT_ORDERED_TYPE(kt_type_float, "kotlin.", "Float", sizeof(KObject), 0, NULL, kt_number_interfaces, KT_ORDER_FLOAT)
KT_ORDERED_TYPE(kt_type_double, "kotlin.", "Double", sizeof(KObject), 0, NULL, kt_number_interfaces, KT_ORDER_DOUBLE)
KT_TYPE(kt_type_unit, "kotlin.", "Unit", sizeof(KObject), 0, NULL)
KT_TYPE(kt_type_nothing, "kotlin.", "Nothing", sizeof(KObject), 0, NULL)

/* Kotlin's four unsigned integers. Each is a value class over a signed primitive, and the generated
   code carries it as the machine integer it wraps — the right machine shape, and the wrong one to
   ask questions of, since `4294967295u` is that `Int`'s bits and not its value. A descriptor of its
   own is what keeps `1u as? Int` false and makes a boxed one render its value; the bits live in the
   signed field of the matching width, and only the descriptor says how to read them. */
KT_ORDERED_TYPE(kt_type_ubyte, "kotlin.", "UByte", sizeof(KObject), 0, NULL, kt_comparable_interfaces, KT_ORDER_UBYTE)
KT_ORDERED_TYPE(kt_type_ushort, "kotlin.", "UShort", sizeof(KObject), 0, NULL, kt_comparable_interfaces, KT_ORDER_USHORT)
KT_ORDERED_TYPE(kt_type_uint, "kotlin.", "UInt", sizeof(KObject), 0, NULL, kt_comparable_interfaces, KT_ORDER_UINT)
KT_ORDERED_TYPE(kt_type_ulong, "kotlin.", "ULong", sizeof(KObject), 0, NULL, kt_comparable_interfaces, KT_ORDER_ULONG)

#undef KT_TYPE

KRef kt_new(const KType *type) { return (KRef)kt_gc_allocate(type, sizeof(KObject)); }

/* ---- strings ------------------------------------------------------------------------------- */

KRef kt_string_of(KRef storage, const char *bytes, kt_int byte_length) {
    KRef object = (KRef)kt_gc_allocate(&kt_type_string, sizeof(KString));
    object->as.string.storage = storage;
    object->as.string.bytes = bytes;
    object->as.string.byte_length = byte_length;
    object->as.string.units_plus_one = 0;
    ((KString *)object)->cursor = 0;
    ((KString *)object)->checkpoints = NULL;
    return object;
}

KRef kt_string_utf8(const char *bytes, kt_int byte_length) {
    return kt_string_of(NULL, bytes, byte_length);
}

/* The text a value holds, for the questions Kotlin asks about a string's CONTENT.
   Answering for a `StringBuilder` as well as a `String` is what lets `length`, `s[i]`, iteration
   and comparison serve both from one implementation, in the way `kt_list_size` already serves both
   list shapes: the question is about the text, and a builder has text. */
static const char *kt_text_of(KRef self, kt_int *byte_length);

/* Kotlin's `String.length` counts UTF-16 CODE UNITS; a krusty string holds UTF-8. The byte length
   is therefore not the answer, and neither is the code-point count. In UTF-8 a byte that is not a
   continuation byte (`10xxxxxx`) starts exactly one code point, so counting those counts code
   points; of those, only the ones a four-byte sequence starts (`11110xxx`, i.e. above U+FFFF) are
   written as a SURROGATE PAIR in UTF-16 and contribute two units. Everything else contributes one.

   This walks the bytes, which is what a string that stores UTF-8 costs; a `String` keeps the count
   once made, because its text never changes. A builder's text does, so it is walked each time. */
kt_int kt_string_length(KRef self) {
    /* Text the PROGRAM wrote: a class implementing `kotlin.CharSequence`, whose own `length` its
       descriptor records. Asked first, because `kt_text_of` reads a string's own storage and an
       object of the program's holds none. */
    if (self != NULL && KT_WALK(self->header.type, walk_length) != NULL) {
        return KT_WALK(self->header.type, walk_length)(self);
    }
    bool string = self != NULL && self->header.type == &kt_type_string;
    if (string && self->as.string.units_plus_one != 0) {
        return self->as.string.units_plus_one - 1;
    }
    bool builder = self != NULL && self->header.type == &kt_type_string_builder;
    if (builder && ((KStringBuilder *)self)->units_plus_one != 0) {
        return ((KStringBuilder *)self)->units_plus_one - 1;
    }
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    kt_int units = 0;
    for (kt_int index = 0; index < byte_length; index++) {
        unsigned char byte = (unsigned char)bytes[index];
        if ((byte & 0xC0u) == 0x80u) {
            continue;
        }
        units += (byte >= 0xF0u) ? 2 : 1;
    }
    /* `units_plus_one` is signed. An all-ASCII string may legitimately have INT32_MAX units, so
       leave that one uncached rather than overflowing while encoding the zero sentinel. */
    if (string && units < INT32_MAX) {
        self->as.string.units_plus_one = units + 1;
    }
    if (builder && units < INT32_MAX) {
        ((KStringBuilder *)self)->units_plus_one = units + 1;
    }
    return units;
}

/* A string or builder has built-in text storage. */
kt_boolean kt_has_text_storage(KRef object) {
    if (object == NULL) {
        return false;
    }
    const KType *type = object->header.type;
    return type == &kt_type_string || type == &kt_type_string_builder;
}

/* Built-in storage, or the thunk an emitted class may install. */
kt_boolean kt_has_text_index(KRef object) {
    return kt_has_text_storage(object)
           || (object != NULL && KT_WALK(object->header.type, walk_char_at) != NULL);
}

/* `s[index]` — the UTF-16 code unit at `index`.

   The text is stored as UTF-8, and Kotlin indexes by UTF-16 unit, so this walks the bytes the same
   way `kt_string_length` counts them: a byte that is not a continuation byte starts one code point,
   and one above U+FFFF occupies TWO units. A string's walk resumes from its cursor (see
   `KString`) when the index lies at or past it, so an ascending scan by index walks the text once;
   an index before the cursor walks from the start. */
kt_char kt_string_get(KRef self, kt_int index) {
    if (self != NULL && KT_WALK(self->header.type, walk_char_at) != NULL) {
        return KT_WALK(self->header.type, walk_char_at)(self, index);
    }
    /* The walk below finds the character `index` falls BEFORE the end of, which a negative index
       does on the first one; only the end of the walk raises, and that covers indices past the
       end. */
    if (index < 0) {
        kt_text_index_out_of_bounds(self, index, kt_string_length(self));
        return 0;
    }
    /* All-ASCII text is indexed directly: counting it once (see `kt_string_length`) is what
       tells the two apart, and costs no more than the first walk would have. */
    if (self != NULL && self->header.type == &kt_type_string) {
        kt_int units = kt_string_length(self);
        if (units == self->as.string.byte_length) {
            if (index >= units) {
                kt_text_index_out_of_bounds(self, index, units);
                return 0;
            }
            return (kt_char)(unsigned char)self->as.string.bytes[index];
        }
    }
    kt_boolean split = 0;
    kt_int at = kt_string_offset(self, index, &split);
    if (at < 0) {
        return 0;
    }
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    if (at >= byte_length) {
        kt_text_index_out_of_bounds(self, index, kt_string_length(self));
        return 0;
    }
    kt_int width = 0;
    uint32_t code = kt_code_point_at(bytes, at, &width);
    if (width == 4) {
        /* Above the BMP: the pair Kotlin stores, high unit first. */
        uint32_t rest = code - 0x10000u;
        return (kt_char)(split ? 0xDC00u + (rest & 0x3FFu) : 0xD800u + (rest >> 10));
    }
    return (kt_char)code;
}

KUnits kt_units_of(KRef self) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    KUnits units = {bytes, byte_length, 0, 0};
    return units;
}

/* The next unit, or zero when the text is exhausted. */
kt_boolean kt_units_next(KUnits *units, kt_char *out) {
    if (units->pending != 0) {
        *out = (kt_char)units->pending;
        units->pending = 0;
        return 1;
    }
    if (units->at >= units->byte_length) {
        return 0;
    }
    const char *bytes = units->bytes;
    kt_int at = units->at;
    unsigned char lead = (unsigned char)bytes[at];
    kt_int width = lead < 0x80u ? 1 : lead < 0xE0u ? 2 : lead < 0xF0u ? 3 : 4;
    uint32_t code = lead;
    if (width == 2) {
        code = ((uint32_t)(lead & 0x1Fu) << 6) | ((unsigned char)bytes[at + 1] & 0x3Fu);
    } else if (width == 3) {
        code = ((uint32_t)(lead & 0x0Fu) << 12)
               | (((uint32_t)(unsigned char)bytes[at + 1] & 0x3Fu) << 6)
               | ((unsigned char)bytes[at + 2] & 0x3Fu);
    } else if (width == 4) {
        uint32_t rest = (((uint32_t)(lead & 0x07u) << 18)
                         | (((uint32_t)(unsigned char)bytes[at + 1] & 0x3Fu) << 12)
                         | (((uint32_t)(unsigned char)bytes[at + 2] & 0x3Fu) << 6)
                         | ((unsigned char)bytes[at + 3] & 0x3Fu))
                        - 0x10000u;
        units->pending = 0xDC00u + (rest & 0x3FFu);
        code = 0xD800u + (rest >> 10);
    }
    units->at = at + width;
    *out = (kt_char)code;
    return 1;
}

#ifndef KT_DEFAULT_LIBRARY_QUIRKS
#define KT_DEFAULT_LIBRARY_QUIRKS                                          \
    (KT_LIBRARY_STRING_ORDER_IS_SIGN |                                     \
     KT_LIBRARY_BUILDER_REVERSED_RANGE_IS_ILLEGAL_ARGUMENT |                \
     KT_LIBRARY_REFERENCE_EQUALITY_ASKS_RECEIVER |                          \
     KT_LIBRARY_ENCODES_LONE_SURROGATE_AS_REPLACEMENT)
#endif
static kt_int kt_library_quirks = KT_DEFAULT_LIBRARY_QUIRKS;

void kt_runtime_library_quirks(kt_int quirks) { kt_library_quirks = quirks; }

kt_boolean kt_library_quirk(kt_int quirk) { return (kt_library_quirks & quirk) != 0; }

kt_int kt_string_compare_to(KRef a, KRef b) {
    KUnits left = kt_units_of(a);
    KUnits right = kt_units_of(b);
    for (;;) {
        kt_char x = 0;
        kt_char y = 0;
        kt_boolean has_left = kt_units_next(&left, &x);
        kt_boolean has_right = kt_units_next(&right, &y);
        /* The difference of the first units that differ, or of the lengths when one string is a
           prefix of the other. Kotlin/Native's `compareTo` answers only its sign. */
        kt_int difference = 0;
        if (!has_left || !has_right) {
            difference = kt_string_length(a) - kt_string_length(b);
        } else if (x != y) {
            difference = (kt_int)x - (kt_int)y;
        } else {
            continue;
        }
        if (kt_library_quirks & KT_LIBRARY_STRING_ORDER_IS_SIGN) {
            return (difference > 0) - (difference < 0);
        }
        return difference;
    }
}

/* The code point beginning at byte `at`, with the width of its encoding written to `width`.

   The UTF-16 walk above answers in UNITS, which is what Kotlin counts; the questions below —
   whitespace, reversal — are about CHARACTERS, and a character above U+FFFF is one of those and
   two of the other. Decoding once per character rather than per unit is what keeps a surrogate
   pair from being split by an operation that has no business splitting it. */
uint32_t kt_code_point_at(const char *bytes, kt_int at, kt_int *width) {
    unsigned char lead = (unsigned char)bytes[at];
    if (lead < 0x80u) {
        *width = 1;
        return lead;
    }
    if (lead < 0xE0u) {
        *width = 2;
        return ((uint32_t)(lead & 0x1Fu) << 6) | ((unsigned char)bytes[at + 1] & 0x3Fu);
    }
    if (lead < 0xF0u) {
        *width = 3;
        return ((uint32_t)(lead & 0x0Fu) << 12)
               | (((uint32_t)(unsigned char)bytes[at + 1] & 0x3Fu) << 6)
               | ((unsigned char)bytes[at + 2] & 0x3Fu);
    }
    *width = 4;
    return ((uint32_t)(lead & 0x07u) << 18)
           | (((uint32_t)(unsigned char)bytes[at + 1] & 0x3Fu) << 12)
           | (((uint32_t)(unsigned char)bytes[at + 2] & 0x3Fu) << 6)
           | ((unsigned char)bytes[at + 3] & 0x3Fu);
}

/* Kotlin's `Char.isWhitespace()`, which is Java's `isWhitespace(c) || isSpaceChar(c)` — the UNION,
   so the non-breaking spaces that `isWhitespace` alone excludes (U+00A0, U+2007, U+202F) are
   whitespace here. Listing the code points is the whole of the definition: the set is closed and
   small, and a table lookup into a Unicode database would answer the same thing at more cost. */
static kt_boolean kt_is_whitespace(uint32_t code) {
    if (code <= 0x20u) {
        /* Tab, the line breaks, and the file/group/record/unit separators, plus the space. */
        return (code >= 0x09u && code <= 0x0Du) || (code >= 0x1Cu && code <= 0x20u);
    }
    if (code >= 0x2000u && code <= 0x200Au) {
        return 1;
    }
    /* Not U+0085 (NEXT LINE): it is a control character outside Java's list of whitespace controls
       and not a space character either, so the JVM answers false for it. */
    return code == 0xA0u || code == 0x1680u || code == 0x2028u
           || code == 0x2029u || code == 0x202Fu || code == 0x205Fu || code == 0x3000u;
}

/* A string over the receiver's bytes from `from` (inclusive) to `to`, sharing the receiver's
   storage where it can.

   A STRING's text is immutable, so a slice of it is a view — the same trade `substring` makes. A
   BUILDER's is not: a later `append` may replace the very array the text lives in, so a string cut
   from one takes a copy. Both shapes reach here because the `kotlin.text` members these serve are
   declared on `CharSequence`. */
static KRef kt_string_slice(KRef self, kt_int from, kt_int to) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    kt_int length = to - from;
    if (self->header.type == &kt_type_string_builder) {
        KByteArray *copied = kt_bytes_new(length);
        memcpy(kt_bytes_of(copied), bytes + from, (size_t)length);
        return kt_string_of((KRef)copied, kt_bytes_of(copied), length);
    }
    return kt_string_of(self->as.string.storage, self->as.string.bytes + from, length);
}

static kt_int kt_render_char(kt_char unit, char *buffer);

/* Units between two checkpoints of a string's table. A lookup on non-ASCII text walks at most this
   many units from a checkpoint, however far it is from the start, the end and the last lookup. */
#define KT_CHECKPOINT_SPAN 128

/* The table starts with the string's kept hash: one word, read and written whole, holding the hash
   with bit 32 set, or zero while none is kept. */
#define KT_CHECKPOINTS_HASH_BYTES 8
_Static_assert(sizeof(KByteArray) % _Alignof(uint64_t) == 0, "the kept hash must be aligned");

/* The most bytes of non-ASCII text that are hashed again on every call rather than kept. */
#define KT_HASH_AGAIN_BYTES 128

/* The side table of `self`, built on first use. After the kept hash, entry `k` is the (unit, byte) pair of the
   first character starting at or after unit `k * KT_CHECKPOINT_SPAN`, each half an int32 in a heap
   byte array: one pair per span, so about 6% of the units. The text is immutable and a table is
   complete before it is published, so two threads that both build one publish equal tables. */
static KRef kt_string_checkpoints(KRef self, const char *bytes, kt_int byte_length, kt_int units) {
    KString *string = (KString *)self;
    KRef built = __atomic_load_n(&string->checkpoints, __ATOMIC_ACQUIRE);
    if (built != NULL) {
        return built;
    }
    kt_int entries = units / KT_CHECKPOINT_SPAN + 1;
    KByteArray *table = kt_bytes_new(KT_CHECKPOINTS_HASH_BYTES + entries * 8);
    /* The allocation may collect; the text is read through `bytes`, which `self` keeps alive. */
    memset(kt_bytes_of(table), 0, KT_CHECKPOINTS_HASH_BYTES);
    char *out = kt_bytes_of(table) + KT_CHECKPOINTS_HASH_BYTES;
    kt_int next = 0;
    kt_int unit = 0;
    kt_int at = 0;
    while (next < entries) {
        if (at >= byte_length) {
            unit = units;
            at = byte_length;
        }
        if (unit >= next * KT_CHECKPOINT_SPAN) {
            int32_t pair[2] = {unit, at};
            memcpy(out + (size_t)next * 8, pair, 8);
            next++;
            continue;
        }
        unsigned char lead = (unsigned char)bytes[at];
        kt_int width = lead < 0x80u ? 1 : lead < 0xE0u ? 2 : lead < 0xF0u ? 3 : 4;
        unit += width == 4 ? 2 : 1;
        at += width;
    }
    __atomic_store_n(&string->checkpoints, (KRef)table, __ATOMIC_RELEASE);
    return (KRef)table;
}

bool kt_string_kept_long_hash(KRef self, uint32_t *hash) {
    if (self->as.string.byte_length <= KT_HASH_AGAIN_BYTES) {
        return false;
    }
    KRef table = __atomic_load_n(&((KString *)self)->checkpoints, __ATOMIC_ACQUIRE);
    if (table == NULL) {
        return false;
    }
    uint64_t kept = __atomic_load_n((uint64_t *)kt_bytes_of((KByteArray *)table), __ATOMIC_RELAXED);
    *hash = (uint32_t)kept;
    return kept != 0;
}

/* Two threads may each build and publish a table; the one replaced takes its hash with it, and the
   next call keeps the same value again. */
void kt_string_keep_long_hash(KRef self, uint32_t hash) {
    kt_int byte_length = self->as.string.byte_length;
    if (byte_length <= KT_HASH_AGAIN_BYTES) {
        return;
    }
    KRef table = kt_string_checkpoints(self, self->as.string.bytes, byte_length,
                                       kt_string_length(self));
    __atomic_store_n((uint64_t *)kt_bytes_of((KByteArray *)table), ((uint64_t)1 << 32) | hash,
                     __ATOMIC_RELAXED);
}

/* The BYTE offset of the character in which UTF-16 unit `index` falls; `index` equal to the length
   answers the end of the text. When `index` is the SECOND unit of a character above U+FFFF — a
   bound between the halves of its surrogate pair — the offset is that character's and `*split` is
   set; otherwise the unit begins the character there and `*split` is clear. An index outside the
   text raises Kotlin's `IndexOutOfBoundsException` and answers -1, which is the caller's signal to
   return rather than slice: `kt_throw` comes back. */
kt_int kt_string_offset(KRef self, kt_int index, kt_boolean *split) {
    *split = 0;
    /* Before the walk, which would otherwise take a negative index for one that falls inside the
       first character. */
    if (index < 0) {
        kt_text_index_out_of_bounds(self, index, kt_string_length(self));
        return -1;
    }
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    kt_int unit = 0;
    kt_int at = 0;
    uint64_t *cursor = NULL;
    bool is_string = self != NULL && self->header.type == &kt_type_string;
    bool is_builder = self != NULL && self->header.type == &kt_type_string_builder;
    if (is_string || is_builder) {
        /* All-ASCII text, which the cached length tells apart (see `kt_string_length`), has one
           byte per unit: the offset is the index itself. */
        kt_int units = kt_string_length(self);
        if (units == byte_length) {
            if (index > units) {
                kt_text_index_out_of_bounds(self, index, units);
                return -1;
            }
            return index;
        }
        /* Other text starts from the nearest of three known places: the start, the end, and the
           place the last lookup stopped, which it may walk forward or BACK from. A scan in either
           direction therefore walks the text once in total (see `kt_string_get`). */
        cursor = is_string ? &((KString *)self)->cursor : &((KStringBuilder *)self)->cursor;
        uint64_t resumed = __atomic_load_n(cursor, __ATOMIC_RELAXED);
        kt_int near_unit = (kt_int)(uint32_t)resumed;
        kt_int near_at = (kt_int)(resumed >> 32);
        kt_int from_cursor = index > near_unit ? index - near_unit : near_unit - index;
        if (from_cursor > index && index >= 0) {
            near_unit = 0;
            near_at = 0;
            from_cursor = index;
        }
        if (units - index < from_cursor && index <= units) {
            near_unit = units;
            near_at = byte_length;
        }
        kt_int distance = from_cursor < units - index ? from_cursor : units - index;
        if (is_string && index <= units && distance > KT_CHECKPOINT_SPAN) {
            /* Far from every known place: start from the checkpoint at or before `index`. */
            KRef table = kt_string_checkpoints(self, bytes, byte_length, units);
            const char *entries = kt_bytes_of((KByteArray *)table) + KT_CHECKPOINTS_HASH_BYTES;
            kt_int slot = index / KT_CHECKPOINT_SPAN;
            int32_t pair[2];
            memcpy(pair, entries + (size_t)slot * 8, 8);
            if (pair[0] > index && slot > 0) {
                memcpy(pair, entries + (size_t)(slot - 1) * 8, 8);
            }
            near_unit = pair[0];
            near_at = pair[1];
        }
        unit = near_unit;
        at = near_at;
        /* Back to the character whose first unit is at or before `index`. */
        while (unit > index) {
            at--;
            while (at > 0 && ((unsigned char)bytes[at] & 0xC0u) == 0x80u) {
                at--;
            }
            unsigned char lead = (unsigned char)bytes[at];
            unit -= lead >= 0xF0u ? 2 : 1;
        }
        if (unit < index && at < byte_length && (unsigned char)bytes[at] >= 0xF0u
            && index == unit + 1) {
            *split = 1;
            __atomic_store_n(cursor, ((uint64_t)(uint32_t)at << 32) | (uint32_t)unit,
                             __ATOMIC_RELAXED);
            return at;
        }
    }
    while (at < byte_length) {
        if (unit == index) {
            break;
        }
        unsigned char lead = (unsigned char)bytes[at];
        kt_int width = lead < 0x80u ? 1 : lead < 0xE0u ? 2 : lead < 0xF0u ? 3 : 4;
        kt_int units = width == 4 ? 2 : 1;
        if (index < unit + units) {
            *split = 1;
            break;
        }
        unit += units;
        at += width;
    }
    if (at < byte_length || unit == index) {
        if (cursor != NULL) {
            __atomic_store_n(cursor, ((uint64_t)(uint32_t)at << 32) | (uint32_t)unit,
                             __ATOMIC_RELAXED);
        }
        return at;
    }
    kt_text_index_out_of_bounds(self, index, unit);
    return -1;
}

/* A walk over `self` positioned at UTF-16 unit `index`, which must lie within the text. The
   position costs `kt_string_offset`, so an all-ASCII string is entered in constant time. */
KUnits kt_units_from(KRef self, kt_int index) {
    KUnits units = kt_units_of(self);
    kt_boolean split = 0;
    kt_int at = kt_string_offset(self, index, &split);
    if (at < 0) {
        return units;
    }
    if (split) {
        kt_int width = 0;
        uint32_t rest = kt_code_point_at(units.bytes, at, &width) - 0x10000u;
        units.at = at + width;
        units.pending = 0xDC00u + (rest & 0x3FFu);
    } else {
        units.at = at;
    }
    return units;
}

/* The text between two bounds `kt_string_offset` found. Bounds on character boundaries are a plain
   slice, which shares a string's storage and copies a builder's. A bound between the halves of a
   pair answers half a character, as the JVM's `"😀".substring(0, 1)` is the lone high surrogate
   D83D: the LOW half of the character a split start falls in (in the three bytes a lone unit
   encodes to), the whole characters after it, and the HIGH half of the character a split end falls
   in. Concatenating the two halves back together rejoins them into the character. */
static KRef kt_string_cut(KRef self, kt_int from, kt_boolean from_split, kt_int to,
                          kt_boolean to_split) {
    if (!from_split && !to_split) {
        return kt_string_slice(self, from, to);
    }
    /* Both bounds inside the same character: `substring(1, 1)` of it, which is empty. */
    if (from_split && to_split && from == to) {
        return kt_string_utf8("", 0);
    }
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    char head[3];
    char tail[3];
    kt_int head_length = 0;
    kt_int tail_length = 0;
    kt_int whole_from = from;
    if (from_split) {
        kt_int width = 0;
        uint32_t rest = kt_code_point_at(bytes, from, &width) - 0x10000u;
        head_length = kt_render_char((kt_char)(0xDC00u + (rest & 0x3FFu)), head);
        whole_from = from + width;
    }
    if (to_split) {
        kt_int width = 0;
        uint32_t rest = kt_code_point_at(bytes, to, &width) - 0x10000u;
        tail_length = kt_render_char((kt_char)(0xD800u + (rest >> 10)), tail);
    }
    kt_int whole = to - whole_from;
    kt_int length = head_length + whole + tail_length;
    /* A copy for either shape of receiver: the halves exist in no storage to share. The text is
       read again after the allocation, so what the collector must keep across it is `self`, which
       this frame still names. */
    KByteArray *cut = kt_bytes_new(length);
    char *out = kt_bytes_of(cut);
    bytes = kt_text_of(self, &byte_length);
    memcpy(out, head, (size_t)head_length);
    memcpy(out + head_length, bytes + whole_from, (size_t)whole);
    memcpy(out + head_length + whole, tail, (size_t)tail_length);
    return kt_string_of((KRef)cut, out, length);
}

/* `substring` and `subSequence`, on a `String` or a `StringBuilder` receiver: Kotlin declares the
   member on `CharSequence`, and routing admits both. After a raise these return the receiver rather
   than a slice, for the reason `kt_string_first` gives: the call site tests for the exception
   before it reads the answer, and a slice cut from bounds that were refused would be text of
   negative length. */
KRef kt_string_substring(KRef self, kt_int start, kt_int end) {
    /* Kotlin/Native's type, as `kt_text_index_out_of_bounds` has it, and the JVM's wording,
       `Range [-1, 2) out of bounds for length 3`. */
    kt_int length = kt_string_length(self);
    if (self->header.type != &kt_type_string &&
        (kt_library_quirks & KT_LIBRARY_BUILDER_REVERSED_RANGE_IS_ILLEGAL_ARGUMENT)) {
        /* A `StringBuilder` checks as Kotlin/Native's `AbstractList.checkBoundsIndexes` does: an
           index outside its length first, then a start past the end as an illegal argument. */
        if (start < 0 || end > length) {
            KRef message = kt_bounds_text("startIndex: ", start, ", endIndex: ", end, ", size: ",
                                          length);
            kt_throw(kt_throwable_new(&kt_type_index_out_of_bounds_exception, message));
            return self;
        }
        if (start > end) {
            KRef message = kt_bounds_text("startIndex: ", start, " > endIndex: ", end, NULL, 0);
            kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception, message));
            return self;
        }
    }
    if (start < 0 || end > length || start > end) {
        KRef message = kt_bounds_text("Range [", start, ", ", end, ") out of bounds for length ",
                                      length);
        kt_throw(kt_throwable_new(self->header.type == &kt_type_string
                                      ? &kt_type_array_index_out_of_bounds_exception
                                      : &kt_type_index_out_of_bounds_exception,
                                  message));
        return self;
    }
    kt_boolean from_split = 0;
    kt_int from = kt_string_offset(self, start, &from_split);
    if (from < 0) {
        return self;
    }
    kt_boolean to_split = 0;
    kt_int to = kt_string_offset(self, end, &to_split);
    if (to < 0) {
        return self;
    }
    return kt_string_cut(self, from, from_split, to, to_split);
}

KRef kt_string_substring_from(KRef self, kt_int start) {
    return kt_string_substring(self, start, kt_string_length(self));
}

/* `s.isEmpty()` and `s.isNotEmpty()`. No walk is needed and none would help: a text has zero
   UTF-16 units exactly when it has zero bytes, since every encoding is at least one byte long. */
kt_boolean kt_string_is_empty(KRef self) {
    if (self != NULL && KT_WALK(self->header.type, walk_length) != NULL) {
        return KT_WALK(self->header.type, walk_length)(self) == 0;
    }
    kt_int byte_length = 0;
    (void)kt_text_of(self, &byte_length);
    return byte_length == 0;
}

kt_boolean kt_string_is_not_empty(KRef self) { return !kt_string_is_empty(self); }

/* `s.isBlank()` and `s.isNotBlank()`: empty, or whitespace all the way through. */
kt_boolean kt_string_is_blank(KRef self) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    for (kt_int at = 0; at < byte_length;) {
        kt_int width = 0;
        if (!kt_is_whitespace(kt_code_point_at(bytes, at, &width))) {
            return 0;
        }
        at += width;
    }
    return 1;
}

kt_boolean kt_string_is_not_blank(KRef self) { return !kt_string_is_blank(self); }

/* `s.trim()`, `s.trimStart()` and `s.trimEnd()`. The bounds are found by character and cut on a
   character boundary, so the result is always well-formed text. */
static void kt_string_trimmed(KRef self, kt_int *from, kt_int *to) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    kt_int start = 0;
    while (start < byte_length) {
        kt_int width = 0;
        if (!kt_is_whitespace(kt_code_point_at(bytes, start, &width))) {
            break;
        }
        start += width;
    }
    kt_int end = byte_length;
    while (end > start) {
        /* Back up over the continuation bytes to the character's lead byte: the walk runs forward
           everywhere else, and this is the one place that needs the previous character. */
        kt_int back = end - 1;
        while (back > start && ((unsigned char)bytes[back] & 0xC0u) == 0x80u) {
            back--;
        }
        kt_int width = 0;
        if (!kt_is_whitespace(kt_code_point_at(bytes, back, &width))) {
            break;
        }
        end = back;
    }
    *from = start;
    *to = end;
}

KRef kt_string_trim(KRef self) {
    kt_int from = 0;
    kt_int to = 0;
    kt_string_trimmed(self, &from, &to);
    return kt_string_slice(self, from, to);
}

KRef kt_string_trim_start(KRef self) {
    kt_int from = 0;
    kt_int to = 0;
    kt_string_trimmed(self, &from, &to);
    kt_int byte_length = 0;
    (void)kt_text_of(self, &byte_length);
    return kt_string_slice(self, from, byte_length);
}

KRef kt_string_trim_end(KRef self) {
    kt_int from = 0;
    kt_int to = 0;
    kt_string_trimmed(self, &from, &to);
    return kt_string_slice(self, 0, to);
}

/* Whether the receiver's bytes hold `other`'s at `at`. */
static kt_boolean kt_bytes_match(const char *bytes, kt_int at, const char *wanted, kt_int length) {
    for (kt_int index = 0; index < length; index++) {
        if (bytes[at + index] != wanted[index]) {
            return 0;
        }
    }
    return 1;
}

/* Whether any of these bytes is a lone surrogate as `kt_render_char` writes one: `ED` followed by
   `A0..BF`. `ED` is always a lead byte, so where it stands one encoding begins. */
static kt_boolean kt_holds_surrogate_half(const char *bytes, kt_int length) {
    for (kt_int at = 0; at + 1 < length; at++) {
        if ((unsigned char)bytes[at] == 0xEDu && (unsigned char)bytes[at + 1] >= 0xA0u) {
            return 1;
        }
    }
    return 0;
}

/* Whether the units `text` has left begin with every unit `wanted` has left. Both walks arrive by
   value, so a caller keeps its own place and can try again one unit further on. */
static kt_boolean kt_units_begin_with(KUnits text, KUnits wanted) {
    kt_char unit = 0;
    while (kt_units_next(&wanted, &unit)) {
        kt_char have = 0;
        if (!kt_units_next(&text, &have) || have != unit) {
            return 0;
        }
    }
    return 1;
}

/* `s.startsWith(prefix)`, `s.endsWith(suffix)` and `s.contains(other)`, which Kotlin answers by
   UTF-16 unit. Bytes settle all three while neither text holds a lone surrogate, UTF-8 being a
   prefix code. A lone half is one unit of a character the other text may hold WHOLE, in four bytes
   that share none of the half's three (`"😀"` holds `"\uD83D"` on the JVM), so a text with one is
   compared unit by unit. Only the case-SENSITIVE forms reach here; the generator declines
   `ignoreCase = true`, a question about Unicode case folding rather than about text. */
kt_boolean kt_string_starts_with(KRef self, KRef prefix) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    kt_int head = 0;
    const char *wanted = kt_text_of(prefix, &head);
    if (kt_holds_surrogate_half(bytes, byte_length) || kt_holds_surrogate_half(wanted, head)) {
        return kt_units_begin_with(kt_units_of(self), kt_units_of(prefix));
    }
    return head <= byte_length && kt_bytes_match(bytes, 0, wanted, head);
}

kt_boolean kt_string_ends_with(KRef self, KRef suffix) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    kt_int tail = 0;
    const char *wanted = kt_text_of(suffix, &tail);
    if (kt_holds_surrogate_half(bytes, byte_length) || kt_holds_surrogate_half(wanted, tail)) {
        kt_int length = kt_string_length(self);
        kt_int suffix_length = kt_string_length(suffix);
        if (suffix_length > length) {
            return 0;
        }
        return kt_units_begin_with(kt_units_from(self, length - suffix_length), kt_units_of(suffix));
    }
    return tail <= byte_length && kt_bytes_match(bytes, byte_length - tail, wanted, tail);
}

kt_boolean kt_string_contains(KRef self, KRef other) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    kt_int wanted_length = 0;
    const char *wanted = kt_text_of(other, &wanted_length);
    if (kt_holds_surrogate_half(bytes, byte_length)
        || kt_holds_surrogate_half(wanted, wanted_length)) {
        KUnits text = kt_units_of(self);
        KUnits sought = kt_units_of(other);
        for (;;) {
            if (kt_units_begin_with(text, sought)) {
                return 1;
            }
            kt_char skipped = 0;
            if (!kt_units_next(&text, &skipped)) {
                return 0;
            }
        }
    }
    for (kt_int at = 0; at + wanted_length <= byte_length; at++) {
        if (kt_bytes_match(bytes, at, wanted, wanted_length)) {
            return 1;
        }
    }
    return 0;
}

/* Whether `length` UTF-16 units of `self` from `self_offset` equal those of `other` from
   `other_offset`: Kotlin/Native's `Kotlin_String_unsafeRangeEquals`, which `regionMatches` calls
   once it has checked both ranges against their strings' lengths. It walks units rather than
   bytes, because an offset may fall between the halves of a surrogate pair. */
kt_boolean kt_string_range_equals(KRef self, kt_int self_offset, KRef other, kt_int other_offset,
                                  kt_int length) {
    KUnits left = kt_units_from(self, self_offset);
    KUnits right = kt_units_from(other, other_offset);
    kt_char x = 0;
    kt_char y = 0;
    for (kt_int unit = 0; unit < length; unit++) {
        if (!kt_units_next(&left, &x) || !kt_units_next(&right, &y) || x != y) {
            return 0;
        }
    }
    return 1;
}

/* `s.removeSuffix(suffix)`, for a `String` or a `StringBuilder` receiver and suffix. It is
   `endsWith` and then `substring` by unit, which is how Kotlin defines it, and that is what cuts a
   pair in two when the suffix is its low half: `"😀".removeSuffix("\uDE00")` is `"\uD83D"`.

   A string that does not end with the suffix comes back as itself; a builder does not. Kotlin's
   answer for a `CharSequence` is `subSequence(0, length)`, a string of its own, and handing back
   the builder would let the next `append` change text the program already holds. */
KRef kt_string_remove_suffix(KRef self, KRef suffix) {
    kt_int length = kt_string_length(self);
    kt_int kept = kt_string_ends_with(self, suffix) ? length - kt_string_length(suffix) : length;
    if (kept == length && self->header.type != &kt_type_string_builder) {
        return self;
    }
    return kt_string_substring(self, 0, kept);
}

/* `s.repeat(n)`. A negative count is Kotlin's own `IllegalArgumentException`. */
KRef kt_string_repeat(KRef self, kt_int count) {
    if (count < 0) {
        KRef message = kt_string_plus(kt_string_utf8("Count 'n' must be non-negative, but was ", 40),
                                      kt_to_string(kt_box_int(count)));
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception,
                                  kt_string_plus(message, kt_string_utf8(".", 1))));
        /* `kt_throw` comes back; the length below would be negative. See `kt_string_first`. */
        return self;
    }
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    /* Multiplied out in 64 bits: the product of two lengths need not fit in one, and a length that
       wrapped would either be negative or name a buffer smaller than the copies written into it.
       Text longer than any array can hold is memory the runtime cannot provide. */
    uint64_t total = (uint64_t)byte_length * (uint64_t)count;
    if (total > (uint64_t)INT32_MAX) {
        kt_fail_oom();
    }
    KByteArray *joined = kt_bytes_new((kt_int)total);
    for (kt_int time = 0; time < count; time++) {
        memcpy(kt_bytes_of(joined) + (size_t)time * (size_t)byte_length, bytes,
               (size_t)byte_length);
    }
    return kt_string_of((KRef)joined, kt_bytes_of(joined), (kt_int)total);
}

/* `s.reversed()`. Reversal is by CHARACTER, not by UTF-16 unit: Kotlin's own answer keeps a
   surrogate pair together, and so does moving whole UTF-8 encodings. */
KRef kt_string_reversed(KRef self) {
    kt_int byte_length = 0;
    const char *bytes = kt_text_of(self, &byte_length);
    KByteArray *reversed = kt_bytes_new(byte_length);
    char *out = kt_bytes_of(reversed);
    kt_int written = byte_length;
    for (kt_int at = 0; at < byte_length;) {
        kt_int width = 0;
        (void)kt_code_point_at(bytes, at, &width);
        written -= width;
        memcpy(out + written, bytes + at, (size_t)width);
        at += width;
    }
    return kt_string_of((KRef)reversed, out, byte_length);
}

/* `s.first()` and `s.last()` — the UTF-16 unit at either end. Kotlin raises
   `NoSuchElementException` on empty text, with its own wording. The raise is followed by a RETURN:
   `kt_throw` COMES BACK, and `kt_string_get` on empty text would raise its own over this one. The
   value returned is never read; the call site tests for the exception first. */
static kt_boolean kt_text_raise_when_empty(KRef self) {
    if (!kt_string_is_empty(self)) {
        return 0;
    }
    kt_throw(kt_throwable_new(&kt_type_no_such_element_exception,
                              kt_string_utf8("Char sequence is empty.", 23)));
    return 1;
}

kt_char kt_string_first(KRef self) {
    if (kt_text_raise_when_empty(self)) {
        return 0;
    }
    return kt_string_get(self, 0);
}

kt_char kt_string_last(KRef self) {
    if (kt_text_raise_when_empty(self)) {
        return 0;
    }
    return kt_string_get(self, kt_string_length(self) - 1);
}

/* Render a signed 64-bit value into `buffer` (at least 20 bytes); returns the length written. */
static kt_int kt_render_long(kt_long value, char *buffer) {
    char digits[20];
    kt_int count = 0;
    /* Negate into UNSIGNED space: `-Long.MIN_VALUE` does not exist as a signed value. */
    uint64_t magnitude = value < 0 ? (0u - (uint64_t)value) : (uint64_t)value;
    do {
        digits[count++] = (char)('0' + (magnitude % 10u));
        magnitude /= 10u;
    } while (magnitude != 0);

    kt_int length = 0;
    if (value < 0) {
        buffer[length++] = '-';
    }
    while (count > 0) {
        buffer[length++] = digits[--count];
    }
    return length;
}

/* A `Char` is one UTF-16 code unit; the BMP subset encodes directly as UTF-8. A SURROGATE is half
   of a character above U+FFFF and UTF-8 has no form for half a character, so one is written as the
   three bytes its code unit would encode to — and `kt_string_plus` joins such a high half with the
   low half that follows it into the character they spell. */
static kt_int kt_render_char(kt_char unit, char *buffer) {
    if (unit < 0x80) {
        buffer[0] = (char)unit;
        return 1;
    }
    if (unit < 0x800) {
        buffer[0] = (char)(0xC0 | (unit >> 6));
        buffer[1] = (char)(0x80 | (unit & 0x3F));
        return 2;
    }
    buffer[0] = (char)(0xE0 | (unit >> 12));
    buffer[1] = (char)(0x80 | ((unit >> 6) & 0x3F));
    buffer[2] = (char)(0x80 | (unit & 0x3F));
    return 3;
}

/* Kotlin/Native's `unsafeStringFromCharArray`: the text of `size` UTF-16 units of `chars` from
   `start`, the bounds already proven by the caller. A high surrogate followed by a low one is the
   one character they encode; any other surrogate is a lone unit, stored as the three bytes it
   encodes to, as every lone unit of a string is. `chars` is a root in the caller's frame across
   the allocation. */
KRef kt_string_from_char_array(KRef chars, kt_int start, kt_int size) {
    /* Three bytes bound a unit, and a pair's four bytes fit within the six its two units bound.
       Multiplied out in 64 bits: a slice of more than a third of the largest array would wrap the
       capacity, and text longer than any array can hold is memory the runtime cannot provide. */
    uint64_t capacity = (uint64_t)size * 3u;
    if (capacity > (uint64_t)INT32_MAX) {
        kt_fail_oom();
    }
    KByteArray *text = kt_bytes_new((kt_int)capacity);
    char *out = kt_bytes_of(text);
    const kt_char *units = (const kt_char *)((const KArray *)kt_array_storage(chars) + 1) + start;
    kt_int written = 0;
    for (kt_int at = 0; at < size; at++) {
        uint32_t unit = units[at];
        if (unit >= 0xD800u && unit < 0xDC00u && at + 1 < size && units[at + 1] >= 0xDC00u
            && units[at + 1] < 0xE000u) {
            uint32_t code = 0x10000u + ((unit - 0xD800u) << 10) + (units[at + 1] - 0xDC00u);
            out[written++] = (char)(0xF0 | (code >> 18));
            out[written++] = (char)(0x80 | ((code >> 12) & 0x3F));
            out[written++] = (char)(0x80 | ((code >> 6) & 0x3F));
            out[written++] = (char)(0x80 | (code & 0x3F));
            at++;
        } else {
            written += kt_render_char((kt_char)unit, out + written);
        }
    }
    return kt_string_of((KRef)text, out, written);
}

KRef kt_string_to_char_array(KRef text, KRef destination, kt_int destination_offset, kt_int start,
                             kt_int size) {
    kt_char *out = (kt_char *)((KArray *)kt_array_storage(destination) + 1) + destination_offset;
    KUnits units = kt_units_from(text, start);
    kt_char unit = 0;
    for (kt_int at = 0; at < size; at++) {
        (void)kt_units_next(&units, &unit);
        out[at] = unit;
    }
    return destination;
}

/* Kotlin/Native's `Kotlin_String_replace`, behind `String.replace(oldChar, newChar)`: every UTF-16
   unit equal to `old_char` becomes `new_char`. Units, not code points, so a surrogate half is
   replaced like any other and the pair around it is cut. A string with no such unit comes back
   as itself. */
KRef kt_string_replace_char(KRef self, kt_char old_char, kt_char new_char) {
    kt_int length = kt_string_length(self);
    if (kt_string_index_of_char(self, old_char, 0) < 0) {
        return self;
    }
    KRef chars = kt_array_new(&kt_type_char_array, length);
    kt_string_to_char_array(self, chars, 0, 0, length);
    kt_char *units = (kt_char *)((KArray *)kt_array_storage(chars) + 1);
    for (kt_int at = 0; at < length; at++) {
        if (units[at] == old_char) {
            units[at] = new_char;
        }
    }
    return kt_string_from_char_array(chars, 0, length);
}

/* Render any value as bytes. `*storage` receives the heap object that owns the bytes (NULL when
   they are in static storage); a caller that allocates before it has finished with the bytes
   must keep it in a local, so the collector sees a root. */
const char *kt_render(KRef value, kt_int *byte_length, KRef *storage) {
    *storage = NULL;
    if (value == NULL) {
        *byte_length = 4;
        return "null";
    }
    const KType *type = value->header.type;
    if (type == &kt_type_string) {
        *storage = value->as.string.storage;
        *byte_length = value->as.string.byte_length;
        return value->as.string.bytes;
    }
    if (type == &kt_type_boolean) {
        if (value->as.boolean_value) {
            *byte_length = 4;
            return "true";
        }
        *byte_length = 5;
        return "false";
    }
    if (type == &kt_type_unit) {
        *byte_length = 11;
        return "kotlin.Unit";
    }
    if (type == &kt_type_char) {
        KByteArray *buffer = kt_bytes_new(4);
        *byte_length = kt_render_char(value->as.char_value, kt_bytes_of(buffer));
        *storage = (KRef)buffer;
        return kt_bytes_of(buffer);
    }
    if (type == &kt_type_double || type == &kt_type_float) {
        KByteArray *buffer = kt_bytes_new(32);
        *byte_length = type == &kt_type_double
                           ? kt_render_double(value->as.double_value, kt_bytes_of(buffer))
                           : kt_render_float(value->as.float_value, kt_bytes_of(buffer));
        *storage = (KRef)buffer;
        return kt_bytes_of(buffer);
    }
    /* The four unsigned types share their storage with the signed one of the same width, so only
       the descriptor says how to read the bits — and reading them the other way is exactly the
       `4294967295u` printing `-1` this separation exists to prevent. */
    if (type == &kt_type_ubyte || type == &kt_type_ushort || type == &kt_type_uint
        || type == &kt_type_ulong) {
        uint64_t unsigned_value = type == &kt_type_ubyte    ? (uint8_t)value->as.byte_value
                                  : type == &kt_type_ushort ? (uint16_t)value->as.short_value
                                  : type == &kt_type_uint   ? (uint32_t)value->as.int_value
                                                            : (uint64_t)value->as.long_value;
        KByteArray *buffer = kt_bytes_new(24);
        *byte_length = kt_render_ulong(unsigned_value, kt_bytes_of(buffer));
        *storage = (KRef)buffer;
        return kt_bytes_of(buffer);
    }
    kt_long number;
    if (type == &kt_type_byte) {
        number = value->as.byte_value;
    } else if (type == &kt_type_short) {
        number = value->as.short_value;
    } else if (type == &kt_type_int) {
        number = value->as.int_value;
    } else if (type == &kt_type_long) {
        number = value->as.long_value;
    } else {
        /* A class instance: its own toString, through the vtable, so `println(obj)` and `"$obj"`
           reach a user override. The result is a string; its text is what gets rendered, and the
           text's storage is what the caller must keep alive. */
        KRef text = kt_object_to_string(value);
        if (text == NULL || text->header.type != &kt_type_string) {
            *byte_length = 4;
            return "null";
        }
        *storage = text->as.string.storage;
        *byte_length = text->as.string.byte_length;
        return text->as.string.bytes;
    }
    KByteArray *buffer = kt_bytes_new(24);
    *byte_length = kt_render_long(number, kt_bytes_of(buffer));
    *storage = (KRef)buffer;
    return kt_bytes_of(buffer);
}

KRef kt_to_string(KRef value) {
    if (value != NULL && value->header.type == &kt_type_string) {
        return value;
    }
    if (value != NULL && value->header.type->super != NULL && value->header.type->vtable != kt_builtin_vtable) {
        return kt_object_to_string(value);
    }
    kt_int length = 0;
    KRef storage = NULL;
    const char *bytes = kt_render(value, &length, &storage);
    return kt_string_of(storage, bytes, length);
}

/* Whether the three bytes at `bytes` are a lone surrogate as `kt_render_char` writes one: a high
   half (D800–DBFF) is `ED A0..AF xx` and a low half (DC00–DFFF) is `ED B0..BF xx`. `ED` is a lead
   byte, so three bytes that begin with it are one whole encoding and never the tail of another. */
static kt_boolean kt_is_surrogate_half(const char *bytes, kt_boolean high) {
    unsigned char second = (unsigned char)bytes[1];
    return (unsigned char)bytes[0] == 0xEDu && (high ? second >= 0xA0u && second <= 0xAFu
                                                     : second >= 0xB0u && second <= 0xBFu);
}

KRef kt_string_plus(KRef a, KRef b) {
    kt_int left_length = 0;
    kt_int right_length = 0;
    /* Both storages stay in locals across the allocation below: they are its roots. */
    KRef left_storage = NULL;
    KRef right_storage = NULL;
    /* Rendering an object of the program's runs its own `toString`, which may throw. That comes
       back with the exception pending and a `null` rendered in the text's place, and Kotlin has
       gone no further by then: the right operand's `toString` never runs, and there is no text. So
       the concatenation stops at the first exception, before the other operand and before the
       allocation, and the NULL it answers is never read; the caller finds the exception first. */
    const char *left = kt_render(a, &left_length, &left_storage);
    if (kt_pending_exception() != NULL) {
        return NULL;
    }
    const char *right = kt_render(b, &right_length, &right_storage);
    if (kt_pending_exception() != NULL) {
        return NULL;
    }
    /* Summed in 64 bits: two lengths that each fit need not fit together, and a sum that wrapped
       would name a buffer smaller than the copies below. Text longer than any array can hold is
       memory the runtime cannot provide, and that is decided before either text is read. Joining a
       pair below only shortens the text, by two bytes, so the exact bound follows the join. */
    uint64_t most = (uint64_t)left_length + (uint64_t)right_length;
    if (most > (uint64_t)INT32_MAX + 2u) {
        kt_fail_oom();
    }
    /* A text ending in a high half followed by one beginning with a low half is a character above
       U+FFFF assembled one `Char` at a time, as `"" + high + low` and `for (c in s) t += c` build
       it. Kotlin's answer is that character, equal to the literal that spells it; the two halves
       side by side are six bytes no literal holds, and not UTF-8 on output. The pair's six bytes
       become the character's four. */
    kt_boolean pair = left_length >= 3 && right_length >= 3
                      && kt_is_surrogate_half(left + left_length - 3, 1)
                      && kt_is_surrogate_half(right, 0);
    kt_int kept_left = pair ? left_length - 3 : left_length;
    kt_int skipped_right = pair ? 3 : 0;
    uint64_t total = pair ? most - 2u : most;
    if (total > (uint64_t)INT32_MAX) {
        kt_fail_oom();
    }
    kt_int length = (kt_int)total;
    KByteArray *joined = kt_bytes_new(length);
    char *out = kt_bytes_of(joined);
    memcpy(out, left, (size_t)kept_left);
    if (pair) {
        kt_int width = 0;
        uint32_t high = kt_code_point_at(left, kept_left, &width);
        uint32_t low = kt_code_point_at(right, 0, &width);
        uint32_t code = 0x10000u + ((high - 0xD800u) << 10) + (low - 0xDC00u);
        out[kept_left] = (char)(0xF0u | (code >> 18));
        out[kept_left + 1] = (char)(0x80u | ((code >> 12) & 0x3Fu));
        out[kept_left + 2] = (char)(0x80u | ((code >> 6) & 0x3Fu));
        out[kept_left + 3] = (char)(0x80u | (code & 0x3Fu));
    }
    memcpy(out + length - (right_length - skipped_right), right + skipped_right,
           (size_t)(right_length - skipped_right));
    return kt_string_of((KRef)joined, out, length);
}

/* ---- string builders ------------------------------------------------------------------------

   `kotlin.text.StringBuilder` is a growable UTF-8 buffer, laid out like the growable list above and
   for the same reasons: one reference field the collector traces, a written length beside it, and
   doubling so that repeated `append` stays linear. The capacity is the storage array's length; the
   text is its first `byte_length` bytes.

   `toString` COPIES rather than sharing the storage the way `substring` does. A string is a value
   and a builder is not: hand out a view and the next `append` rewrites text a program already
   holds. */

static const uint32_t kt_string_builder_offsets[] = {offsetof(KStringBuilder, storage)};

static KRef kt_string_builder_to_string(KRef self);

/* `equals` and `hashCode` are IDENTITY, which is what Kotlin answers here: `StringBuilder` does not
   override either, so two builders holding the same text are different objects and stay that way.
   Only `toString` is its own. */
static const kt_fn kt_string_builder_vtable[] = {
    (kt_fn)kt_any_equals, (kt_fn)kt_any_hash_code, (kt_fn)kt_string_builder_to_string};

const KType kt_type_string_builder = {KT_NAMED("kotlin.text.", "StringBuilder"),
                                      .instance_size = sizeof(KStringBuilder),
                                      .reference_count = 1,
                                      .reference_offsets = kt_string_builder_offsets,
                                      .super = &kt_type_any,
                                      .vtable = kt_string_builder_vtable,
                                      .vtable_length = 3,
                                      .interfaces = kt_string_builder_interfaces,
                                      .interface_count = 2};

static const char *kt_text_of(KRef self, kt_int *byte_length) {
    /* A `CharSequence` the PROGRAM implements holds no bytes to point at: its text exists only as
       answers to its own `length` and `get`. Read as a string, its fields would name arbitrary
       memory, so a caller that can meet one walks it (see `kt_string_builder_with_text`) and any
       other arriving here is a loud failure rather than a copy of whatever those fields name. */
    if (KT_WALK(self->header.type, walk_length) != NULL) {
        KT_FAIL("krusty: the bytes of a CharSequence the program implements\n");
    }
    if (self->header.type == &kt_type_string_builder) {
        const KStringBuilder *builder = (const KStringBuilder *)self;
        *byte_length = builder->byte_length;
        /* An empty builder has a zero-length array, whose body is still a valid address to name. */
        return kt_bytes_of((KByteArray *)builder->storage);
    }
    *byte_length = self->as.string.byte_length;
    return self->as.string.bytes;
}

/* `StringBuilder(capacity)`. A capacity is a hint to a builder that grows anyway, but a NEGATIVE
   one is not read as zero. Kotlin's common declaration specifies no exception, and the platforms
   differ, so this runtime throws the type Kotlin/Native does, being a native target: its
   constructor allocates the builder's storage as `CharArray(capacity)`, and a negative array size
   there throws `IllegalArgumentException`. The message is the JVM's, the capacity (Kotlin/JVM
   throws Java's `NegativeArraySizeException("-1")`; Kotlin/Native's has none). The exception is
   raised before the builder is allocated, and the NULL returned is never read: the call site tests
   for the exception first. */
KRef kt_string_builder_with_capacity(kt_int capacity) {
    if (capacity < 0) {
        KRef size = kt_to_string(kt_box_int(capacity));
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception, size));
        return NULL;
    }
    KStringBuilder *builder =
        (KStringBuilder *)kt_gc_allocate(&kt_type_string_builder, sizeof(KStringBuilder));
    builder->byte_length = 0;
    builder->units_plus_one = 0;
    builder->cursor = 0;
    /* Stored before the array is allocated, so a collection triggered by that allocation never
       traces an uninitialized field. */
    builder->storage = NULL;
    builder->storage = (KRef)kt_bytes_new(capacity);
    return (KRef)builder;
}

KRef kt_string_builder_new(void) { return kt_string_builder_with_capacity(0); }

static void kt_string_builder_append_bytes(KRef self, const char *bytes, kt_int length);

/* `StringBuilder(text)`: a builder that starts out holding it. A COPY, for the reason `toString`
   copies -- the text is a value and the builder is about to be written through.

   A `CharSequence` the PROGRAM implements is read the way Kotlin's own builder reads one, unit by
   unit through its `length` and `get`, since it has no bytes to copy. Its `toString` is not the
   text: nothing obliges a class to render itself as its characters.

   Those two are the program's own members and may throw. A throw comes back with the exception
   pending and a placeholder unit or length, so the construction stops at the first one and makes
   no builder, as Kotlin's constructor does: a placeholder length read on would size the builder
   from it -- a negative one raising a second exception over the first -- and a placeholder unit
   would be appended and the next `get` asked. The NULL is never read; the caller finds the
   exception first. */
KRef kt_string_builder_with_text(KRef text) {
    if (KT_WALK(text->header.type, walk_length) != NULL) {
        kt_int units = KT_WALK(text->header.type, walk_length)(text);
        if (kt_pending_exception() != NULL) {
            return NULL;
        }
        /* `text` stays live in this parameter, and the builder in this local, across every
           allocation the appends make. */
        KRef builder = kt_string_builder_with_capacity(units);
        for (kt_int index = 0; index < units; index++) {
            char encoded[3];
            kt_char unit = KT_WALK(text->header.type, walk_char_at)(text, index);
            if (kt_pending_exception() != NULL) {
                return NULL;
            }
            kt_int width = kt_render_char(unit, encoded);
            kt_string_builder_append_bytes(builder, encoded, width);
        }
        return builder;
    }
    kt_int length = 0;
    (void)kt_text_of(text, &length);
    /* `text` stays live in this parameter across the allocation. */
    KRef builder = kt_string_builder_with_capacity(length);
    const char *bytes = kt_text_of(text, &length);
    memcpy(kt_bytes_of((KByteArray *)((KStringBuilder *)builder)->storage), bytes, (size_t)length);
    ((KStringBuilder *)builder)->byte_length = length;
    return builder;
}

/* Grow to hold `additional` more bytes, doubling so repeated `append` stays linear overall. */
static void kt_string_builder_reserve(KRef self, kt_int additional) {
    KStringBuilder *builder = (KStringBuilder *)self;
    kt_int capacity = kt_length_of(builder->storage);
    /* A text longer than an `Int` counts is out of memory, as it is for Kotlin's own builder. Asked
       before the sum is formed: a sum that overflowed would come out negative, pass as "fits", and
       send the append's copy past the end of the storage. */
    if (additional > 0x7fffffff - builder->byte_length) {
        kt_fail_oom();
    }
    kt_int needed = builder->byte_length + additional;
    if (needed <= capacity) {
        return;
    }
    kt_int grown = capacity == 0 ? 16 : capacity;
    while (grown < needed) {
        /* Doubling past the largest `Int` would overflow too; the size needed is the most there is
           to ask for then. */
        grown = grown > 0x7fffffff / 2 ? needed : grown * 2;
    }
    /* `self` is a root in the caller's frame, so the OLD array stays reachable through it until the
       new one is stored. */
    KRef replacement = kt_array_new(&kt_type_byte_array, grown);
    memcpy(kt_bytes_of((KByteArray *)replacement), kt_bytes_of((KByteArray *)builder->storage),
           (size_t)builder->byte_length);
    builder->storage = replacement;
}

/* An append added `added` units to a builder whose count was known: extend it. A count that would
   reach INT32_MAX units cannot be encoded with the sentinel (see `kt_string_length`), so it is left
   unknown instead. */
static void kt_builder_units_grew(KStringBuilder *builder, kt_int added) {
    if (builder->units_plus_one == 0) {
        return;
    }
    if (added > INT32_MAX - builder->units_plus_one) {
        builder->units_plus_one = 0;
        return;
    }
    builder->units_plus_one += added;
}

/* The text was replaced or cut rather than appended to: what was known about it is stale. */
static void kt_builder_text_replaced(KStringBuilder *builder) {
    builder->units_plus_one = 0;
    builder->cursor = 0;
}

/* `sb.setLength(n)`, by UTF-16 UNIT as Kotlin counts. Shorter truncates; longer pads with NUL, as
   Java's own does. A length between the halves of a surrogate pair keeps the HIGH half, as
   Kotlin's builder does: the text is cut to the character's start and the lone half written in its
   three-byte form, shorter than the four bytes it replaces. A NUL is one byte. */
void kt_string_builder_set_length(KRef self, kt_int length) {
    if (length < 0) {
        kt_index_out_of_bounds(length, kt_string_length(self));
        return;
    }
    kt_int units = kt_string_length(self);
    if (length <= units) {
        kt_boolean split = 0;
        kt_int at = kt_string_offset(self, length, &split);
        KStringBuilder *builder = (KStringBuilder *)self;
        char *bytes = kt_bytes_of((KByteArray *)builder->storage);
        if (split) {
            kt_int width = 0;
            uint32_t rest = kt_code_point_at(bytes, at, &width) - 0x10000u;
            at += kt_render_char((kt_char)(0xD800u + (rest >> 10)), bytes + at);
        }
        builder->byte_length = at;
        kt_builder_text_replaced(builder);
        return;
    }
    kt_int padding = length - units;
    kt_string_builder_reserve(self, padding);
    KStringBuilder *builder = (KStringBuilder *)self;
    memset(kt_bytes_of((KByteArray *)builder->storage) + builder->byte_length, 0,
           (size_t)padding);
    builder->byte_length += padding;
    kt_builder_text_replaced(builder);
}

/* `sb[index] = value`: the UTF-16 unit at `index` replaced. An index outside `0 until length`
   raises with the builder unchanged. The tail is cut and put back as `deleteAt` does, so a unit
   written over half of a pair leaves the other half as the lone unit it becomes. */
void kt_string_builder_set(KRef self, kt_int index, kt_char value) {
    kt_int units = kt_string_length(self);
    if (index < 0 || index >= units) {
        kt_index_out_of_bounds(index, units);
        return;
    }
    KRef tail = kt_string_substring_from(self, index + 1);
    kt_string_builder_set_length(self, index);
    char encoded[3];
    kt_int width = kt_render_char(value, encoded);
    kt_string_builder_reserve(self, width);
    kt_string_builder_append_bytes(self, encoded, width);
    (void)kt_string_builder_append(self, tail);
}

/* Whether `bytes` is the three-byte encoding of a surrogate code unit, and which half: `ED A0..AF`
   starts a HIGH (leading) one, `ED B0..BF` a LOW (trailing) one. */
static kt_boolean kt_is_encoded_surrogate(const char *bytes, unsigned char second_high_bits) {
    return (unsigned char)bytes[0] == 0xEDu && ((unsigned char)bytes[1] & 0xF0u) == second_high_bits;
}

/* The four-byte encoding of the character whose HIGH half is encoded at `high` and whose LOW half is
   encoded at `low`, each in its three bytes. Each half's low ten bits are its share of the code
   point above U+FFFF. */
static void kt_encode_surrogate_pair(const char *high, const char *low, char *out) {
    uint32_t high_bits = ((uint32_t)(unsigned char)high[1] & 0x0Fu) << 6 |
                         ((uint32_t)(unsigned char)high[2] & 0x3Fu);
    uint32_t low_bits = ((uint32_t)(unsigned char)low[1] & 0x0Fu) << 6 |
                        ((uint32_t)(unsigned char)low[2] & 0x3Fu);
    uint32_t code_point = 0x10000u + (high_bits << 10 | low_bits);
    out[0] = (char)(0xF0u | (code_point >> 18));
    out[1] = (char)(0x80u | ((code_point >> 12) & 0x3Fu));
    out[2] = (char)(0x80u | ((code_point >> 6) & 0x3Fu));
    out[3] = (char)(0x80u | (code_point & 0x3Fu));
}

/* `sb.reverse()`, by CHARACTER like Java's: the whole byte run is reversed and each multi-byte
   encoding is then turned back, so a surrogate pair stays together. Answers the builder itself. */
KRef kt_string_builder_reverse(KRef self) {
    KStringBuilder *builder = (KStringBuilder *)self;
    char *bytes = kt_bytes_of((KByteArray *)builder->storage);
    kt_int length = builder->byte_length;
    for (kt_int low = 0, high = length - 1; low < high; low++, high--) {
        char swap = bytes[low];
        bytes[low] = bytes[high];
        bytes[high] = swap;
    }
    for (kt_int at = 0; at < length;) {
        /* After the reversal an encoding's continuation bytes (10xxxxxx) precede its lead byte. */
        kt_int end = at;
        while (end < length && ((unsigned char)bytes[end] & 0xC0u) == 0x80u) {
            end++;
        }
        kt_int stop = end < length ? end + 1 : end;
        for (kt_int low = at, high = stop - 1; low < high; low++, high--) {
            char swap = bytes[low];
            bytes[low] = bytes[high];
            bytes[high] = swap;
        }
        at = stop;
    }
    /* Reversing can bring a lone low half and a lone high half together as a high half then a low
       one, which is one character: join them as an append does, so equality and a later reversal
       see the pair. */
    kt_int written = 0;
    for (kt_int read = 0; read < length;) {
        if (read + 6 <= length && kt_is_encoded_surrogate(bytes + read, 0xA0u) &&
            kt_is_encoded_surrogate(bytes + read + 3, 0xB0u)) {
            kt_encode_surrogate_pair(bytes + read, bytes + read + 3, bytes + written);
            written += 4;
            read += 6;
        } else {
            bytes[written++] = bytes[read++];
        }
    }
    builder->byte_length = written;
    kt_builder_text_replaced(builder);
    return self;
}

/* Append UTF-8 bytes, JOINING a surrogate pair that meets at the tail. A character a program
   assembles unit by unit (`for (c in s) sb.append(c)`) arrives as a high half, then a low one, each
   in its own three bytes; stored side by side they would be CESU-8, which no literal of the
   character equals. So a low half right after a stored high half becomes one four-byte character
   with it, and nothing else is rewritten. */
static void kt_string_builder_append_bytes(KRef self, const char *bytes, kt_int length) {
    kt_string_builder_reserve(self, length);
    KStringBuilder *builder = (KStringBuilder *)self;
    char *storage = kt_bytes_of((KByteArray *)builder->storage);
    kt_int at = builder->byte_length;
    kt_int appended_units = 0;
    for (kt_int index = 0; index < length; index++) {
        unsigned char byte = (unsigned char)bytes[index];
        if ((byte & 0xC0u) != 0x80u) {
            appended_units += byte >= 0xF0u ? 2 : 1;
        }
    }
    if (length >= 3 && at >= 3 && kt_is_encoded_surrogate(bytes, 0xB0u) &&
        kt_is_encoded_surrogate(storage + at - 3, 0xA0u)) {
        /* The joined pair rewrites the tail the cursor may stand after. */
        builder->cursor = 0;
        at -= 3;
        kt_encode_surrogate_pair(storage + at, bytes, storage + at);
        at += 4;
        bytes += 3;
        length -= 3;
    }
    memcpy(storage + at, bytes, (size_t)length);
    builder->byte_length = at + length;
    kt_builder_units_grew(builder, appended_units);
}

/* A boxed number or character appended to a builder: its text is rendered into a buffer on the stack
   and copied in, with no string or scratch array in between. Answers false for any other value,
   which `kt_string_builder_append` renders through its own `toString`. The renderings are the ones
   `kt_render` makes, so the text is what the generic path would have appended. */
static bool kt_string_builder_append_scalar(KRef self, KRef value) {
    if (value == NULL) {
        return false;
    }
    const KType *type = value->header.type;
    char buffer[24];
    kt_int length;
    if (type == &kt_type_int) {
        length = kt_render_long(value->as.int_value, buffer);
    } else if (type == &kt_type_long) {
        length = kt_render_long(value->as.long_value, buffer);
    } else if (type == &kt_type_char) {
        length = kt_render_char(value->as.char_value, buffer);
    } else {
        return false;
    }
    kt_string_builder_reserve(self, length);
    kt_string_builder_append_bytes(self, buffer, length);
    return true;
}

KRef kt_string_builder_append(KRef self, KRef value) {
    /* The rendering goes through `kt_to_string` rather than `kt_render`, because a value whose type
       overrides `toString` must answer with ITS text and only the vtable knows that. It allocates,
       and the result is held in a local across the reserve below so the collector sees the root. */
    if (kt_string_builder_append_scalar(self, value)) {
        return self;
    }
    KRef text = kt_to_string(value);
    /* An override that THREW came back with the exception pending and no string: the append stops
       there, leaving the builder as it was, and the caller finds the exception. */
    if (kt_pending_exception() != NULL) {
        return self;
    }
    kt_int length = 0;
    const char *bytes = kt_text_of(text, &length);
    kt_string_builder_reserve(self, length);
    /* `bytes` is re-read after the reserve: it may point into storage the reserve replaced, when a
       builder is appended to itself. */
    bytes = kt_text_of(text, &length);
    kt_string_builder_append_bytes(self, bytes, length);
    return self;
}

/* `appendLine(value)` — the value then a newline, which is what Kotlin's own appends on every
   target: `StringBuilder.appendLine` is specified as `\n` and not as the platform separator. */
KRef kt_string_builder_append_line(KRef self, KRef value) {
    self = kt_string_builder_append(self, value);
    /* The append stopped on an exception the value's `toString` threw, leaving the builder as it
       was; the newline stops there too, or the builder the caller catches it around has changed. */
    if (kt_pending_exception() != NULL) {
        return self;
    }
    kt_string_builder_reserve(self, 1);
    KStringBuilder *builder = (KStringBuilder *)self;
    kt_bytes_of((KByteArray *)builder->storage)[builder->byte_length] = '\n';
    builder->byte_length += 1;
    kt_builder_units_grew(builder, 1);
    return self;
}

/* `append(chars)`: the characters a `CharArray` holds, not its object `toString`. */
KRef kt_string_builder_append_chars(KRef self, KRef chars) {
    KRef text = kt_string_from_char_array(chars, 0, kt_length_of(chars));
    return kt_string_builder_append(self, text);
}

/* `appendLine(chars)`: the characters a `CharArray` holds, then a newline. */
KRef kt_string_builder_append_line_chars(KRef self, KRef chars) {
    KRef text = kt_string_from_char_array(chars, 0, kt_length_of(chars));
    return kt_string_builder_append_line(self, text);
}

/* `appendLine()` with nothing to append: the newline alone, NOT the text `"null"` that
   `appendLine(null)` would add. */
KRef kt_string_builder_append_new_line(KRef self) {
    kt_string_builder_reserve(self, 1);
    KStringBuilder *builder = (KStringBuilder *)self;
    kt_bytes_of((KByteArray *)builder->storage)[builder->byte_length] = '\n';
    builder->byte_length += 1;
    kt_builder_units_grew(builder, 1);
    return self;
}

static KRef kt_string_builder_to_string(KRef self) {
    const KStringBuilder *builder = (const KStringBuilder *)self;
    kt_int length = builder->byte_length;
    /* `self` stays a root in the caller's frame across this allocation. */
    KByteArray *copied = kt_bytes_new(length);
    memcpy(kt_bytes_of(copied), kt_bytes_of((KByteArray *)builder->storage), (size_t)length);
    return kt_string_of((KRef)copied, kt_bytes_of(copied), length);
}

kt_boolean kt_is_string_builder(KRef value) {
    return value != NULL && value->header.type == &kt_type_string_builder;
}

/* ---- boxing -------------------------------------------------------------------------------- */

/* Boxing a SMALL value hands out the same object every time, which a program can see:
   `boxBoolean(true) === boxBoolean(true)`. The cached range is the one the JVM specifies and
   Kotlin/Native also caches — every `Byte`, `Short`/`Int`/`Long` in -128..127, `Char` in 0..127,
   and both `Boolean`s; outside it a box is fresh. The cache is static storage, which outlives every
   collection and which the collector ignores for free, since a candidate address in no heap chunk
   is dropped. Every entry is filled once, by `kt_box_caches_fill` when the runtime starts and
   before a second thread exists, so a box is only ever read afterwards and two threads never write
   one. */
#define KT_BOX(suffix, type_descriptor, field, carrier, low, high)                                 \
    static KObject kt_cache_##suffix[(high) - (low) + 1];                                          \
    static void kt_cache_fill_##suffix(void) {                                                     \
        for (kt_long slot = (low); slot <= (high); slot++) {                                       \
            KObject *cached = &kt_cache_##suffix[(int)(slot - (low))];                             \
            cached->header.type = &type_descriptor;                                                \
            cached->as.field = (carrier)slot;                                                      \
        }                                                                                          \
    }                                                                                              \
    KRef kt_box_##suffix(carrier value) {                                                          \
        /* The WHOLE value picks the slot, never its low word: `Long.MIN_VALUE` truncated to an    \
           `int` is zero, which put it in zero's slot and handed it back as zero from then on. */  \
        kt_long slot = (kt_long)value;                                                             \
        if (slot >= (low) && slot <= (high)) {                                                     \
            return &kt_cache_##suffix[(int)(slot - (low))];                                        \
        }                                                                                          \
        KRef object = kt_new(&type_descriptor);                                                    \
        object->as.field = value;                                                                  \
        return object;                                                                             \
    }

KT_BOX(byte, kt_type_byte, byte_value, kt_byte, -128, 127)
KT_BOX(short, kt_type_short, short_value, kt_short, -128, 127)
KT_BOX(int, kt_type_int, int_value, kt_int, -128, 127)
KT_BOX(long, kt_type_long, long_value, kt_long, -128, 127)
KT_BOX(char, kt_type_char, char_value, kt_char, 0, 127)
KT_BOX(boolean, kt_type_boolean, boolean_value, kt_boolean, 0, 1)

#undef KT_BOX

/* Fill every small-value box before the program's first Kotlin code runs. */
void kt_box_caches_fill(void) {
    kt_cache_fill_byte();
    kt_cache_fill_short();
    kt_cache_fill_int();
    kt_cache_fill_long();
    kt_cache_fill_char();
    kt_cache_fill_boolean();
}


/* No small-value cache for these two: `(int)value` would round, so `0.5` and `0.0` would share a
   cache slot and a boxed `0.5` would come back `0.0`. */
KRef kt_box_float(kt_float value) {
    KRef object = kt_new(&kt_type_float);
    object->as.float_value = value;
    return object;
}

KRef kt_box_double(kt_double value) {
    KRef object = kt_new(&kt_type_double);
    object->as.double_value = value;
    return object;
}

/* Unboxing a `null` is Kotlin's `NullPointerException` — the one `!!` raises, so with no message.
   `kt_throw` records it and COMES BACK, so the raise is followed by a return of its own: falling
   through would read the field of the very null just rejected, and crash before the caller could
   find the exception. The zero returned is never read: the caller checks the pending slot first.

   A box of another type is a `ClassCastException`, which kotlinc-native raises at the unboxing too:
   an unchecked cast like `list as List<Int>` leaves a String where the site expects an Int, and
   reading its payload would answer garbage. Both failures leave through one cold function, so the
   hot path is one compare and a tail call it does not take, with no frame. */
#define KT_UNBOX(suffix, descriptor, field, ctype)                                                 \
    __attribute__((noinline, cold)) static ctype kt_unbox_##suffix##_fails(KRef value) {           \
        if (value == NULL) {                                                                       \
            kt_throw(kt_throwable_new(&kt_type_null_pointer_exception, NULL));                     \
        } else {                                                                                   \
            kt_fail_cast(value, &descriptor);                                                      \
        }                                                                                          \
        return 0;                                                                                  \
    }                                                                                              \
    ctype kt_unbox_##suffix(KRef value) {                                                          \
        if (__builtin_expect(value == NULL || value->header.type != &descriptor, 0)) {             \
            return kt_unbox_##suffix##_fails(value);                                               \
        }                                                                                          \
        return value->as.field;                                                                    \
    }

KT_UNBOX(byte, kt_type_byte, byte_value, kt_byte)
KT_UNBOX(short, kt_type_short, short_value, kt_short)
KT_UNBOX(int, kt_type_int, int_value, kt_int)
KT_UNBOX(long, kt_type_long, long_value, kt_long)
KT_UNBOX(char, kt_type_char, char_value, kt_char)
KT_UNBOX(boolean, kt_type_boolean, boolean_value, kt_boolean)
KT_UNBOX(float, kt_type_float, float_value, kt_float)
KT_UNBOX(double, kt_type_double, double_value, kt_double)

#undef KT_UNBOX

/* What is in a `Number` box, read through its descriptor. A floating-point source is kept as one
   rather than folded into the integer, because `Double.toLong()` saturates where a cast would not
   and `(long)NaN` is not a value C defines at all. */
typedef struct KNumber {
    kt_boolean is_real;
    kt_long integer;
    kt_double real;
} KNumber;

/* Reads the box into `*number` and answers whether there was one. A `null` raises Kotlin's
   `NullPointerException` and answers false with `*number` untouched: `kt_throw` comes back, and the
   caller returns at once rather than converting anything, so no placeholder is ever computed into
   an answer. */
static kt_boolean kt_number_of(KRef value, KNumber *number) {
    if (value == NULL) {
        kt_throw(kt_throwable_new(&kt_type_null_pointer_exception, NULL));
        return false;
    }
    const KType *type = value->header.type;
    number->is_real = 0;
    number->integer = 0;
    number->real = 0.0;
    if (type == &kt_type_byte) {
        number->integer = value->as.byte_value;
    } else if (type == &kt_type_short) {
        number->integer = value->as.short_value;
    } else if (type == &kt_type_int) {
        number->integer = value->as.int_value;
    } else if (type == &kt_type_long) {
        number->integer = value->as.long_value;
    } else if (type == &kt_type_float) {
        number->is_real = 1;
        number->real = value->as.float_value;
    } else if (type == &kt_type_double) {
        number->is_real = 1;
        number->real = value->as.double_value;
    } else {
        KT_FAIL("krusty: a kotlin.Number member on a value that is not a number\n");
    }
    return true;
}

/* Kotlin's floating-point to integer conversion: `NaN` is zero and everything outside the target's
   range clamps to its nearest end. C would make both of those undefined, so neither is a cast. */
static kt_long kt_saturate_long(kt_double value) {
    if (value != value) {
        return 0;
    }
    if (value >= 9223372036854775808.0) {
        return (kt_long)0x7fffffffffffffffLL;
    }
    if (value <= -9223372036854775808.0) {
        return (kt_long)(-0x7fffffffffffffffLL - 1);
    }
    return (kt_long)value;
}

static kt_int kt_saturate_int(kt_double value) {
    if (value != value) {
        return 0;
    }
    if (value >= 2147483648.0) {
        return (kt_int)0x7fffffff;
    }
    if (value <= -2147483648.0) {
        return (kt_int)(-0x7fffffff - 1);
    }
    return (kt_int)value;
}

/* Each conversion returns the moment the box turns out to be `null`, with the exception pending;
   the zero it returns then is the function's obligation to return something, not an answer, and
   the caller finds the exception before it reads one. */
kt_long kt_number_to_long(KRef value) {
    KNumber number;
    if (!kt_number_of(value, &number)) {
        return 0;
    }
    return number.is_real ? kt_saturate_long(number.real) : number.integer;
}

kt_int kt_number_to_int(KRef value) {
    KNumber number;
    if (!kt_number_of(value, &number)) {
        return 0;
    }
    return number.is_real ? kt_saturate_int(number.real) : (kt_int)number.integer;
}

/* `Double.toShort()` is `toInt().toShort()` in Kotlin, and a wider integer simply truncates —
   the same answer either way, which is why both narrow what `toInt` would answer. They read the
   box themselves rather than calling `kt_number_to_int`, so that a `null` stops them before any
   narrowing. */
kt_short kt_number_to_short(KRef value) {
    KNumber number;
    if (!kt_number_of(value, &number)) {
        return 0;
    }
    return (kt_short)(number.is_real ? kt_saturate_int(number.real) : (kt_int)number.integer);
}

kt_byte kt_number_to_byte(KRef value) {
    KNumber number;
    if (!kt_number_of(value, &number)) {
        return 0;
    }
    return (kt_byte)(number.is_real ? kt_saturate_int(number.real) : (kt_int)number.integer);
}

kt_float kt_number_to_float(KRef value) {
    KNumber number;
    if (!kt_number_of(value, &number)) {
        return 0.0f;
    }
    return number.is_real ? (kt_float)number.real : (kt_float)number.integer;
}

kt_double kt_number_to_double(KRef value) {
    KNumber number;
    if (!kt_number_of(value, &number)) {
        return 0.0;
    }
    return number.is_real ? number.real : (kt_double)number.integer;
}

kt_char kt_number_to_char(KRef value) {
    KNumber number;
    if (!kt_number_of(value, &number)) {
        return 0;
    }
    return (kt_char)(number.is_real ? kt_saturate_int(number.real) : (kt_int)number.integer);
}

/* ---- class literals -------------------------------------------------------------------------- */

/* The descriptor is STATIC storage, not a heap object: the collector resolves a candidate address
   to its chunk and drops one that belongs to none, so this field is neither traced nor needs to be
   — which is why the type below declares no references. */
typedef struct KClass {
    KObjectHeader header;
    const KType *described;
} KClass;

static kt_boolean kt_class_equals(KRef self, KRef other);
static kt_int kt_class_hash_code(KRef self);
static KRef kt_class_to_string(KRef self);

static const kt_fn kt_class_vtable[] = {(kt_fn)kt_class_equals, (kt_fn)kt_class_hash_code,
                                        (kt_fn)kt_class_to_string};

static const KType *const kt_kclass_interfaces[] = {
    &kt_type_kclassifier, &kt_type_kannotated_element, &kt_type_kdeclaration_container};

const KType kt_type_kclass = {KT_NAMED("kotlin.reflect.", "KClass"),
                              .instance_size = sizeof(KClass),
                              .super = &kt_type_any,
                              .vtable = kt_class_vtable,
                              .vtable_length = 3,
                              .interfaces = kt_kclass_interfaces,
                              .interface_count = sizeof(kt_kclass_interfaces) / sizeof(KType *)};

KRef kt_class_literal(const KType *type) {
    KClass *literal = (KClass *)kt_gc_allocate(&kt_type_kclass, sizeof(KClass));
    literal->described = type;
    return (KRef)literal;
}

const KType *kt_class_type(KRef literal) { return ((const KClass *)literal)->described; }

/* ---- associated objects ---------------------------------------------------------------------- */

/* One row per class annotated with an `@AssociatedObjectKey` annotation naming an `object`: the
   annotated class, the annotation class, and the function answering the object. The compiler
   writes rows into the `kt_associated` section of every object file and the link lays them end to
   end between these two symbols, so a lookup is a scan over exactly the rows the program declares
   and a program with none scans nothing: the runtime declares one row of its own that no class
   can match, so the section always exists and every linker defines both bounds, and the bounds
   are hidden so every target reaches them directly, never through a GOT entry. A row names
   descriptors by address, never by name. */
typedef struct KAssociatedObject {
    const KType *owner;
    const KType *key;
    KRef (*object)(void);
} KAssociatedObject;

/* The section's one row the runtime owns: no descriptor is null, so no lookup matches it. */
__attribute__((used, section("kt_associated"))) static const KAssociatedObject kt_associated_anchor = {
    NULL, NULL, NULL};

extern const KAssociatedObject __start_kt_associated[] __attribute__((visibility("hidden")));
extern const KAssociatedObject __stop_kt_associated[] __attribute__((visibility("hidden")));

KRef kt_find_associated_object(KRef klass, KRef key) {
    const KType *owner = ((const KClass *)klass)->described;
    const KType *wanted = ((const KClass *)key)->described;
    for (const KAssociatedObject *row = __start_kt_associated; row != __stop_kt_associated;
         row++) {
        if (row->owner == owner && row->key == wanted) {
            return row->object();
        }
    }
    return NULL;
}

KRef kt_class_of(KRef value) {
    if (value == NULL) {
        kt_null_receiver();
        return NULL;
    }
    return kt_class_literal(value->header.type);
}

/* Equality is the TYPE, not the object. Kotlin's `KClass` is equal by the class it stands for —
   `x::class == String::class` is the question programs actually ask — and answering it this way is
   what lets a literal be an ordinary allocation instead of a canonical instance the runtime would
   have to keep a table of. */
static kt_boolean kt_class_equals(KRef self, KRef other) {
    if (other == NULL || other->header.type != &kt_type_kclass) {
        return 0;
    }
    return ((const KClass *)self)->described == ((const KClass *)other)->described;
}

static kt_int kt_class_hash_code(KRef self) {
    /* The descriptor's address, which is stable: it is static storage and the collector never
       moves anything. Folded to 32 bits the way the object hash already is. */
    uintptr_t address = (uintptr_t)((const KClass *)self)->described;
    return (kt_int)(uint32_t)((address >> 4) ^ (address >> 36));
}

/* `class kotlin.String`, which is what Kotlin's own `KClass.toString` prints. */
static KRef kt_class_to_string(KRef self) {
    const KType *described = ((const KClass *)self)->described;
    KRef prefix = kt_string_utf8("class ", 6);
    KRef name = kt_string_utf8(described->name, (kt_int)described->name_length);
    return kt_string_plus(prefix, name);
}

/* A descriptor that cannot answer what it was asked is a fault in whatever emitted it, not a state
   the program can reach; the runtime ends the program and says which descriptor it was, since
   nothing else in the message would find it. */
static void kt_fail_on_descriptor(const char *before, size_t before_length, const KType *type,
                                  const char *after, size_t after_length) {
    kt_sys_write(2, before, before_length);
    kt_sys_write(2, type->name, type->name_length);
    kt_sys_fail(after, after_length);
}

#define KT_FAIL_ON_DESCRIPTOR(before, type, after)                                                 \
    kt_fail_on_descriptor(before, sizeof(before) - 1, type, after, sizeof(after) - 1)

/* The descriptor a class literal stands for, once it has been checked to publish names consistent
   with its kind: a member class names both, a local class its simple name, and an anonymous object
   neither. Anything else is a descriptor no answer can be read from. */
static const KType *kt_class_described(KRef self) {
    const KType *described = ((const KClass *)self)->described;
    kt_boolean consistent = 0;
    switch (described->class_names) {
    case KT_CLASS_NAMES_MEMBER:
        consistent = described->qualified_name != NULL && described->simple_name != NULL;
        break;
    case KT_CLASS_NAMES_LOCAL:
        consistent = described->qualified_name == NULL && described->simple_name != NULL;
        break;
    case KT_CLASS_NAMES_ANONYMOUS:
        consistent = described->qualified_name == NULL && described->simple_name == NULL;
        break;
    default:
        break;
    }
    if (!consistent) {
        KT_FAIL_ON_DESCRIPTOR("krusty: the class ", described,
                              " publishes no reflection names consistent with its kind\n");
    }
    return described;
}

/* `isInstance`: whether `value` is an instance of the class `self` stands for, the test an `is`
   makes against the class's descriptor. `null` is an instance of no class. */
kt_boolean kt_class_is_instance(KRef self, KRef value) {
    if (value == NULL) {
        return 0;
    }
    return kt_is_instance(value, kt_class_described(self));
}

/* `qualifiedName`: the name the descriptor publishes, which for a nested class is joined with
   dots (`pkg.Outer.Inner`), and `null` for a local class or an anonymous object, as in Kotlin. */
KRef kt_class_qualified_name(KRef self) {
    const KType *described = kt_class_described(self);
    if (described->qualified_name == NULL) {
        return NULL;
    }
    return kt_string_utf8(described->qualified_name, (kt_int)described->qualified_name_length);
}

/* `simpleName`: the name the class was declared with, taken whole from the descriptor. It is not
   the tail of the qualified name: a backticked name may itself hold a `$` or a `.`, and an
   anonymous object has a rendered name but no simple name at all (`null`). */
KRef kt_class_simple_name(KRef self) {
    const KType *described = kt_class_described(self);
    if (described->simple_name == NULL) {
        return NULL;
    }
    return kt_string_utf8(described->simple_name, (kt_int)described->simple_name_length);
}


/* ---- pairs --------------------------------------------------------------------------------- */

/* `a to b`. Two references and nothing else — Kotlin's `Pair` is a data class over two values, and
   every one of its members is one of the three `kotlin.Any` declares plus the two components. */
typedef struct KPair {
    KObjectHeader header;
    KRef first;
    KRef second;
} KPair;

static const uint32_t kt_pair_offsets[] = {offsetof(KPair, first), offsetof(KPair, second)};

static kt_boolean kt_pair_equals(KRef self, KRef other);
static kt_int kt_pair_hash_code(KRef self);
static KRef kt_pair_to_string(KRef self);

static const kt_fn kt_pair_vtable[] = {(kt_fn)kt_pair_equals, (kt_fn)kt_pair_hash_code,
                                       (kt_fn)kt_pair_to_string};

const KType kt_type_pair = {KT_NAMED("kotlin.", "Pair"),
                            .instance_size = sizeof(KPair),
                            .reference_count = 2,
                            .reference_offsets = kt_pair_offsets,
                            .super = &kt_type_any,
                            .vtable = kt_pair_vtable,
                            .vtable_length = 3};

KRef kt_pair_of(KRef first, KRef second) {
    /* Both components stay in these parameters across the allocation: they are its roots. */
    KPair *pair = (KPair *)kt_gc_allocate(&kt_type_pair, sizeof(KPair));
    pair->first = first;
    pair->second = second;
    return (KRef)pair;
}

KRef kt_pair_first(KRef pair) { return ((const KPair *)pair)->first; }

KRef kt_pair_second(KRef pair) { return ((const KPair *)pair)->second; }

/* Each member below asks BOTH components the same question, and a component answers through its
   own override, which may throw. A throw comes back with the exception pending and a placeholder
   answer -- a `true`, a zero, a NULL -- that no one may read, so the member returns as soon as the
   first component's call comes back pending: asking the second would run program code Kotlin never
   reaches, since the generated member propagates the first exception from where it was thrown.
   What each returns then is never read either; the caller finds the exception first. */

/* A data class's `equals`: componentwise, and only against another `Pair`. */
static kt_boolean kt_pair_equals(KRef self, KRef other) {
    if (self == other) {
        return true;
    }
    if (other == NULL || other->header.type != &kt_type_pair) {
        return false;
    }
    const KPair *a = (const KPair *)self;
    const KPair *b = (const KPair *)other;
    kt_boolean first_equal = kt_equals(a->first, b->first);
    if (kt_pending_exception() != NULL || !first_equal) {
        return false;
    }
    kt_boolean second_equal = kt_equals(a->second, b->second);
    return kt_pending_exception() == NULL && second_equal;
}

/* Kotlin's generated data-class hash: `first.hashCode() * 31 + second.hashCode()`, a null
   component contributing 0. */
static kt_int kt_pair_hash_code(KRef self) {
    const KPair *pair = (const KPair *)self;
    uint32_t first = (uint32_t)kt_hash_code(pair->first);
    if (kt_pending_exception() != NULL) {
        return 0;
    }
    uint32_t second = (uint32_t)kt_hash_code(pair->second);
    if (kt_pending_exception() != NULL) {
        return 0;
    }
    return (kt_int)(31u * first + second);
}

/* `(first, second)` — `Pair` overrides the generated `toString` with this shape. Each component is
   rendered, and checked, before any text is built from it, so a throw leaves nothing allocated
   after it. */
static KRef kt_pair_to_string(KRef self) {
    const KPair *pair = (const KPair *)self;
    KRef first = kt_to_string(pair->first);
    if (kt_pending_exception() != NULL) {
        return NULL;
    }
    /* `self`, and through it both components, stays a root in the caller's frame; each rendered
       text stays one in its local across the allocations after it. */
    KRef second = kt_to_string(pair->second);
    if (kt_pending_exception() != NULL) {
        return NULL;
    }
    KRef text = kt_string_plus(kt_string_utf8("(", 1), first);
    text = kt_string_plus(text, kt_string_utf8(", ", 2));
    text = kt_string_plus(text, second);
    return kt_string_plus(text, kt_string_utf8(")", 1));
}

/* ---- ranges ---------------------------------------------------------------------------------- */

/* `1..3` as a value. The five integral ranges and their five progressions share one struct and
   one set of methods; the descriptor is what tells them apart, and it has to, because Kotlin's
   declarations answer class identity, `is`, `equals`, `hashCode` and `toString` differently. An
   `IntRange` never equals a `LongRange` with the same bounds, and a progression is not a range. */

static kt_boolean kt_range_equals(KRef self, KRef other);
static kt_int kt_range_hash_code(KRef self);
static KRef kt_range_to_string(KRef self);

static const kt_fn kt_range_vtable[] = {(kt_fn)kt_range_equals, (kt_fn)kt_range_hash_code,
                                        (kt_fn)kt_range_to_string};

/* A range type or a range iterator: the shape fixes the instance size, and the table decides the
   three `kotlin.Any` members. A range answers all three by its bounds, as Kotlin's declarations do;
   an iterator is an ordinary object that answers by identity, as Kotlin's own iterators do. The
   fields are named rather than listed, so every field this does not mention is zero by rule and
   not by position: a positional list shifts when `KType` gains a field, and `-Wextra` rejects one
   that stops short of the last. */
#define KT_RANGE_TYPE(identifier, package, simple, shape, table)                                   \
    KT_RANGE_SUBTYPE(identifier, package, simple, shape, table, &kt_type_any)
#define KT_RANGE_SUBTYPE(identifier, package, simple, shape, table, parent)                        \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = sizeof(shape),                                      \
                              .super = parent,                                                     \
                              .vtable = table,                                                     \
                              .vtable_length = 3};

/* A range proper, as against its progression: it is a `ClosedRange` of its element kind too, and
   a floating-point one a `ClosedFloatingPointRange` as well. */
#define KT_CLOSED_RANGE_TYPE(identifier, simple, shape, table, parent, ifaces)                     \
    const KType identifier = {                                                                     \
        KT_NAMED("kotlin.ranges.", simple),                                                        \
        .instance_size = sizeof(shape),                                                            \
        .super = parent,                                                                           \
        .vtable = table,                                                                           \
        .vtable_length = 3,                                                                        \
        .interfaces = ifaces,                                                                      \
        .interface_count = (uint32_t)(sizeof(ifaces) / sizeof((ifaces)[0]))};

/* Each range subclasses its element's progression, as Kotlin's `IntRange : IntProgression` does, so
   an `is IntProgression` walk of the super chain finds it. Kotlin declares only two UNSIGNED pairs
   — `UByte.rangeTo` and `UShort.rangeTo` both answer a `UIntRange`. */
KT_RANGE_TYPE(kt_type_int_progression, "kotlin.ranges.", "IntProgression", KRange, kt_range_vtable)
KT_RANGE_TYPE(kt_type_long_progression, "kotlin.ranges.", "LongProgression", KRange,
              kt_range_vtable)
KT_RANGE_TYPE(kt_type_char_progression, "kotlin.ranges.", "CharProgression", KRange,
              kt_range_vtable)
KT_RANGE_TYPE(kt_type_uint_progression, "kotlin.ranges.", "UIntProgression", KRange,
              kt_range_vtable)
KT_RANGE_TYPE(kt_type_ulong_progression, "kotlin.ranges.", "ULongProgression", KRange,
              kt_range_vtable)
KT_CLOSED_RANGE_TYPE(kt_type_int_range, "IntRange", KRange, kt_range_vtable,
                     &kt_type_int_progression, kt_range_interfaces)
KT_CLOSED_RANGE_TYPE(kt_type_long_range, "LongRange", KRange, kt_range_vtable,
                     &kt_type_long_progression, kt_range_interfaces)
KT_CLOSED_RANGE_TYPE(kt_type_char_range, "CharRange", KRange, kt_range_vtable,
                     &kt_type_char_progression, kt_range_interfaces)
KT_CLOSED_RANGE_TYPE(kt_type_uint_range, "UIntRange", KRange, kt_range_vtable,
                     &kt_type_uint_progression, kt_range_interfaces)
KT_CLOSED_RANGE_TYPE(kt_type_ulong_range, "ULongRange", KRange, kt_range_vtable,
                     &kt_type_ulong_progression, kt_range_interfaces)

/* The five element kinds, which index the tables below: a kind's range, its progression, and the
   iterator either hands out (defined with the iterator). */
enum { KT_RANGE_INT, KT_RANGE_LONG, KT_RANGE_CHAR, KT_RANGE_UINT, KT_RANGE_ULONG, KT_RANGE_KINDS };

static const KType *const kt_range_types[KT_RANGE_KINDS] = {
    &kt_type_int_range, &kt_type_long_range, &kt_type_char_range, &kt_type_uint_range,
    &kt_type_ulong_range};
static const KType *const kt_progression_types[KT_RANGE_KINDS] = {
    &kt_type_int_progression, &kt_type_long_progression, &kt_type_char_progression,
    &kt_type_uint_progression, &kt_type_ulong_progression};

/* The element kind of a range or progression descriptor, or -1 for any other descriptor. */
static int kt_range_kind(const KType *type) {
    for (int kind = 0; kind < KT_RANGE_KINDS; kind++) {
        if (type == kt_range_types[kind] || type == kt_progression_types[kind]) {
            return kind;
        }
    }
    return -1;
}

/* Whether this descriptor is a PROGRESSION's — what `step`, `downTo` and `reversed()` answer —
   rather than a range's. The step cannot say so: `1..3 step 1` steps by one and is still an
   `IntProgression`, which renders `1..3 step 1` and does not equal `1..3`. */
static kt_boolean kt_range_is_progression(const KType *type) {
    int kind = kt_range_kind(type);
    return kind >= 0 && type == kt_progression_types[kind];
}

/* Whether a range's bounds are to be READ unsigned. A `UIntRange`'s are stored zero-extended, so a
   signed 64-bit comparison of them happens to answer correctly; a `ULongRange`'s occupy all 64
   bits, where `18446744073709551615uL` is `-1` read signed and every comparison below would be
   wrong. One flag serves both rather than resting on that coincidence for the narrower one. */
static kt_boolean kt_range_unsigned(const KType *type) {
    return kt_range_kind(type) >= KT_RANGE_UINT;
}

/* `a < b` at the width and signedness the range reads its bounds with. */
static kt_boolean kt_range_below(kt_boolean unsigned_bounds, kt_long a, kt_long b) {
    return unsigned_bounds ? (uint64_t)a < (uint64_t)b : a < b;
}

/* `a` reduced modulo `c` into `0 until c`, for `c > 0`. C's `%` answers the sign of `a`, which is
   the wrong half of the line for the difference below. */
static kt_long kt_floor_mod(kt_long a, kt_long c) {
    kt_long remainder = a % c;
    return remainder < 0 ? remainder + c : remainder;
}

/* How far `a` overshoots the last point of the walk `b` begins, stepping by `c > 0`: the distance
   between the two ends modulo the step, taken on the ring rather than on the line. */
static kt_long kt_difference_modulo(kt_long a, kt_long b, kt_long c) {
    kt_long a_mod = kt_floor_mod(a, c);
    kt_long b_mod = kt_floor_mod(b, c);
    return a_mod >= b_mod ? a_mod - b_mod : a_mod - b_mod + c;
}

/* The same two questions on the unsigned ring. `%` on a `uint64_t` already lands in `0 until c`,
   so there is no negative remainder to fold back — and folding one the signed way is exactly what
   goes wrong above 2^63, where a `ULong` bound reads as a negative `kt_long` and `%` answers the
   wrong half of the ring. Kotlin keeps unsigned overloads of `getProgressionLastElement` for this
   reason rather than reusing the signed ones. */
static uint64_t kt_difference_modulo_unsigned(uint64_t a, uint64_t b, uint64_t c) {
    uint64_t a_mod = a % c;
    uint64_t b_mod = b % c;
    return a_mod >= b_mod ? a_mod - b_mod : a_mod - b_mod + c;
}

/* The last value a progression actually reaches: the bound written, pulled back to the nearest
   point on the step. `first + ((last - first) / step) * step` wraps for the widest ranges, whose
   DISTANCE a `Long` cannot hold; working modulo the step never forms it, which is why Kotlin's own
   `getProgressionLastElement` is written this way too. */
static kt_long kt_range_last_element(kt_boolean unsigned_bounds, kt_long first, kt_long last,
                                     kt_long step) {
    if (step > 0 ? kt_range_below(unsigned_bounds, last, first)
                 : kt_range_below(unsigned_bounds, first, last)) {
        /* Empty. Kotlin keeps the bounds as written and answers `isEmpty`, rather than inventing a
           last element that the walk would then have to avoid. */
        return last;
    }
    if (step > 0) {
        if (unsigned_bounds) {
            return (kt_long)((uint64_t)last
                             - kt_difference_modulo_unsigned((uint64_t)last, (uint64_t)first,
                                                             (uint64_t)step));
        }
        return last - kt_difference_modulo(last, first, step);
    }
    if (unsigned_bounds) {
        return (kt_long)((uint64_t)last
                         + kt_difference_modulo_unsigned((uint64_t)first, (uint64_t)last,
                                                         (uint64_t)-step));
    }
    /* Descending: the same question about the walk running the other way, so the roles of the two
       bounds swap and the step is taken by magnitude. `-step` cannot overflow — a step of
       `Long.MIN_VALUE` is not reachable, since every step is either a literal magnitude or the
       negation of one. */
    return last + kt_difference_modulo(first, last, -step);
}

kt_int kt_progression_last_int(kt_int first, kt_int last, kt_int step) {
    return (kt_int)kt_range_last_element(false, first, last, step);
}

kt_long kt_progression_last_long(kt_long first, kt_long last, kt_long step) {
    return kt_range_last_element(false, first, last, step);
}

kt_int kt_progression_last_uint(kt_int first, kt_int last, kt_int step) {
    return (kt_int)kt_range_last_element(true, (uint32_t)first, (uint32_t)last, step);
}

kt_long kt_progression_last_ulong(kt_long first, kt_long last, kt_long step) {
    return kt_range_last_element(true, first, last, step);
}

static KRef kt_range_allocate(const KType *type, kt_long first, kt_long last, kt_long step) {
    KRange *range = (KRange *)kt_gc_allocate(type, sizeof(KRange));
    range->first = first;
    range->last = kt_range_last_element(kt_range_unsigned(type), first, last, step);
    range->step = step;
    return (KRef)range;
}

/* A progression: what `step`, `downTo` and `reversed()` answer, of the element kind of `like` (a
   range or a progression, which every caller has checked), even when its step is `1`. */
static KRef kt_range_new_stepped(const KType *like, kt_long first, kt_long last, kt_long step) {
    return kt_range_allocate(kt_progression_types[kt_range_kind(like)], first, last, step);
}

/* A range: what `..` and `until` answer. */
static KRef kt_range_new(const KType *type, kt_long first, kt_long last) {
    return kt_range_allocate(type, first, last, 1);
}

KRef kt_int_range(kt_int first, kt_int last) {
    return kt_range_new(&kt_type_int_range, first, last);
}

KRef kt_long_range(kt_long first, kt_long last) {
    return kt_range_new(&kt_type_long_range, first, last);
}

KRef kt_char_range(kt_char first, kt_char last) {
    return kt_range_new(&kt_type_char_range, first, last);
}

/* The unsigned pair. Both take their bounds already ZERO-EXTENDED into 64 bits, which is what the
   generator's own widening produces and what keeps a `UInt` bound from arriving sign-extended and
   comparing below zero. */
KRef kt_uint_range(kt_int first, kt_int last) {
    return kt_range_new(&kt_type_uint_range, (uint32_t)first, (uint32_t)last);
}

KRef kt_ulong_range(kt_long first, kt_long last) {
    return kt_range_new(&kt_type_ulong_range, first, last);
}

/* `IntProgression(first, last, step)` and its kin constructed directly, as a stdlib body such as
   `IntProgression.fromClosedRange` does. Kotlin's constructor refuses a zero step, and the minimum
   step too because the walk negates it; both are its `IllegalArgumentException` with its own
   message, RECORDED rather than raised, so the return after it must not build the progression. */
#define KT_PROGRESSION_MINIMUM_STEP(name) \
    ("Step must be greater than " name " to avoid overflow on negation.")

static KRef kt_progression_new(const KType *type, kt_long first, kt_long last, kt_long step,
                               kt_long minimum, const char *minimum_message,
                               kt_int minimum_length) {
    if (step == 0) {
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception,
                                  kt_string_utf8("Step must be non-zero.", 22)));
        return NULL;
    }
    if (step == minimum) {
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception,
                                  kt_string_utf8(minimum_message, minimum_length)));
        return NULL;
    }
    return kt_range_allocate(type, first, last, step);
}

#define KT_INT_MINIMUM_STEP                                                                        \
    INT32_MIN, KT_PROGRESSION_MINIMUM_STEP("Int.MIN_VALUE"),                                       \
        (kt_int)(sizeof(KT_PROGRESSION_MINIMUM_STEP("Int.MIN_VALUE")) - 1)
#define KT_LONG_MINIMUM_STEP                                                                       \
    INT64_MIN, KT_PROGRESSION_MINIMUM_STEP("Long.MIN_VALUE"),                                      \
        (kt_int)(sizeof(KT_PROGRESSION_MINIMUM_STEP("Long.MIN_VALUE")) - 1)

KRef kt_int_progression(kt_int first, kt_int last, kt_int step) {
    return kt_progression_new(&kt_type_int_progression, first, last, step, KT_INT_MINIMUM_STEP);
}

KRef kt_long_progression(kt_long first, kt_long last, kt_long step) {
    return kt_progression_new(&kt_type_long_progression, first, last, step, KT_LONG_MINIMUM_STEP);
}

KRef kt_char_progression(kt_char first, kt_char last, kt_int step) {
    return kt_progression_new(&kt_type_char_progression, first, last, step, KT_INT_MINIMUM_STEP);
}

/* Unsigned bounds arrive zero-extended, as for `kt_uint_range`; the step stays signed. */
KRef kt_uint_progression(kt_int first, kt_int last, kt_int step) {
    return kt_progression_new(&kt_type_uint_progression, (uint32_t)first, (uint32_t)last, step,
                              KT_INT_MINIMUM_STEP);
}

KRef kt_ulong_progression(kt_long first, kt_long last, kt_long step) {
    return kt_progression_new(&kt_type_ulong_progression, first, last, step,
                              KT_LONG_MINIMUM_STEP);
}

/* The half-open form. Kotlin's `until` answers the declared EMPTY range when `last` is the element
   type's minimum, rather than computing `last - 1` and wrapping round to the maximum. That empty
   range is a specific pair of bounds -- `1..0` for the integral types, and the same pair widened
   for `Char` -- so an empty range from `until` prints and hashes as that one. */
KRef kt_int_range_until(kt_int first, kt_int last) {
    if (last == INT32_MIN) {
        return kt_int_range(1, 0);
    }
    return kt_int_range(first, last - 1);
}

KRef kt_long_range_until(kt_long first, kt_long last) {
    if (last == INT64_MIN) {
        return kt_long_range(1, 0);
    }
    return kt_long_range(first, last - 1);
}

KRef kt_char_range_until(kt_char first, kt_char last) {
    if (last == 0) {
        return kt_char_range(1, 0);
    }
    return kt_char_range(first, (kt_char)(last - 1));
}

/* The unsigned half-open forms. The minimum an unsigned type wraps at is ZERO, not its signed
   minimum, so that is the bound `until` answers the empty range for. And the empty range answered
   is not the signed types' `1..0`: `UIntRange.EMPTY` is `UInt.MAX_VALUE..UInt.MIN_VALUE`, and
   `ULongRange.EMPTY` the same pair at 64 bits, which `first` and `toString` both show. */
KRef kt_uint_range_until(kt_int first, kt_int last) {
    if ((uint32_t)last == 0) {
        return kt_uint_range((kt_int)UINT32_MAX, 0);
    }
    return kt_uint_range(first, (kt_int)((uint32_t)last - 1));
}

KRef kt_ulong_range_until(kt_long first, kt_long last) {
    if ((uint64_t)last == 0) {
        return kt_ulong_range((kt_long)UINT64_MAX, 0);
    }
    return kt_ulong_range(first, (kt_long)((uint64_t)last - 1));
}

/* Empty is direction-dependent once there is a step: `10 downTo 1` runs, `1 downTo 10` does not. */
kt_boolean kt_range_empty(const KRange *range) {
    kt_boolean unsigned_bounds = kt_range_unsigned(range->header.type);
    return range->step > 0 ? kt_range_below(unsigned_bounds, range->last, range->first)
                           : kt_range_below(unsigned_bounds, range->first, range->last);
}

kt_boolean kt_range_is_empty(KRef range) { return kt_range_empty((const KRange *)range); }

kt_long kt_range_first(KRef range) { return ((const KRange *)range)->first; }

kt_long kt_range_last(KRef range) { return ((const KRange *)range)->last; }

kt_long kt_range_step_value(KRef range) { return ((const KRange *)range)->step; }

/* `value in range`, in constant time. A value is a member when it lies between the ends in the
   walk's own direction (a descending progression has `first` above `last`) and sits ON the step:
   `5 in (10 downTo 1 step 2)` is false, the walk visiting 10, 8, 6, 4, 2. `last` is already the
   last element reached, so an empty one fails the bounds test. The two are taken at the element's
   signedness, and the step test on the unsigned ring for the unsigned two, where a `ULong` above
   2^63 reads as a negative `kt_long` with a different signed residue.

   A RANGE answers with its own `contains`. A PROGRESSION has none: Kotlin's `in` is
   `Iterable.contains`, which walks with an `Int` index and throws `ArithmeticException("Index
   overflow has happened.")` on reaching index 2^31. So a member at a smaller index is found, a
   walk of at most 2^31 elements ends without one, and any other walk throws, whatever the value. */
kt_boolean kt_range_contains(KRef range, kt_long value) {
    const KRange *self = (const KRange *)range;
    kt_boolean unsigned_bounds = kt_range_unsigned(range->header.type);
    kt_boolean ascending = self->step > 0;
    uint64_t magnitude = (uint64_t)(ascending ? self->step : -self->step);
    kt_long low = ascending ? self->first : self->last;
    kt_long high = ascending ? self->last : self->first;
    kt_boolean member = !kt_range_below(unsigned_bounds, value, low)
                        && !kt_range_below(unsigned_bounds, high, value)
                        && (unsigned_bounds ? kt_difference_modulo_unsigned(
                                                  (uint64_t)value, (uint64_t)self->first, magnitude)
                                            : (uint64_t)kt_difference_modulo(
                                                  value, self->first, (kt_long)magnitude))
                               == 0;
    if (!kt_range_is_progression(range->header.type) || kt_range_empty(self)) {
        return member;
    }
    /* Distances along the walk, exact at 64 bits: both are between bounds already ordered. */
    uint64_t index = ascending ? (uint64_t)value - (uint64_t)self->first
                               : (uint64_t)self->first - (uint64_t)value;
    uint64_t steps = ((uint64_t)high - (uint64_t)low) / magnitude;
    if ((member && index / magnitude < 0x80000000u) || steps < 0x80000000u) {
        return member;
    }
    kt_throw_index_overflow();
    return false;
}

/* Two are equal when both are empty, or when first, last and step match -- and only within one
   element type: `1..3` is an `IntRange` and never equals the `LongRange` of the same bounds. A
   range's step is always 1, so comparing it costs a range nothing, and a progression's makes
   `10 downTo 1` differ from `10..1` and `1..9 step 2` from `1..9 step 4`.

   Before Kotlin 2.5, ranges override equality to accept only other ranges. Kotlin 2.5
   inherits progression equality, which compares them in both directions. */
static kt_boolean kt_range_equals(KRef self, KRef other) {
    int kind = kt_range_kind(self->header.type);
    if (other == NULL || kt_range_kind(other->header.type) != kind) {
        return false;
    }
    if (!kt_library_quirk(KT_LIBRARY_RANGES_USE_PROGRESSION_MEMBERS) &&
        self->header.type == kt_range_types[kind] && other->header.type != kt_range_types[kind]) {
        return false;
    }
    const KRange *a = (const KRange *)self;
    const KRange *b = (const KRange *)other;
    if (kt_range_empty(a) && kt_range_empty(b)) {
        return true;
    }
    return a->first == b->first && a->last == b->last && a->step == b->step;
}

/* A 64-bit bound or step folded the way `Long.hashCode` folds it: the two halves xored together.
   Only the low 32 bits of any sum of these matter, and those depend only on the low 32 bits of
   each part, so folding first and summing at 32 bits answers what Kotlin's `Long` sum and
   `toInt()` do. */
static uint32_t kt_range_fold(kt_long value) {
    return (uint32_t)((uint64_t)value ^ ((uint64_t)value >> 32));
}

/* Kotlin's own: `-1` for an empty one; `31 * first + last` for a pre-2.5 range, and
   `31 * (31 * first + last) + step` for a progression or a 2.5 range; each part folded through its type's
   `hashCode` first, which for `Long` and `ULong` is `kt_range_fold` and for the narrower types is
   the value itself. */
static kt_int kt_range_hash_code(KRef self) {
    const KRange *range = (const KRange *)self;
    if (kt_range_empty(range)) {
        return -1;
    }
    int kind = kt_range_kind(self->header.type);
    kt_boolean wide = kind == KT_RANGE_LONG || kind == KT_RANGE_ULONG;
    uint32_t first = wide ? kt_range_fold(range->first) : (uint32_t)range->first;
    uint32_t last = wide ? kt_range_fold(range->last) : (uint32_t)range->last;
    uint32_t hash = 31u * first + last;
    if (kt_range_is_progression(self->header.type) ||
        kt_library_quirk(KT_LIBRARY_RANGES_USE_PROGRESSION_MEMBERS)) {
        hash = 31u * hash + (wide ? kt_range_fold(range->step) : (uint32_t)range->step);
    }
    return (kt_int)hash;
}

/* A range's iterator: the bounds again, plus the one bit that makes the LAST step terminate
   without overflowing. `for (i in 1..Int.MAX_VALUE)` is why the bit exists — incrementing past the
   maximum wraps, and a `next <= last` test would then never stop. Kotlin's own
   `IntProgressionIterator` carries the same flag for the same reason. */
typedef struct KRangeIterator {
    KObjectHeader header;
    kt_long next;
    kt_long last;
    kt_long step;
    kt_boolean has_next;
} KRangeIterator;

/* The iterators are Kotlin's concrete classes: `IntProgressionIterator` and its Long and Char
   twins subclass the abstract `kotlin.collections.IntIterator` family, which has no instances of
   its own, and the two unsigned ones subclass nothing but `kotlin.Any`. Every one implements
   `kotlin.collections.Iterator`, which the classes subclassing `Any` list themselves and the others
   find on their abstract superclass. */
static const KType *const kt_range_iterator_interfaces[] = {&kt_type_iterator_interface};
#define KT_ITERATOR_TYPE(identifier, package, simple, shape)                                       \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = sizeof(shape),                                      \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_any_vtable,                                             \
                              .vtable_length = 3,                                                  \
                              .interfaces = kt_range_iterator_interfaces,                          \
                              .interface_count = 1};
KT_ITERATOR_TYPE(kt_type_int_iterator, "kotlin.collections.", "IntIterator", KObjectHeader)
KT_ITERATOR_TYPE(kt_type_long_iterator, "kotlin.collections.", "LongIterator", KObjectHeader)
KT_ITERATOR_TYPE(kt_type_char_iterator, "kotlin.collections.", "CharIterator", KObjectHeader)
KT_RANGE_SUBTYPE(kt_type_int_progression_iterator, "kotlin.ranges.", "IntProgressionIterator",
                 KRangeIterator, kt_any_vtable, &kt_type_int_iterator)
KT_RANGE_SUBTYPE(kt_type_long_progression_iterator, "kotlin.ranges.", "LongProgressionIterator",
                 KRangeIterator, kt_any_vtable, &kt_type_long_iterator)
KT_RANGE_SUBTYPE(kt_type_char_progression_iterator, "kotlin.ranges.", "CharProgressionIterator",
                 KRangeIterator, kt_any_vtable, &kt_type_char_iterator)
KT_ITERATOR_TYPE(kt_type_uint_progression_iterator, "kotlin.ranges.", "UIntProgressionIterator",
                 KRangeIterator)
KT_ITERATOR_TYPE(kt_type_ulong_progression_iterator, "kotlin.ranges.", "ULongProgressionIterator",
                 KRangeIterator)
#undef KT_ITERATOR_TYPE

static const KType *const kt_range_iterator_types[KT_RANGE_KINDS] = {
    &kt_type_int_progression_iterator, &kt_type_long_progression_iterator,
    &kt_type_char_progression_iterator, &kt_type_uint_progression_iterator,
    &kt_type_ulong_progression_iterator};

/* Whether this is one of the RANGES or PROGRESSIONS this runtime makes. Asked before a range's
   struct is read through, because everything that is not one of this runtime's own shapes and not
   a walkable class of the program ends up at the range reader — and a value read as a struct it is
   not is a wrong answer where a refusal is the honest one. */
kt_boolean kt_is_range(KRef value) {
    return value != NULL && kt_range_kind(value->header.type) >= 0;
}

/* The same for the iterator a range hands out. */
static kt_boolean kt_is_range_iterator(KRef value) {
    for (int kind = 0; value != NULL && kind < KT_RANGE_KINDS; kind++) {
        if (value->header.type == kt_range_iterator_types[kind]) {
            return true;
        }
    }
    return false;
}

KRef kt_range_iterator(KRef range) {
    if (range == NULL) {
        kt_null_receiver();
        return NULL;
    }
    if (!kt_is_range(range)) {
        KT_FAIL("krusty: this value cannot be walked\n");
    }
    const KRange *bounds = (const KRange *)range;
    const KType *type = kt_range_iterator_types[kt_range_kind(range->header.type)];
    KRangeIterator *iterator = (KRangeIterator *)kt_gc_allocate(type, sizeof(KRangeIterator));
    iterator->next = bounds->first;
    iterator->last = bounds->last;
    iterator->step = bounds->step;
    iterator->has_next = !kt_range_empty(bounds);
    return (KRef)iterator;
}

/* The receiver of `step` or `reversed()`, read through only once its descriptor says it is a range:
   another class may be smaller than a `KRange`, so even reading its bounds would read past it. */
static const KRange *kt_stepped_receiver(KRef range) {
    if (!kt_is_range(range)) {
        KT_FAIL("krusty: a step or reversal of a value that is not a range\n");
    }
    return (const KRange *)range;
}

/* `range step n`. The magnitude is what is given; the receiver's direction is kept, which is why
   `10 downTo 1 step 3` descends. A step of zero has no walk to describe and is Kotlin's
   `IllegalArgumentException`. */
KRef kt_range_step(KRef range, kt_long step) {
    const KRange *bounds = kt_stepped_receiver(range);
    if (step <= 0) {
        /* Kotlin's own message. The RETURN matters: the exception is recorded, not raised, and
           falling through would compute the last element modulo a zero step — a SIGFPE where
           Kotlin has an exception a program is entitled to catch. */
        KRef message = kt_string_plus(kt_string_utf8("Step must be positive, was: ", 28),
                                      kt_to_string(kt_box_long(step)));
        message = kt_string_plus(message, kt_string_utf8(".", 1));
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception, message));
        return range;
    }
    return kt_range_new_stepped(range->header.type, bounds->first, bounds->last,
                                bounds->step > 0 ? step : -step);
}

/* `reversed()`. The walk runs the other way from the LAST ELEMENT, which is already on the step —
   so `(1..9 step 3).reversed()` is `7 downTo 1 step 3`, not `9 downTo 1 step 3`. */
KRef kt_range_reversed(KRef range) {
    const KRange *bounds = kt_stepped_receiver(range);
    return kt_range_new_stepped(range->header.type, bounds->last, bounds->first, -bounds->step);
}

KRef kt_int_range_down_to(kt_int first, kt_int last) {
    return kt_range_new_stepped(&kt_type_int_progression, first, last, -1);
}

KRef kt_long_range_down_to(kt_long first, kt_long last) {
    return kt_range_new_stepped(&kt_type_long_progression, first, last, -1);
}

KRef kt_char_range_down_to(kt_char first, kt_char last) {
    return kt_range_new_stepped(&kt_type_char_progression, first, last, -1);
}

/* The unsigned descending forms. Their bounds arrive already ZERO-EXTENDED, like every other
   unsigned bound here, so `UInt.MAX_VALUE downTo 0u` keeps a first bound above the signed maximum
   instead of reading as -1 and answering empty. */
KRef kt_uint_range_down_to(kt_int first, kt_int last) {
    return kt_range_new_stepped(&kt_type_uint_progression, (uint32_t)first, (uint32_t)last, -1);
}

KRef kt_ulong_range_down_to(kt_long first, kt_long last) {
    return kt_range_new_stepped(&kt_type_ulong_progression, first, last, -1);
}

/* Defined with the array and string walks below. A program that asks a primitive array for an
   iterator is handed one of those, and its STATIC type is `IntIterator`/`LongIterator`/
   `CharIterator` — the narrow protocol these two functions implement. So the walk has to answer
   here as well as through the general dispatch, and the descriptor is what says which object this
   is. */

kt_boolean kt_range_iterator_has_next(KRef iterator) {
    if (iterator == NULL) {
        kt_null_receiver();
        return false;
    }
    if (kt_walk_is(iterator)) {
        return kt_walk_has_next(iterator);
    }
    if (!kt_is_range_iterator(iterator) && KT_WALK(iterator->header.type, walk_has_next) != NULL) {
        return KT_WALK(iterator->header.type, walk_has_next)(iterator);
    }
    if (!kt_is_range_iterator(iterator)) {
        /* An iterator a LIBRARY body materialized, whose static type is the narrow `IntIterator`
           or `CharIterator`: its descriptor carries the members the walk contract dispatches. */
        if (KT_WALK(iterator->header.type, walk_has_next) != NULL) {
            return KT_WALK(iterator->header.type, walk_has_next)(iterator);
        }
        KT_FAIL("krusty: this value is no iterator\n");
    }
    return ((const KRangeIterator *)iterator)->has_next;
}

kt_long kt_range_iterator_next(KRef iterator) {
    if (iterator == NULL) {
        kt_null_receiver();
        return 0;
    }
    if (kt_walk_is(iterator)) {
        return kt_walk_next_long(iterator);
    }
    if (!kt_is_range_iterator(iterator)) {
        if (KT_WALK(iterator->header.type, walk_next) != NULL) {
            KRef element = KT_WALK(iterator->header.type, walk_next)(iterator);
            if (kt_pending_exception() != NULL || element == NULL) {
                return 0;
            }
            const KType *boxed = element->header.type;
            if (boxed == &kt_type_char) {
                return element->as.char_value;
            }
            if (boxed == &kt_type_long) {
                return element->as.long_value;
            }
            if (boxed == &kt_type_int) {
                return element->as.int_value;
            }
        }
        KT_FAIL("krusty: this value is no iterator\n");
    }
    KRangeIterator *self = (KRangeIterator *)iterator;
    if (!self->has_next) {
        /* Kotlin's `IntProgressionIterator` and its kin throw `NoSuchElementException()`, which a
           program may catch; the zero returned beside it is no element. */
        kt_throw(kt_throwable_new(&kt_type_no_such_element_exception, NULL));
        return 0;
    }
    kt_long value = self->next;
    /* Stopping at the LAST ELEMENT rather than by comparing against the bound is what keeps this
       correct at the extremes: `last` is already on the step, so one more step from it may
       overflow, and asking whether the NEXT value is past the end would have to compute it first. */
    if (value == self->last) {
        self->has_next = false;
    } else {
        /* Added on the unsigned ring, which is exact for every type here: the result is the next
           element, which the walk reaches and so fits. Only the arithmetic has to be told so — a
           `ULong` walk from `Long.MAX_VALUE` to the next value is a SIGNED overflow in `kt_long`,
           undefined behaviour, however right the bits it usually produces. */
        self->next = (kt_long)((uint64_t)value + (uint64_t)self->step);
    }
    return value;
}

#undef KT_RANGE_TYPE
#undef KT_RANGE_SUBTYPE
#undef KT_CLOSED_RANGE_TYPE

/* Append `count` bytes of `text` at `out`, answering how many were written. */
static kt_int kt_range_put(char *out, const char *text, kt_int count) {
    memcpy(out, text, (size_t)count);
    return count;
}

/* `"$first..$last"` for a range. A progression names its step as well, and a descending one is
   written the way it is built: `"$first..$last step $step"`, or `"$first downTo $last step
   ${-step}"`. A `CharRange`'s bounds render as the characters they are and an unsigned range's
   as unsigned numbers; the step is a signed `Int` or `Long` whatever the element type. */
static KRef kt_range_to_string(KRef self) {
    const KRange *range = (const KRange *)self;
    kt_boolean chars = kt_range_kind(self->header.type) == KT_RANGE_CHAR;
    kt_boolean unsigned_bounds = kt_range_unsigned(self->header.type);
    kt_boolean progression = kt_range_is_progression(self->header.type);
    kt_boolean descending = progression && range->step < 0;
    /* Two 20-digit bounds, " downTo " and " step ", and a 19-digit step. */
    KByteArray *buffer = kt_bytes_new(80);
    char *out = kt_bytes_of(buffer);
    kt_int length = chars ? kt_render_char((kt_char)range->first, out)
                    : unsigned_bounds ? kt_render_ulong((uint64_t)range->first, out)
                                      : kt_render_long(range->first, out);
    length += descending ? kt_range_put(out + length, " downTo ", 8)
                         : kt_range_put(out + length, "..", 2);
    length += chars ? kt_render_char((kt_char)range->last, out + length)
              : unsigned_bounds ? kt_render_ulong((uint64_t)range->last, out + length)
                                : kt_render_long(range->last, out + length);
    if (progression) {
        length += kt_range_put(out + length, " step ", 6);
        /* The magnitude: a step is never `Long.MIN_VALUE` (see `kt_range_last_element`), so the
           negation cannot overflow. */
        length += kt_render_long(descending ? -range->step : range->step, out + length);
    }
    return kt_string_of((KRef)buffer, kt_bytes_of(buffer), length);
}

/* Copy `source`'s elements into `destination` starting at `at`, and answer where the next element
   goes. The two arrays share an element kind — a spread into a `vararg` is a spread of the same
   type — so the DESTINATION's stride measures both.

   This exists because a spread's length is only known at run time: `f(a, *xs, b)` builds one array
   whose size nothing static can compute, and copying is what the callee's own array must contain.
   A copy, rather than passing `xs` itself, is also what keeps the callee from writing through to
   the caller's array. */
void kt_array_copy_range(KRef source, kt_int from, KRef destination, kt_int to, kt_int count) {
    if (destination == NULL || source == NULL) {
        kt_null_receiver();
        return;
    }
    if (source->header.type != destination->header.type
        || destination->header.type->element_size == 0) {
        KT_FAIL("krusty: an array copy between arrays of different kinds\n");
    }
    /* Both ends are compared at 64 bits, so a start near `Int.MAX_VALUE` cannot wrap past the
       length. */
    if (from < 0 || to < 0 || count < 0
        || (kt_long)from + count > ((const KArray *)source)->length
        || (kt_long)to + count > ((const KArray *)destination)->length) {
        kt_throw(kt_throwable_new(&kt_type_array_index_out_of_bounds_exception, NULL));
        return;
    }
    uint32_t stride = destination->header.type->element_size;
    unsigned char *into = (unsigned char *)(KArray *)destination + sizeof(KArray)
                          + (size_t)to * stride;
    const unsigned char *out = (const unsigned char *)(const KArray *)source + sizeof(KArray)
                               + (size_t)from * stride;
    size_t length = (size_t)count * stride;
    /* Within one array the ranges may overlap: a copy forward reads each byte before it is
       overwritten exactly when the destination does not start inside the source's range. The
       comparison is on the addresses as integers, as the two arrays are as often two objects. */
    if ((uintptr_t)into - (uintptr_t)out >= length) {
        for (size_t i = 0; i < length; i++) {
            into[i] = out[i];
        }
    } else {
        for (size_t i = length; i > 0; i--) {
            into[i - 1] = out[i - 1];
        }
    }
}

/* `arrayFill`'s own range check, Kotlin/Native's `checkRangeIndexes`: a start before the array or an
   end past it is an `IndexOutOfBoundsException`, a start past the end an
   `IllegalArgumentException`, both raised before anything is written. Answers whether the range is
   usable. The array is never null here: the callee is an internal stdlib function whose caller
   owns it. */
static kt_boolean kt_array_fill_range_is_valid(KRef array, kt_int from, kt_int to) {
    kt_int size = ((const KArray *)array)->length;
    if (from < 0 || to > size) {
        kt_throw(kt_throwable_new(&kt_type_index_out_of_bounds_exception,
                                  kt_bounds_text("fromIndex: ", from, ", toIndex: ", to,
                                                 ", size: ", size)));
        return 0;
    }
    if (from > to) {
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception,
                                  kt_bounds_text("fromIndex: ", from, " > toIndex: ", to, NULL, 0)));
        return 0;
    }
    return 1;
}

#define KT_ARRAY_FILL_RANGE(NAME, TYPE, STORE)                                                  \
    void NAME(KRef array, kt_int from, kt_int to, TYPE value) {                                  \
        if (!kt_array_fill_range_is_valid(array, from, to)) {                                    \
            return;                                                                              \
        }                                                                                        \
        STORE *elements = (STORE *)((unsigned char *)(KArray *)array + sizeof(KArray));          \
        for (kt_int at = from; at < to; at++) {                                                  \
            elements[at] = value;                                                                \
        }                                                                                        \
    }
KT_ARRAY_FILL_RANGE(Kotlin_Array_fillImpl, KRef, KRef)
KT_ARRAY_FILL_RANGE(Kotlin_BooleanArray_fillImpl, kt_boolean, kt_boolean)
KT_ARRAY_FILL_RANGE(Kotlin_ByteArray_fillImpl, kt_byte, kt_byte)
KT_ARRAY_FILL_RANGE(Kotlin_CharArray_fillImpl, kt_char, kt_char)
KT_ARRAY_FILL_RANGE(Kotlin_ShortArray_fillImpl, kt_short, kt_short)
KT_ARRAY_FILL_RANGE(Kotlin_IntArray_fillImpl, kt_int, kt_int)
KT_ARRAY_FILL_RANGE(Kotlin_LongArray_fillImpl, kt_long, kt_long)
KT_ARRAY_FILL_RANGE(Kotlin_FloatArray_fillImpl, kt_float, kt_float)
KT_ARRAY_FILL_RANGE(Kotlin_DoubleArray_fillImpl, kt_double, kt_double)

kt_int kt_array_copy_into(KRef destination, kt_int at, KRef source) {
    if (destination == NULL || source == NULL) {
        kt_null_receiver();
        return at;
    }
    destination = kt_array_storage(destination);
    source = kt_array_storage(source);
    /* Both are arrays of one kind — a spread into a `vararg` is a spread of the same type — or the
       lengths and stride read below would come from fields that are not there. */
    if (source->header.type != destination->header.type
        || destination->header.type->element_size == 0) {
        KT_FAIL("krusty: a spread of a value that is not an array of the vararg's kind\n");
    }
    kt_int length = ((const KArray *)source)->length;
    kt_int capacity = ((const KArray *)destination)->length;
    uint32_t stride = destination->header.type->element_size;
    /* The end is taken at 64 bits: `at + length` in `kt_int` overflows for a start near
       `Int.MAX_VALUE`, which is undefined behaviour and in practice wraps negative and passes. */
    if (at < 0 || length < 0 || (kt_long)at + length > capacity) {
        /* The index reported is the first one the copy would write outside the array: the start
           when that is below it, else the first past its end. The RETURN matters: the exception is
           recorded, not raised, so falling through would copy past the destination's end and over
           whatever the heap holds next, before anything reads the exception. */
        kt_index_out_of_bounds(at < 0 ? at : capacity, capacity);
        return at;
    }
    memcpy((char *)(KArray *)destination + sizeof(KArray) + (size_t)at * stride,
           (const char *)(const KArray *)source + sizeof(KArray), (size_t)length * stride);
    return at + length;
}
