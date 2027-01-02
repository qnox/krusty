/* krusty native runtime: `kotlin.*`'s arithmetic and unsigned integers, `Throwable` and the
   exception in flight, `kotlin.test`'s assertions, callable references, string literals and the
   console.

   A translation unit of its own, beside `krusty_rt.c`, so that no file of the runtime grows past
   what one file should hold. It shares the object layout and the rendering entry points through
   `krusty_internal.h`. */
#include "krusty_internal.h"

static kt_boolean kt_raised(void) { return kt_pending_exception() != NULL; }

/* ---- arithmetic ---------------------------------------------------------------------------- */

/* `a / 0`: Kotlin's `ArithmeticException`, with the JVM's wording, which a program may catch.
   Every caller RETURNS immediately after — the exception is recorded, not raised, so falling
   through would reach the machine divide this is here to avoid and take a SIGFPE. */
static void kt_divide_by_zero(void) {
    kt_throw(kt_throwable_new(&kt_type_arithmetic_exception, kt_string_utf8("/ by zero", 9)));
}

/* Generated code checks the divisor before calling these representation helpers. */
kt_int kt_div_int_nonzero(kt_int a, kt_int b) {
    /* INT32_MIN / -1 overflows. Kotlin wraps to INT32_MIN; C leaves it undefined. */
    if (b == -1) {
        return (kt_int)(0u - (uint32_t)a);
    }
    return a / b;
}

kt_int kt_rem_int_nonzero(kt_int a, kt_int b) {
    if (b == -1) {
        return 0;
    }
    return a % b;
}

kt_long kt_div_long_nonzero(kt_long a, kt_long b) {
    if (b == -1) {
        return (kt_long)(0u - (uint64_t)a);
    }
    return a / b;
}

kt_long kt_rem_long_nonzero(kt_long a, kt_long b) {
    if (b == -1) {
        return 0;
    }
    return a % b;
}

/* Direct runtime callers still use the checked C ABI. */
kt_int kt_div_int(kt_int a, kt_int b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return kt_div_int_nonzero(a, b);
}

kt_int kt_rem_int(kt_int a, kt_int b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return kt_rem_int_nonzero(a, b);
}

kt_long kt_div_long(kt_long a, kt_long b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return kt_div_long_nonzero(a, b);
}

kt_long kt_rem_long(kt_long a, kt_long b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return kt_rem_long_nonzero(a, b);
}

/* `a.mod(b)` — the remainder carrying the DIVISOR's sign, where `%` carries the dividend's. Kotlin
   defines it as `val r = a % b; if (r != 0 && r.sign != b.sign) r + b else r`, and the sign test is
   the exclusive-or's top bit. The addition is done on the unsigned ring: the sum fits the type by
   construction, and signed overflow would be undefined in C where Kotlin's wraps.

   Division by zero reaches `kt_rem_*` first, which records Kotlin's `ArithmeticException` and
   answers 0; the caller checks the pending slot before it reads anything. */
kt_int kt_mod_int(kt_int a, kt_int b) {
    kt_int r = kt_rem_int(a, b);
    if (r != 0 && (((uint32_t)r ^ (uint32_t)b) >> 31) != 0) {
        return (kt_int)((uint32_t)r + (uint32_t)b);
    }
    return r;
}

kt_long kt_mod_long(kt_long a, kt_long b) {
    kt_long r = kt_rem_long(a, b);
    if (r != 0 && (((uint64_t)r ^ (uint64_t)b) >> 63) != 0) {
        return (kt_long)((uint64_t)r + (uint64_t)b);
    }
    return r;
}

/* ---- unsigned integers ----------------------------------------------------------------------- */

/* The wrapped bits are stored in the signed field of the matching width; only the descriptor says
   how to read them. A small-value cache would be legitimate here too, but Kotlin promises nothing
   about the identity of a boxed unsigned value, so there is nothing to preserve by adding one. */
KRef kt_box_ubyte(kt_byte value) {
    KRef object = kt_new(&kt_type_ubyte);
    object->as.byte_value = value;
    return object;
}

KRef kt_box_ushort(kt_short value) {
    KRef object = kt_new(&kt_type_ushort);
    object->as.short_value = value;
    return object;
}

KRef kt_box_uint(kt_int value) {
    KRef object = kt_new(&kt_type_uint);
    object->as.int_value = value;
    return object;
}

KRef kt_box_ulong(kt_long value) {
    KRef object = kt_new(&kt_type_ulong);
    object->as.long_value = value;
    return object;
}

/* Unboxing a `null` is Kotlin's `NullPointerException`, the one `!!` raises. `kt_throw` records it
   and RETURNS, so each of these returns too — falling through would read the value out of the null
   just rejected. The zero is never read: the caller checks the pending slot first. */
__attribute__((noinline, cold)) static kt_byte kt_unbox_ubyte_fails(KRef value) {
    if (value == NULL) {
        kt_throw(kt_throwable_new(&kt_type_null_pointer_exception, NULL));
    } else {
        kt_fail_cast(value, &kt_type_ubyte);
    }
    return 0;
}

kt_byte kt_unbox_ubyte(KRef value) {
    if (__builtin_expect(value == NULL || value->header.type != &kt_type_ubyte, 0)) {
        return kt_unbox_ubyte_fails(value);
    }
    return value->as.byte_value;
}

__attribute__((noinline, cold)) static kt_short kt_unbox_ushort_fails(KRef value) {
    if (value == NULL) {
        kt_throw(kt_throwable_new(&kt_type_null_pointer_exception, NULL));
    } else {
        kt_fail_cast(value, &kt_type_ushort);
    }
    return 0;
}

kt_short kt_unbox_ushort(KRef value) {
    if (__builtin_expect(value == NULL || value->header.type != &kt_type_ushort, 0)) {
        return kt_unbox_ushort_fails(value);
    }
    return value->as.short_value;
}

__attribute__((noinline, cold)) static kt_int kt_unbox_uint_fails(KRef value) {
    if (value == NULL) {
        kt_throw(kt_throwable_new(&kt_type_null_pointer_exception, NULL));
    } else {
        kt_fail_cast(value, &kt_type_uint);
    }
    return 0;
}

kt_int kt_unbox_uint(KRef value) {
    if (__builtin_expect(value == NULL || value->header.type != &kt_type_uint, 0)) {
        return kt_unbox_uint_fails(value);
    }
    return value->as.int_value;
}

__attribute__((noinline, cold)) static kt_long kt_unbox_ulong_fails(KRef value) {
    if (value == NULL) {
        kt_throw(kt_throwable_new(&kt_type_null_pointer_exception, NULL));
    } else {
        kt_fail_cast(value, &kt_type_ulong);
    }
    return 0;
}

kt_long kt_unbox_ulong(KRef value) {
    if (__builtin_expect(value == NULL || value->header.type != &kt_type_ulong, 0)) {
        return kt_unbox_ulong_fails(value);
    }
    return value->as.long_value;
}

/* Render an unsigned 64-bit value into `buffer` (at least 20 bytes); returns the length written.
   Separate from `kt_render_long` because the signed one negates into unsigned space to reach the
   digits, which is exactly the step that must not happen here. */
kt_int kt_render_ulong(uint64_t value, char *buffer) {
    char digits[20];
    kt_int count = 0;
    do {
        digits[count++] = (char)('0' + (value % 10u));
        value /= 10u;
    } while (value != 0);
    kt_int length = 0;
    while (count > 0) {
        buffer[length++] = digits[--count];
    }
    return length;
}

/* `toString` on each of the four. The narrow two are stored sign-extended in a `byte`/`short`, so
   the mask is what recovers the value from the bits. */
static KRef kt_unsigned_to_string(uint64_t value) {
    KByteArray *buffer = kt_bytes_new(24);
    kt_int length = kt_render_ulong(value, kt_bytes_of(buffer));
    return kt_string_of((KRef)buffer, kt_bytes_of(buffer), length);
}

KRef kt_ubyte_to_string(kt_byte value) { return kt_unsigned_to_string((uint8_t)value); }
KRef kt_ushort_to_string(kt_short value) { return kt_unsigned_to_string((uint16_t)value); }
KRef kt_uint_to_string(kt_int value) { return kt_unsigned_to_string((uint32_t)value); }
KRef kt_ulong_to_string(kt_long value) { return kt_unsigned_to_string((uint64_t)value); }

/* `kotlin.system.getTimeMillis`, `getTimeMicros` and `getTimeNanos`, the standard library's
   `@GCUnsafeCall("Kotlin_system_getSteadyTime...")` externals: the platform's monotonic clock. */
kt_long kt_steady_time_nanos(void) { return (kt_long)kt_os_monotonic_ns(); }
kt_long kt_steady_time_micros(void) { return (kt_long)(kt_os_monotonic_ns() / 1000); }
kt_long kt_steady_time_millis(void) { return (kt_long)(kt_os_monotonic_ns() / 1000000); }

/* `kotlin.time.getSystemTimeNanos` (`Kotlin_system_getSystemTimeNanos`): nanoseconds of the wall
   clock since 1970-01-01T00:00:00Z. */
kt_long kt_wall_clock_nanos(void) { return (kt_long)kt_os_realtime_ns(); }

/* `kotlin.text.longToString`/`intToString` (`Kotlin_Long_toStringRadix`): the value in a radix the
   stdlib has already checked to be in 2..36, with lowercase digits and a leading `-` when negative.
   The magnitude is taken in unsigned space so `Long.MIN_VALUE` has one. */
KRef kt_long_to_string_radix(kt_long value, kt_int radix) {
    char digits[64];
    kt_int count = 0;
    uint64_t magnitude = value < 0 ? (uint64_t)0 - (uint64_t)value : (uint64_t)value;
    do {
        kt_int digit = (kt_int)(magnitude % (uint64_t)radix);
        digits[count++] = (char)(digit < 10 ? '0' + digit : 'a' + (digit - 10));
        magnitude /= (uint64_t)radix;
    } while (magnitude != 0);
    KByteArray *buffer = kt_bytes_new(count + 1);
    char *out = kt_bytes_of(buffer);
    kt_int length = 0;
    if (value < 0) {
        out[length++] = '-';
    }
    while (count > 0) {
        out[length++] = digits[--count];
    }
    return kt_string_of((KRef)buffer, out, length);
}

KRef kt_int_to_string_radix(kt_int value, kt_int radix) {
    return kt_long_to_string_radix((kt_long)value, radix);
}

/* Division and remainder. Only division by zero is undefined for unsigned operands — there is no
   `MIN_VALUE / -1` to wrap — so this is the signed helpers minus that case. */
kt_int kt_div_uint(kt_int a, kt_int b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return (kt_int)((uint32_t)a / (uint32_t)b);
}

kt_int kt_rem_uint(kt_int a, kt_int b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return (kt_int)((uint32_t)a % (uint32_t)b);
}

kt_long kt_div_ulong(kt_long a, kt_long b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return (kt_long)((uint64_t)a / (uint64_t)b);
}

kt_long kt_rem_ulong(kt_long a, kt_long b) {
    if (b == 0) {
        kt_divide_by_zero();
        return 0;
    }
    return (kt_long)((uint64_t)a % (uint64_t)b);
}

/* Kotlin masks the shift count, so `1 shl 32` is `1`, not undefined. A right shift of a negative
   value is implementation-defined in C, so the arithmetic shift is spelled out instead of assumed. */
kt_int kt_shl_int(kt_int a, kt_int bits) { return (kt_int)((uint32_t)a << (bits & 31)); }

kt_int kt_shr_int(kt_int a, kt_int bits) {
    uint32_t count = (uint32_t)(bits & 31);
    uint32_t shifted = (uint32_t)a >> count;
    if (a < 0 && count != 0) {
        shifted |= ~0u << (32 - count);
    }
    return (kt_int)shifted;
}

kt_int kt_ushr_int(kt_int a, kt_int bits) { return (kt_int)((uint32_t)a >> (bits & 31)); }

kt_long kt_shl_long(kt_long a, kt_int bits) { return (kt_long)((uint64_t)a << (bits & 63)); }

kt_long kt_shr_long(kt_long a, kt_int bits) {
    uint32_t count = (uint32_t)(bits & 63);
    uint64_t shifted = (uint64_t)a >> count;
    if (a < 0 && count != 0) {
        shifted |= ~(uint64_t)0 << (64 - count);
    }
    return (kt_long)shifted;
}

kt_long kt_ushr_long(kt_long a, kt_int bits) { return (kt_long)((uint64_t)a >> (bits & 63)); }

/* `kotlin.math.abs`. The integral ones WRAP at the minimum, as Kotlin's do: `abs(Int.MIN_VALUE)`
   is `Int.MIN_VALUE`, because there is no positive value to answer with. The unsigned arithmetic is
   what makes that defined rather than an overflow.

   The floating ones clear the SIGN BIT rather than negating: `abs(-0.0)` is `0.0` and `abs(NaN)` is
   a NaN, and a comparison-driven negation gets the first of those wrong — `-0.0 < 0.0` is false, so
   `x < 0 ? -x : x` hands back the negative zero it was given. */
kt_int kt_abs_int(kt_int value) {
    return value < 0 ? (kt_int)(0u - (uint32_t)value) : value;
}

kt_long kt_abs_long(kt_long value) {
    return value < 0 ? (kt_long)(0u - (uint64_t)value) : value;
}

kt_float kt_abs_float(kt_float value) {
    uint32_t bits;
    memcpy(&bits, &value, sizeof bits);
    bits &= 0x7FFFFFFFu;
    kt_float result;
    memcpy(&result, &bits, sizeof result);
    return result;
}

kt_double kt_abs_double(kt_double value) {
    uint64_t bits;
    memcpy(&bits, &value, sizeof bits);
    bits &= 0x7FFFFFFFFFFFFFFFULL;
    kt_double result;
    memcpy(&result, &bits, sizeof result);
    return result;
}

/* `countLeadingZeroBits`: the zero bits above the highest set one, the whole width for zero. */
kt_int kt_count_leading_zero_bits_int(kt_int value) {
    uint32_t bits = (uint32_t)value;
    if (bits == 0) return 32;
    kt_int count = 0;
    if ((bits & 0xFFFF0000u) == 0) { count += 16; bits <<= 16; }
    if ((bits & 0xFF000000u) == 0) { count += 8; bits <<= 8; }
    if ((bits & 0xF0000000u) == 0) { count += 4; bits <<= 4; }
    if ((bits & 0xC0000000u) == 0) { count += 2; bits <<= 2; }
    if ((bits & 0x80000000u) == 0) { count += 1; }
    return count;
}

kt_int kt_count_leading_zero_bits_long(kt_long value) {
    uint64_t bits = (uint64_t)value;
    if ((bits >> 32) == 0) return 32 + kt_count_leading_zero_bits_int((kt_int)(uint32_t)bits);
    return kt_count_leading_zero_bits_int((kt_int)(uint32_t)(bits >> 32));
}

/* `countOneBits`: the set bits of the value. */
kt_int kt_count_one_bits_int(kt_int value) {
    uint32_t bits = (uint32_t)value;
    bits = bits - ((bits >> 1) & 0x55555555u);
    bits = (bits & 0x33333333u) + ((bits >> 2) & 0x33333333u);
    bits = (bits + (bits >> 4)) & 0x0F0F0F0Fu;
    return (kt_int)((bits * 0x01010101u) >> 24);
}

kt_int kt_count_one_bits_long(kt_long value) {
    uint64_t bits = (uint64_t)value;
    return kt_count_one_bits_int((kt_int)(uint32_t)bits) +
           kt_count_one_bits_int((kt_int)(uint32_t)(bits >> 32));
}

/* `countTrailingZeroBits`: the zero bits below the lowest set one. The standard library answers
 * the width for zero itself and asks the runtime only for a nonzero value. */
kt_int Kotlin_Int_countTrailingZeroBits(kt_int value) {
    uint32_t bits = (uint32_t)value;
    if (bits == 0) return 32;
    kt_int count = 0;
    if ((bits & 0x0000FFFFu) == 0) { count += 16; bits >>= 16; }
    if ((bits & 0x000000FFu) == 0) { count += 8; bits >>= 8; }
    if ((bits & 0x0000000Fu) == 0) { count += 4; bits >>= 4; }
    if ((bits & 0x00000003u) == 0) { count += 2; bits >>= 2; }
    if ((bits & 0x00000001u) == 0) { count += 1; }
    return count;
}

kt_int Kotlin_Long_countTrailingZeroBits(kt_long value) {
    uint64_t bits = (uint64_t)value;
    if ((uint32_t)bits == 0) {
        return 32 + Kotlin_Int_countTrailingZeroBits((kt_int)(uint32_t)(bits >> 32));
    }
    return Kotlin_Int_countTrailingZeroBits((kt_int)(uint32_t)bits);
}

#define KT_COMPARE(suffix, type)                                                                   \
    kt_int kt_compare_##suffix(type a, type b) { return a < b ? -1 : (a > b ? 1 : 0); }

KT_COMPARE(byte, kt_byte)
KT_COMPARE(short, kt_short)
KT_COMPARE(int, kt_int)
KT_COMPARE(long, kt_long)
KT_COMPARE(char, kt_char)
KT_COMPARE(boolean, kt_boolean)

#undef KT_COMPARE

/* Kotlin orders floating-point values totally, which `<` and `>` do not: every NaN compares
   greater than everything including itself, and -0.0 compares below 0.0. Falling back to the bit
   patterns after the ordinary comparisons reproduces that exactly, because IEEE-754 bits of
   like-signed values are monotonic. */
kt_int kt_compare_float(kt_float a, kt_float b) {
    if (a < b) {
        return -1;
    }
    if (a > b) {
        return 1;
    }
    int32_t left = 0;
    int32_t right = 0;
    memcpy(&left, &a, sizeof left);
    memcpy(&right, &b, sizeof right);
    if (a != a) {
        left = 0x7FC00000;
    }
    if (b != b) {
        right = 0x7FC00000;
    }
    return left == right ? 0 : (left < right ? -1 : 1);
}

kt_int kt_compare_double(kt_double a, kt_double b) {
    if (a < b) {
        return -1;
    }
    if (a > b) {
        return 1;
    }
    int64_t left = 0;
    int64_t right = 0;
    memcpy(&left, &a, sizeof left);
    memcpy(&right, &b, sizeof right);
    if (a != a) {
        left = 0x7FF8000000000000LL;
    }
    if (b != b) {
        right = 0x7FF8000000000000LL;
    }
    return left == right ? 0 : (left < right ? -1 : 1);
}

/* ---- exceptions ----------------------------------------------------------------------------

   A `Throwable` is an ordinary object with one reference field and a real `super` chain, which is
   the whole of what a `catch` needs: matching a clause is `kt_is_instance` against the clause's
   type, and that already walks this chain.

   `toString` is Kotlin's: the qualified name, and `: message` after it when there is one. A
   subclass declared in Kotlin source inherits this slot like any other. */

typedef struct KThrowable {
    KObjectHeader header;
    KRef message;
    /* The throwable this one was given as its cause, or NULL. Kotlin's `Throwable.cause` is a
       `val` set once by a constructor, so there is nothing to write after construction. */
    KRef cause;
    KRef suppressed;
    /* Kotlin/Native's `Throwable.stackTrace`: the `NativePtrArray` of return addresses taken when
       the throwable was constructed. The standard library's own `dumpStackTrace` reads it. */
    KRef stack_trace;
    /* Its `stackTraceStrings`: the frames the addresses decode to, built on first read. */
    KRef stack_frames;
} KThrowable;

static const uint32_t kt_throwable_offsets[] = {
    offsetof(KThrowable, message),
    offsetof(KThrowable, cause),
    offsetof(KThrowable, suppressed),
    offsetof(KThrowable, stack_trace),
    offsetof(KThrowable, stack_frames),
};

KRef kt_throwable_to_string(KRef self) {
    const KType *type = self->header.type;
    KRef name = kt_string_utf8(type->name, (kt_int)type->name_length);
    /* `message` is read through the object's own table, so a class overriding it is rendered with
       what it answers, as Kotlin's `Throwable.toString` reads the property. */
    KRef message = ((KRef(*)(KRef))type->vtable[KT_SLOT_THROWABLE_MESSAGE])(self);
    if (message == NULL) {
        return name;
    }
    return kt_string_plus(kt_string_plus(name, kt_string_utf8(": ", 2)), message);
}

/* `kotlin.Any`'s three slots, then `Throwable.message` and `Throwable.cause`: a class of the
   program overriding either replaces its slot, and a read through a `Throwable` dispatches. */
static const kt_fn kt_throwable_vtable[] = {(kt_fn)kt_any_equals, (kt_fn)kt_any_hash_code,
                                            (kt_fn)kt_throwable_to_string,
                                            (kt_fn)kt_throwable_message,
                                            (kt_fn)kt_throwable_cause};

/* The hierarchy a `catch` clause names. Each link is the one Kotlin declares, so
   `catch (e: Exception)` takes an `IllegalStateException` and does not take a bare `Throwable`. */
#define KT_THROWABLE_TYPE(identifier, package, simple, base)                                       \
    const KType identifier = {                                                                     \
        KT_NAMED(package, simple),                                                                 \
        .instance_size = sizeof(KThrowable),                                                       \
        /* The reference count follows the offsets array so adding a      \
           field to `KThrowable` cannot leave one of them untraced. */                             \
        .reference_count =                                                                         \
            (uint32_t)(sizeof(kt_throwable_offsets) / sizeof(kt_throwable_offsets[0])),            \
        .reference_offsets = kt_throwable_offsets,                                                 \
        .super = base,                                                                             \
        .vtable = kt_throwable_vtable,                                                             \
        .vtable_length = 5};

KT_THROWABLE_TYPE(kt_type_throwable, "kotlin.", "Throwable", &kt_type_any)
KT_THROWABLE_TYPE(kt_type_error, "kotlin.", "Error", &kt_type_throwable)
KT_THROWABLE_TYPE(kt_type_not_implemented_error, "kotlin.", "NotImplementedError", &kt_type_error)
KT_THROWABLE_TYPE(kt_type_exception, "kotlin.", "Exception", &kt_type_throwable)
KT_THROWABLE_TYPE(kt_type_runtime_exception, "kotlin.", "RuntimeException", &kt_type_exception)
KT_THROWABLE_TYPE(kt_type_illegal_state_exception, "kotlin.", "IllegalStateException",
                  &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_illegal_argument_exception, "kotlin.", "IllegalArgumentException",
                  &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_assertion_error, "kotlin.", "AssertionError", &kt_type_error)
KT_THROWABLE_TYPE(kt_type_exception_in_initializer_error, "kotlin.",
                  "ExceptionInInitializerError", &kt_type_error)
KT_THROWABLE_TYPE(kt_type_no_class_def_found_error, "kotlin.",
                  "NoClassDefFoundError", &kt_type_error)
static KT_THROWABLE_TYPE(kt_type_file_failed_to_initialize, "kotlin.native.internal.",
                         "FileFailedToInitializeException", &kt_type_error)
KT_THROWABLE_TYPE(kt_type_null_pointer_exception, "kotlin.", "NullPointerException",
                  &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_class_cast_exception, "kotlin.", "ClassCastException",
                  &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_index_out_of_bounds_exception, "kotlin.", "IndexOutOfBoundsException",
                  &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_array_index_out_of_bounds_exception, "kotlin.",
                  "ArrayIndexOutOfBoundsException", &kt_type_index_out_of_bounds_exception)
KT_THROWABLE_TYPE(kt_type_arithmetic_exception, "kotlin.", "ArithmeticException",
                  &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_unsupported_operation_exception, "kotlin.",
                  "UnsupportedOperationException", &kt_type_runtime_exception)
/* `NumberFormatException` is Kotlin's `IllegalArgumentException`, not a sibling of it. */
KT_THROWABLE_TYPE(kt_type_number_format_exception, "kotlin.", "NumberFormatException",
                  &kt_type_illegal_argument_exception)
KT_THROWABLE_TYPE(kt_type_no_such_element_exception, "kotlin.", "NoSuchElementException",
                  &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_concurrent_modification_exception, "kotlin.",
                  "ConcurrentModificationException", &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_uninitialized_property_access_exception, "kotlin.",
                  "UninitializedPropertyAccessException", &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_no_when_branch_matched_exception, "kotlin.",
                  "NoWhenBranchMatchedException", &kt_type_runtime_exception)
KT_THROWABLE_TYPE(kt_type_read_after_eof_exception, "kotlin.io.", "ReadAfterEOFException",
                  &kt_type_runtime_exception)

/* The stack a throwable carries is the one its constructor ran on, as Kotlin/Native's
   `private val stackTrace = getCurrentStackTrace()` takes it. The frame of this function and of
   the runtime constructor that called it are not the program's, so the walk starts above them. A
   subclass declared in Kotlin writes its base storage in its own constructor and calls this there. */
static __attribute__((noinline)) void kt_throwable_capture_above(KRef self, kt_int skip) {
    KRef trace = kt_stack_capture(skip);
    ((KThrowable *)self)->stack_trace = trace;
}

/* Generated code calls this from the constructor that wrote the base storage; only its own frame
   is the runtime's. */
void kt_throwable_capture_stack(KRef self) { kt_throwable_capture_above(self, 2); }

KRef kt_throwable_new(const KType *type, KRef message) {
    /* `message` stays in this parameter across the allocation: it is its root.

       The size is the DESCRIPTOR's, not `KThrowable`'s: a subclass of `Throwable` lays its own
       fields out after this prefix, and an object allocated at the base size would have them overrun
       into whatever the heap put next. */
    KThrowable *thrown = (KThrowable *)kt_gc_allocate(type, type->instance_size);
    thrown->message = message;
    thrown->cause = NULL;
    kt_throwable_capture_above((KRef)thrown, 2);
    return (KRef)thrown;
}

/* `Throwable(message, cause)`. Both operands stay in their parameters across the allocation, for
   the reason `message` alone does above: each is its own root, and the size is the descriptor's for
   the reason given there too. */
KRef kt_throwable_new_with_cause(const KType *type, KRef message, KRef cause) {
    KThrowable *thrown = (KThrowable *)kt_gc_allocate(type, type->instance_size);
    thrown->message = message;
    thrown->cause = cause;
    kt_throwable_capture_above((KRef)thrown, 2);
    return (KRef)thrown;
}

/* `Throwable(cause)`, the one-argument form whose operand is the CAUSE rather than the message.
   Kotlin fills the message from the cause — `cause?.toString()` — so the two one-argument
   constructors differ in more than which field they fill, and a caller cannot rewrite one as the
   other. The rendering happens BEFORE the allocation, so nothing half-built is live across it.

   The cause's `toString` is the program's to override, and one that raises ends the constructor
   call there, as it does in Kotlin: nothing is constructed, and the caller's check finds the
   program's exception rather than a throwable built around the `null` the rendering came back
   with. */
KRef kt_throwable_new_from_cause(const KType *type, KRef cause) {
    KRef message = kt_throwable_render_message(cause);
    if (kt_raised()) {
        return NULL;
    }
    return kt_throwable_new_with_cause(type, message, cause);
}

KRef kt_throwable_render_message(KRef object) {
    return object == NULL ? NULL : kt_to_string(object);
}

KRef kt_throwable_cause_of_message(KRef object) {
    return kt_is_instance(object, &kt_type_throwable) ? object : NULL;
}

/* `Throwable.stackTraceStrings`, which Kotlin/Native computes once, lazily, from the addresses. */
KRef kt_throwable_stack_frames(KRef self) {
    KThrowable *thrown = (KThrowable *)self;
    if (thrown->stack_frames == NULL) {
        KRef frames = Kotlin_getStackTraceStrings(thrown->stack_trace);
        thrown->stack_frames = frames;
    }
    return thrown->stack_frames;
}

KRef kt_throwable_message(KRef self) { return ((KThrowable *)self)->message; }

KRef kt_throwable_cause(KRef self) { return ((KThrowable *)self)->cause; }

/* Reading a `lateinit` property before anything assigned it. Kotlin's exception and Kotlin's
   wording; the guard is at the READ, which is where kotlinc puts it too, because the field being
   null is the only evidence there is. */
void kt_uninitialized_property(KRef name) {
    KRef message = kt_string_plus(kt_string_utf8("lateinit property ", 18), name);
    message = kt_string_plus(message, kt_string_utf8(" has not been initialized", 25));
    kt_throw(kt_throwable_new(&kt_type_uninitialized_property_access_exception, message));
}

/* Every string literal interned so far, in one growable list. The list is the ROOT that keeps them
   alive, rather than each literal's slot being a root of its own: the collector's registry of global
   roots then holds the program's declarations and not its text, one entry for all the literals
   however many there are. A slot need not be traced to stay valid, because the collector does not
   move what it keeps. */
static KRef kt_literals;

/* A string LITERAL, interned. Kotlin promises that equal literals are the same object — `"a" ===
   "a"` is true, and a function returning a literal answers the identical string every call — so a
   literal cannot allocate where it is written. `slot` is a static one per distinct text, filled on
   first use.

   The list's slot is registered as a root BEFORE the list is allocated rather than after: it is
   reachable from that moment, holding NULL until the list exists, and a collection triggered by
   this very allocation finds a root it can trace rather than one it has not been told about. The
   new string is a root in `text` across the allocation that adds it to the list. */
KRef kt_string_literal(const char *bytes, kt_int length, KRef *slot) {
    if (*slot == NULL) {
        if (kt_literals == NULL) {
            kt_gc_add_global_root((void **)&kt_literals);
            kt_literals = kt_mutable_list_with_capacity(0);
        }
        KRef text = kt_string_utf8(bytes, length);
        kt_mutable_list_add(kt_literals, text);
        *slot = text;
    }
    return *slot;
}

/* ---- kotlin.test ----------------------------------------------------------------------------

   An assertion compares and renders its operands with THEIR `equals` and `toString`, which a
   program overrides, and one of those may raise. The raise is what the caller has to see: Kotlin's
   assertion never gets as far as its own `AssertionError`. `kt_throw` records into one slot, so
   raising that error after the operand's would overwrite it, and a `catch` for the operand's
   exception would miss. Each assertion therefore asks `kt_raised` after every call that reaches the
   program and returns at once when one did. */

/* Kotlin's own wording, which is what a failing assertion has to report: the caller's message
   first when there is one, then what was expected and what arrived. */
static KRef kt_assert_prefix(KRef message) {
    if (message == NULL) {
        return kt_string_utf8("", 0);
    }
    return kt_string_plus(message, kt_string_utf8(". ", 2));
}

static void kt_assert_fail(KRef text) {
    kt_throw(kt_throwable_new(&kt_type_assertion_error, text));
}

/* `assertFailsWith<T> { … }` when the block did not throw what it had to. `was` is the exception
   actually caught, or NULL when the block completed.

   The class is named by its descriptor, so it reads `kotlin.IllegalStateException` where kotlin-test
   on the JVM reads `class java.lang.IllegalStateException` — the same difference every other
   report on this target already carries, since these are Kotlin's classes and not the JVM's. */
void kt_assert_failed_to_throw(KRef message, const KType *expected, KRef was) {
    KRef text = kt_string_plus(kt_assert_prefix(message),
                               kt_string_utf8("Expected an exception of class ", 31));
    text = kt_string_plus(text, kt_string_utf8(expected->name, (kt_int)expected->name_length));
    text = kt_string_plus(text, kt_string_utf8(" to be thrown, but was ", 23));
    KRef outcome = was == NULL ? kt_string_utf8("completed successfully.", 23) : kt_to_string(was);
    if (kt_raised()) {
        return;
    }
    kt_assert_fail(kt_string_plus(text, outcome));
}

/* ---- `kotlin.Result` ------------------------------------------------------------------------- */

/* A failed `Result` holds `Result.Failure(exception)`: what `createFailure` makes and every
   reader of a `Result` tells apart from a successful value by its type. A successful `Result` is
   its value itself -- the class is a value class over `Any?` -- so this is the only object the
   runtime has to provide for it. */
typedef struct KResultFailure {
    KObjectHeader header;
    KRef exception;
} KResultFailure;

static const uint32_t kt_result_failure_offsets[] = {offsetof(KResultFailure, exception)};

static kt_boolean kt_result_failure_equals(KRef self, KRef other) {
    if (other == NULL || other->header.type != &kt_type_result_failure) {
        return false;
    }
    return kt_equals(((const KResultFailure *)self)->exception,
                     ((const KResultFailure *)other)->exception);
}

static kt_int kt_result_failure_hash_code(KRef self) {
    return kt_hash_code(((const KResultFailure *)self)->exception);
}

/* `Failure($exception)`, as the data the class prints. */
static KRef kt_result_failure_to_string(KRef self) {
    KRef text = kt_to_string(((const KResultFailure *)self)->exception);
    if (kt_raised()) {
        return NULL;
    }
    text = kt_string_plus(kt_string_utf8("Failure(", 8), text);
    return kt_string_plus(text, kt_string_utf8(")", 1));
}

static const kt_fn kt_result_failure_vtable[] = {(kt_fn)kt_result_failure_equals,
                                                 (kt_fn)kt_result_failure_hash_code,
                                                 (kt_fn)kt_result_failure_to_string};

const KType kt_type_result_failure = {KT_NAMED("kotlin.Result.", "Failure"),
                                      .instance_size = sizeof(KResultFailure),
                                      .reference_count = 1,
                                      .reference_offsets = kt_result_failure_offsets,
                                      .super = &kt_type_any,
                                      .vtable = kt_result_failure_vtable,
                                      .vtable_length = 3};

KRef kt_result_failure_new(KRef exception) {
    KResultFailure *failure =
        (KResultFailure *)kt_gc_allocate(&kt_type_result_failure, sizeof(KResultFailure));
    failure->exception = exception;
    return (KRef)failure;
}

KRef kt_result_failure_exception(KRef failure) {
    return ((const KResultFailure *)failure)->exception;
}

/* Both pointer classes store an address, which is not an object reference the collector traces. */
typedef struct KAddressBox {
    KObjectHeader header;
    uint64_t address;
} KAddressBox;

static kt_boolean kt_address_equals(KRef self, KRef other) {
    return other != NULL && self->header.type == other->header.type &&
           ((const KAddressBox *)self)->address == ((const KAddressBox *)other)->address;
}

static kt_int kt_address_hash_code(KRef self) {
    uint64_t address = ((const KAddressBox *)self)->address;
    return (kt_int)((uint32_t)address ^ (uint32_t)(address >> 32));
}

static KRef kt_address_to_string(KRef self) {
    const char digits[] = "0123456789abcdef";
    uint64_t address = ((const KAddressBox *)self)->address;
    const kt_boolean c_pointer = self->header.type == &kt_type_c_pointer;
    KByteArray *storage = kt_bytes_new(sizeof("CPointer(raw=0x0123456789abcdef)") - 1);
    char *text = kt_bytes_of(storage);
    const char *prefix = c_pointer ? "CPointer(raw=0x" : "0x";
    kt_int length = c_pointer ? sizeof("CPointer(raw=0x") - 1 : sizeof("0x") - 1;
    for (kt_int index = 0; index < length; ++index) {
        text[index] = prefix[index];
    }
    int shift = 60;
    while (shift > 0 && (address >> shift) == 0) {
        shift -= 4;
    }
    for (; shift >= 0; shift -= 4) {
        text[length++] = digits[(address >> shift) & 15];
    }
    if (c_pointer) {
        text[length++] = ')';
    }
    return kt_string_of((KRef)storage, text, length);
}

static const kt_fn kt_address_vtable[] = {(kt_fn)kt_address_equals,
                                          (kt_fn)kt_address_hash_code,
                                          (kt_fn)kt_address_to_string};

const KType kt_type_native_ptr = {KT_NAMED("kotlin.native.internal.", "NativePtr"),
                                  .instance_size = sizeof(KAddressBox),
                                  .super = &kt_type_any,
                                  .vtable = kt_address_vtable,
                                  .vtable_length = 3};

const KType kt_type_c_pointer = {KT_NAMED("kotlinx.cinterop.", "CPointer"),
                                  .instance_size = sizeof(KAddressBox),
                                  .super = &kt_type_any,
                                  .vtable = kt_address_vtable,
                                  .vtable_length = 3};

KRef kt_address_box(kt_long address, const KType *type) {
    KAddressBox *box = (KAddressBox *)kt_gc_allocate(type, sizeof(KAddressBox));
    box->address = (uint64_t)address;
    return (KRef)box;
}

kt_long kt_address_unbox(KRef box, const KType *type) {
    KRef checked = kt_cast_non_null(box, type);
    return kt_raised() ? 0 : (kt_long)((const KAddressBox *)checked)->address;
}

/* A `Result` where a position holds it as `Any` or a type parameter: a box of its own type around
   the value, so `is Result` and its `toString` answer as the class's. */
typedef struct KResultBox {
    KObjectHeader header;
    KRef value;
} KResultBox;

static const uint32_t kt_result_box_offsets[] = {offsetof(KResultBox, value)};

static kt_boolean kt_result_box_equals(KRef self, KRef other) {
    if (other == NULL || other->header.type != &kt_type_result) {
        return false;
    }
    return kt_equals(((const KResultBox *)self)->value, ((const KResultBox *)other)->value);
}

static kt_int kt_result_box_hash_code(KRef self) {
    return kt_hash_code(((const KResultBox *)self)->value);
}

/* `Success(value)` or the failure's own `Failure(exception)`. */
static KRef kt_result_box_to_string(KRef self) {
    KRef value = ((const KResultBox *)self)->value;
    if (value != NULL && value->header.type == &kt_type_result_failure) {
        return kt_to_string(value);
    }
    KRef text = kt_to_string(value);
    if (kt_raised()) {
        return NULL;
    }
    text = kt_string_plus(kt_string_utf8("Success(", 8), text);
    return kt_string_plus(text, kt_string_utf8(")", 1));
}

static const kt_fn kt_result_box_vtable[] = {(kt_fn)kt_result_box_equals,
                                             (kt_fn)kt_result_box_hash_code,
                                             (kt_fn)kt_result_box_to_string};

const KType kt_type_result = {KT_NAMED("kotlin.", "Result"),
                              .instance_size = sizeof(KResultBox),
                              .reference_count = 1,
                              .reference_offsets = kt_result_box_offsets,
                              .super = &kt_type_any,
                              .vtable = kt_result_box_vtable,
                              .vtable_length = 3};

KRef kt_result_box(KRef value) {
    KResultBox *box = (KResultBox *)kt_gc_allocate(&kt_type_result, sizeof(KResultBox));
    box->value = value;
    return (KRef)box;
}

KRef kt_result_unbox(KRef box) { return ((const KResultBox *)box)->value; }

/* kotlin-test's `checkResultIsFailure`: the exception a failed `result` holds when it is an
   instance of `expected`, and otherwise an assertion failure naming what happened instead. A NULL
   `expected` is the class-less overload `assertFails` reaches, which any exception satisfies. */
KRef kt_check_result_is_failure(KRef expected, KRef message, KRef result) {
    /* The class's own parameter is a `Result`, which a caller holding it generically passes boxed. */
    if (result != NULL && result->header.type == &kt_type_result) {
        result = kt_result_unbox(result);
    }
    KRef was = result != NULL && result->header.type == &kt_type_result_failure
                   ? ((const KResultFailure *)result)->exception
                   : NULL;
    if (expected == NULL) {
        if (was != NULL) {
            return was;
        }
        kt_assert_fail(kt_string_plus(
            kt_assert_prefix(message),
            kt_string_utf8("Expected an exception to be thrown, but was completed successfully.",
                           67)));
        return NULL;
    }
    const KType *type = kt_class_type(expected);
    if (was != NULL && kt_is_instance(was, type)) {
        return was;
    }
    kt_assert_failed_to_throw(message, type, was);
    return NULL;
}

/* The report `assertEquals` and `assertSame` share: `Expected <expected>, actual <actual>` and then
   `tail`, or NULL when rendering an operand raised. Built in pieces because rendering either
   operand may itself allocate, and the text so far has to stay reachable across that — the same
   reason `kt_list_to_string` is a loop over `kt_string_plus` rather than a render into one
   buffer. Each operand is rendered on its own before it joins the text, so a raise is seen before
   anything is built from what the rendering came back with. */
static KRef kt_assert_expected_actual(KRef expected, KRef actual, KRef message, KRef tail) {
    KRef text = kt_string_plus(kt_assert_prefix(message), kt_string_utf8("Expected <", 10));
    KRef rendered = kt_to_string(expected);
    if (kt_raised()) {
        return NULL;
    }
    text = kt_string_plus(text, rendered);
    text = kt_string_plus(text, kt_string_utf8(">, actual <", 11));
    rendered = kt_to_string(actual);
    if (kt_raised()) {
        return NULL;
    }
    text = kt_string_plus(text, rendered);
    return kt_string_plus(text, tail);
}

/* `actual == expected`: the ACTUAL operand's `equals`, which is the comparison kotlin-test's
   `DefaultAsserter` makes. */
void kt_assert_equals(KRef expected, KRef actual, KRef message) {
    kt_boolean equal = kt_equals(actual, expected);
    if (equal || kt_raised()) {
        return;
    }
    KRef text = kt_assert_expected_actual(expected, actual, message, kt_string_utf8(">.", 2));
    if (text == NULL) {
        return;
    }
    kt_assert_fail(text);
}

/* `assertSame`/`assertNotSame`: IDENTITY, which is the whole of what separates them from
   `assertEquals` — two strings with the same text are equal and are not the same object. Kotlin's
   own wording for each, `... is not same.` and `Expected not same as <x>.`, pinned against the
   reference toolchain by `assertion_wording`.

   Built in pieces for the reason `assertEquals` is: rendering either operand allocates, and the
   text so far has to stay reachable across that. */
void kt_assert_same(KRef expected, KRef actual, KRef message) {
    if (expected == actual) {
        return;
    }
    KRef text =
        kt_assert_expected_actual(expected, actual, message, kt_string_utf8("> is not same.", 14));
    if (text == NULL) {
        return;
    }
    kt_assert_fail(text);
}

void kt_assert_not_same(KRef illegal, KRef actual, KRef message) {
    if (illegal != actual) {
        return;
    }
    KRef text =
        kt_string_plus(kt_assert_prefix(message), kt_string_utf8("Expected not same as <", 22));
    KRef rendered = kt_to_string(actual);
    if (kt_raised()) {
        return;
    }
    text = kt_string_plus(text, rendered);
    kt_assert_fail(kt_string_plus(text, kt_string_utf8(">.", 2)));
}

/* `assertTrue`/`assertFalse`: the caller's message is the WHOLE report when there is one, and
   Kotlin's own text only stands in for a missing one -- kotlin-test passes `message ?: "Expected
   value to be true."` to its asserter, with no prefix joined on. */
void kt_assert_true(kt_boolean actual, KRef message) {
    if (actual) {
        return;
    }
    kt_assert_fail(message != NULL ? message : kt_string_utf8("Expected value to be true.", 26));
}

void kt_assert_false(kt_boolean actual, KRef message) {
    if (!actual) {
        return;
    }
    kt_assert_fail(message != NULL ? message : kt_string_utf8("Expected value to be false.", 27));
}

/* ---- callable references ----------------------------------------------------------------- */

/* The receiver a bound reference bound, or NULL for an unbound one. The descriptor says WHERE it
   is rather than this inferring it: a reference to a local function carries that function's
   ordinary captures as reference fields too, so the first of them is only the receiver when there
   are no captures — which is exactly the case this used to be restricted to. */
static KRef kt_reference_receiver(KRef self) {
    const KType *type = self->header.type;
    if (type->reference_receiver_offset == 0) {
        return NULL;
    }
    return *(KRef *)((uint8_t *)self + type->reference_receiver_offset);
}

kt_boolean kt_reference_equals(KRef self, KRef other) {
    /* Kotlin/Native's `KFunctionImpl.equals` compares the declaration and asks the receiver even
       for the reference itself, so a receiver whose `equals` answers false makes a reference
       unequal to itself. The JVM's `FunctionReference.equals` answers identity first. */
    if (self == other && !kt_library_quirk(KT_LIBRARY_REFERENCE_EQUALITY_ASKS_RECEIVER)) {
        return true;
    }
    if (other == NULL) {
        return false;
    }
    const void *mine = self->header.type->reference_target;
    /* An ordinary object's descriptor has none, so it is never equal to a reference — and neither
       is a reference to a DIFFERENT declaration, or a bound one to an unbound one. */
    if (mine == NULL || mine != other->header.type->reference_target) {
        return false;
    }
    const KType *type = self->header.type;
    if (type->reference_context_count != other->header.type->reference_context_count) {
        return false;
    }
    for (uint32_t index = 0; index < type->reference_context_count; index++) {
        KRef mine_context = *(KRef *)((uint8_t *)self + type->reference_context_offsets[index]);
        KRef other_context =
            *(KRef *)((uint8_t *)other + other->header.type->reference_context_offsets[index]);
        if (!kt_equals(mine_context, other_context)) {
            return false;
        }
        if (kt_raised()) {
            return false;
        }
    }
    return kt_equals(kt_reference_receiver(self), kt_reference_receiver(other));
}

static uint32_t reference_declaration_hash(KRef self) {
    return (uint32_t)(uintptr_t)self->header.type->reference_target;
}

kt_int kt_reference_declaration_hash_code(KRef self) {
    return (kt_int)reference_declaration_hash(self);
}

kt_int kt_reference_hash_code(KRef self) {
    /* Equal references must hash alike, so the hash is built from exactly what equality reads. The
       arithmetic is on the unsigned ring, where it wraps as Kotlin's `Int` does: a code address
       times 31 leaves the signed range for nearly every address, and signed overflow is undefined
       in C, which would leave two equal references free to hash differently. */
    uint32_t hash = reference_declaration_hash(self);
    const KType *type = self->header.type;
    for (uint32_t index = 0; index < type->reference_context_count; index++) {
        KRef context = *(KRef *)((uint8_t *)self + type->reference_context_offsets[index]);
        kt_int context_hash = context == NULL ? 0 : kt_hash_code(context);
        if (kt_raised()) {
            return 0;
        }
        hash = 31u * hash + (uint32_t)context_hash;
    }
    KRef receiver = kt_reference_receiver(self);
    if (receiver != NULL) {
        /* The receiver's `hashCode` is the program's, and one that raised answered nothing to
           combine: the caller's check propagates the raise and never reads this answer. */
        kt_int receiver_hash = kt_hash_code(receiver);
        if (kt_raised()) {
            return 0;
        }
        hash = 31u * hash + (uint32_t)receiver_hash;
    }
    return (kt_int)hash;
}

/* The exception in flight, or NULL.

   One slot, because one thread: a throw stores here and every call site that could observe it
   loads here. It is a GC root — the exception is unreachable from any frame between the throw and
   the `catch` that names it, and registering the slot is what keeps it alive across the
   allocations a `finally` or a handler's own code may perform along the way.

   The collector marks the running thread's slot itself, so nothing registers it as a root.

   The slot is EXPORTED because generated code reads it directly rather than through a call. That
   is not a micro-optimization: a call clobbers the caller-saved registers, so putting one after
   every call doubles what a frame must keep alive across a call boundary, and the frames grow.
   A 100,000-deep recursion in the corpus overflowed its stack on exactly that. A load and a
   perfectly predicted branch per call that can throw is the whole price of this design. */
KRef kt_pending;

/* `throw e`: record it and RETURN. The caller's next act is the check below, which is what turns
   the return into propagation. Not unwind tables, because this target has no unwinder: it would
   need emitted unwind information, a linker placing `.eh_frame` and a CFI interpreter in the
   runtime before a single `try` ran. Not `setjmp`, because it returns twice and the code generator
   cannot express that, so a value kept in a register across a `try` would be stale after the jump.
   A pending slot is ordinary control flow, identical on every architecture. */
void kt_throw(KRef thrown) {
    KT_PENDING = thrown;
}

/* The in-flight exception, for the check a call site makes and for the clause that matches it. */
KRef kt_pending_exception(void) { return KT_PENDING; }

void kt_wrap_initialization_failure(void) {
    KRef cause = kt_pending_exception();
    if (cause != NULL && !kt_is_instance(cause, &kt_type_error)) {
        kt_throw(kt_throwable_new_with_cause(&kt_type_exception_in_initializer_error, NULL, cause));
    }
}

void kt_throw_failed_initialization(KRef message) {
    kt_throw(kt_throwable_new(&kt_type_no_class_def_found_error, message));
}

/* The pre-2.5 Kotlin/Native wrapper is also used for a failed class or singleton. */
void kt_throw_legacy_initializer_failure(kt_boolean first_attempt) {
    KRef cause = first_attempt ? kt_pending_exception() : NULL;
    static const char message[] = "There was an error during file or class initialization";
    kt_throw(kt_throwable_new_with_cause(&kt_type_file_failed_to_initialize,
                                        kt_string_utf8(message, (kt_int)(sizeof(message) - 1)), cause));
}

/* A file initializer propagates an Error directly, on both Native protocols. */
void kt_wrap_legacy_file_initialization_failure(void) {
    KRef cause = kt_pending_exception();
    if (cause != NULL && !kt_is_instance(cause, &kt_type_error)) {
        kt_throw_legacy_initializer_failure(true);
    }
}

/* A `catch` clause took it: nothing is in flight any more. */
void kt_clear_pending(void) { KT_PENDING = NULL; }

/* Nothing handled it. Kotlin ends the program, reporting the exception on stderr; 134 is the code
   this target uses for every abnormal end. Called once, where the generated entry has run the
   program's `main` and is about to treat its answer as an answer.

   The report renders the exception with its own `toString`, which the program may override, so the
   slot is EMPTIED first: generated code checks the slot after every call it makes, and a
   `toString` entered with the uncaught exception still there would take it for its own raise after
   its first call and come back with nothing. The exception stays reachable from `uncaught`, a
   local, across whatever the rendering allocates.

   A `toString` that raises leaves no text to print and no caller to propagate to. The JVM's
   answer, which this one copies, is the report's opening and then a line naming the class of the
   exception the `toString` raised; the class is read from its descriptor, which runs no program
   code. */
void kt_check_uncaught(void) { kt_report_uncaught("main", 4); }

static void kt_write_uncaught_exception(KRef thrown, const char *thread, size_t thread_length) {
    kt_int length = 0;
    KRef storage = NULL;
    const char *bytes = kt_render(thrown, &length, &storage);
    if (kt_raised()) {
        const KType *raised = KT_PENDING->header.type;
        kt_sys_write(2, "\nException: ", 12);
        kt_sys_write(2, raised->name, raised->name_length);
        kt_sys_write(2, " thrown from the UncaughtExceptionHandler in thread \"", 53);
        kt_sys_write(2, thread, thread_length);
        kt_sys_write(2, "\"\n", 2);
        kt_sys_exit(134);
    }
    kt_sys_write(2, bytes, (size_t)length);
    kt_sys_write(2, "\n", 1);
}

/* Write `thrown` and its causes on stderr, under `header` (the text before the exception).
   `thread` is the name of the thread that reports it, which the report names where a `toString`
   raises. The one report of an exception nothing handled. */
static void kt_write_report(KRef thrown, const char *header, size_t header_length,
                            const char *thread, size_t thread_length) {
    kt_sys_write(2, header, header_length);
    kt_write_uncaught_exception(thrown, thread, thread_length);
    for (KRef cause = kt_throwable_cause(thrown); cause != NULL; cause = kt_throwable_cause(cause)) {
        kt_sys_write(2, "Caused by: ", 11);
        kt_write_uncaught_exception(cause, thread, thread_length);
    }
}

/* Report `thrown` and end the process with status 134. */
static void kt_report_and_terminate(KRef thrown, const char *header, size_t header_length,
                                    const char *thread, size_t thread_length) {
    kt_write_report(thrown, header, header_length, thread, thread_length);
    kt_sys_exit(134);
}

void kt_report_unhandled(KRef thrown) {
    char name[20];
    size_t length = kt_current_thread_name(name);
    kt_write_report(thrown, "Uncaught Kotlin exception: ", 27, name, length);
}

void kt_report_uncaught(const char *thread, size_t thread_length) {
    if (KT_PENDING == NULL) {
        return;
    }
    KRef uncaught = KT_PENDING;
    kt_clear_pending();
    kt_sys_write(2, "Exception in thread \"", 21);
    kt_sys_write(2, thread, thread_length);
    kt_sys_write(2, "\" ", 2);
    kt_report_and_terminate(uncaught, "", 0, thread, thread_length);
}

/* The standard library's `@ExportForCppRuntime("Kotlin_runUnhandledExceptionHook")`: it runs the
   hook `setUnhandledExceptionHook` installed on the exception, and raises the exception itself
   when no hook is installed. A program that never reaches the library's export has no hook to
   run, so this default does what the library's does with none. */
__attribute__((weak)) void Kotlin_runUnhandledExceptionHook(KRef thrown) { kt_throw(thrown); }

/* `kotlin.native.processUnhandledException(throwable)`, which the standard library binds to
   `@GCUnsafeCall("Kotlin_processUnhandledException")`. Kotlin/Native's runtime runs the program's
   unhandled exception hook on `thrown`; an exception the hook raises, which is `thrown` itself when
   there is no hook, is reported on stderr as Kotlin/Native's default does, and ends the program as
   `terminateWithUnhandledException` does. A hook that returns has processed the exception, and the
   program carries on. */
void Kotlin_processUnhandledException(KRef thrown) {
    Kotlin_runUnhandledExceptionHook(thrown);
    if (KT_PENDING == NULL) {
        return;
    }
    KRef raised = KT_PENDING;
    kt_clear_pending();
    char name[20];
    size_t length = kt_current_thread_name(name);
    kt_report_and_terminate(raised, "Uncaught Kotlin exception: ", 27, name, length);
}

/* An exception left a function that C called: no Kotlin frame stands above it to catch the raise,
   so the process ends with the report Kotlin/Native writes for it and the abort status. */
void kt_end_on_uncaught_callback(void) {
    if (kt_pending == NULL) {
        return;
    }
    KRef uncaught = kt_pending;
    kt_clear_pending();
    kt_sys_write(2, "Uncaught Kotlin exception: ", 27);
    kt_write_uncaught_exception(uncaught, "main", 4);
    kt_sys_exit(134);
}

/* ---- kotlin.io ----------------------------------------------------------------------------- */

/* `print`/`println`. Kotlin renders the value before it writes a byte, and a `toString` of the
   program's that raises ends the call there: nothing is written, not even the `null` the renderer
   falls back to or the newline after it, and the caller's check propagates the raise. */
static void kt_emit(KRef value, bool newline) {
    kt_int length = 0;
    KRef storage = NULL;
    const char *bytes = kt_render(value, &length, &storage);
    if (kt_raised()) {
        return;
    }
    kt_sys_write(1, bytes, (size_t)length);
    if (newline) {
        kt_sys_write(1, "\n", 1);
    }
}

/* The standard library's `printlnToStdErr(message)`, which `Throwable.printStackTrace` writes each
   line of its report through. Same rendering as `println`, to the error stream. */
void Kotlin_io_Console_printlnToStdErr(KRef message) {
    kt_int length = 0;
    KRef storage = NULL;
    const char *bytes = kt_render(message, &length, &storage);
    if (kt_raised()) {
        return;
    }
    kt_sys_write(2, bytes, (size_t)length);
    kt_sys_write(2, "\n", 1);
}

#define KT_CONSOLE(suffix, type, boxer)                                                            \
    void kt_print_##suffix(type value) { kt_emit(boxer(value), false); }                           \
    void kt_println_##suffix(type value) { kt_emit(boxer(value), true); }

static KRef kt_identity(KRef value) { return value; }

KT_CONSOLE(any, KRef, kt_identity)
KT_CONSOLE(byte, kt_byte, kt_box_byte)
KT_CONSOLE(short, kt_short, kt_box_short)
KT_CONSOLE(int, kt_int, kt_box_int)
KT_CONSOLE(long, kt_long, kt_box_long)
KT_CONSOLE(char, kt_char, kt_box_char)
KT_CONSOLE(boolean, kt_boolean, kt_box_boolean)
KT_CONSOLE(float, kt_float, kt_box_float)
KT_CONSOLE(double, kt_double, kt_box_double)
/* The unsigned four box through their OWN descriptor, which is what `kt_render` reads to print the
   value rather than the signed number sharing its bits. */
KT_CONSOLE(ubyte, kt_byte, kt_box_ubyte)
KT_CONSOLE(ushort, kt_short, kt_box_ushort)
KT_CONSOLE(uint, kt_int, kt_box_uint)
KT_CONSOLE(ulong, kt_long, kt_box_ulong)

#undef KT_CONSOLE

void kt_println_unit(void) { kt_sys_write(1, "\n", 1); }

/* ---- C strings ------------------------------------------------------------------------------ */

/* The length of the well-formed UTF-8 sequence starting at `bytes[0]`, or 0 when the bytes there do
   not start one: a stray continuation byte, an overlong form, a surrogate, a code point above
   U+10FFFF, or a sequence the terminator cuts short. The second byte's range is what the Unicode
   standard narrows for the lead bytes `E0`, `ED`, `F0` and `F4`. */
static kt_int kt_utf8_sequence_length(const unsigned char *bytes) {
    unsigned char lead = bytes[0];
    if (lead < 0x80) {
        return 1;
    }
    kt_int length;
    unsigned char low = 0x80;
    unsigned char high = 0xBF;
    if (lead >= 0xC2 && lead <= 0xDF) {
        length = 2;
    } else if (lead >= 0xE0 && lead <= 0xEF) {
        length = 3;
        if (lead == 0xE0) {
            low = 0xA0;
        } else if (lead == 0xED) {
            high = 0x9F;
        }
    } else if (lead >= 0xF0 && lead <= 0xF4) {
        length = 4;
        if (lead == 0xF0) {
            low = 0x90;
        } else if (lead == 0xF4) {
            high = 0x8F;
        }
    } else {
        return 0;
    }
    if (bytes[1] < low || bytes[1] > high) {
        return 0;
    }
    for (kt_int index = 2; index < length; index++) {
        if (bytes[index] < 0x80 || bytes[index] > 0xBF) {
            return 0;
        }
    }
    return length;
}

/* `kotlinx.cinterop.malloc` and `cfree`, which the standard library declares `external` with
   `@GCUnsafeCall("Kotlin_interop_malloc")` and `@GCUnsafeCall("Kotlin_interop_free")`: native
   memory outside the collector's heap, as `nativeHeap` and `memScoped` allocate it. Each block is its
   own anonymous mapping, zero-filled. The mapping's base and length sit in the 16 bytes before the
   address handed out, which is aligned to `align` (a power of two, at least 16). */
typedef struct KInteropBlock {
    void *base;
    size_t length;
} KInteropBlock;

void *Kotlin_interop_malloc(long size, int align) {
    if (size < 0) {
        return NULL;
    }
    size_t alignment = align < 16 ? 16u : (size_t)align;
    /* A request the address space cannot hold has no block; the caller raises OutOfMemoryError. */
    if ((size_t)size > ((size_t)1 << 46)) {
        return NULL;
    }
    size_t length = alignment + (size_t)size;
    char *base = (char *)kt_map(length);
    char *address = base + alignment;
    KInteropBlock *block = (KInteropBlock *)(address - sizeof(KInteropBlock));
    block->base = base;
    block->length = length;
    return address;
}

void Kotlin_interop_free(void *address) {
    if (address == NULL) {
        return;
    }
    KInteropBlock *block = (KInteropBlock *)((char *)address - sizeof(KInteropBlock));
    kt_unmap(block->base, block->length);
}

/* A string's text as a C string for the length of one C call: a NUL-terminated copy of its UTF-8
   bytes in interop memory, or NULL for a null string. The caller releases it with
   `Kotlin_interop_free` once the call returns. */
void *kt_string_to_c(KRef text) {
    if (text == NULL) {
        return NULL;
    }
    kt_int length = text->as.string.byte_length;
    char *copy = (char *)Kotlin_interop_malloc((long)length + 1, 1);
    if (length > 0) {
        memcpy(copy, text->as.string.bytes, (size_t)length);
    }
    copy[length] = 0;
    return copy;
}

/* `kotlinx.cinterop.pin()` and `usePinned`, which the standard library implements over the
   `external` `@GCUnsafeCall("Kotlin_Interop_pinnable")` identity and the per-array
   `Kotlin_Arrays_get<T>ArrayAddressOfElement` entries. The collector never moves an object, so a
   pinned object is one whose `Pinned` holder keeps it reachable, and its element address stays
   valid for that long. An index may equal the length, as `addressOf(size)` is the end address. */
KRef Kotlin_Interop_pinnable(KRef object) {
    return object;
}

static void *kt_array_address_of(KRef array, kt_int index, kt_int element_size) {
    KArray *storage = (KArray *)kt_array_storage(array);
    if (index < 0 || index > storage->length) {
        kt_index_out_of_bounds(index, storage->length);
        return NULL;
    }
    return (char *)(storage + 1) + (size_t)index * (size_t)element_size;
}

void *Kotlin_Arrays_getByteArrayAddressOfElement(KRef array, kt_int index) {
    return kt_array_address_of(array, index, 1);
}

void *Kotlin_Arrays_getCharArrayAddressOfElement(KRef array, kt_int index) {
    return kt_array_address_of(array, index, 2);
}

void *Kotlin_Arrays_getShortArrayAddressOfElement(KRef array, kt_int index) {
    return kt_array_address_of(array, index, 2);
}

void *Kotlin_Arrays_getIntArrayAddressOfElement(KRef array, kt_int index) {
    return kt_array_address_of(array, index, 4);
}

void *Kotlin_Arrays_getLongArrayAddressOfElement(KRef array, kt_int index) {
    return kt_array_address_of(array, index, 8);
}

void *Kotlin_Arrays_getFloatArrayAddressOfElement(KRef array, kt_int index) {
    return kt_array_address_of(array, index, 4);
}

void *Kotlin_Arrays_getDoubleArrayAddressOfElement(KRef array, kt_int index) {
    return kt_array_address_of(array, index, 8);
}

/* `CPointer<ByteVar>.toKStringFromUtf8Impl()`, which the standard library declares `external` with
   `@GCUnsafeCall("Kotlin_CString_toKStringFromUtf8Impl")`: the zero-terminated UTF-8 text at an
   address, as a `String` of its own. The bytes are copied, because the C string is not the
   collector's to keep alive, and each ill-formed byte becomes U+FFFD as Kotlin decodes it. */
KRef Kotlin_CString_toKStringFromUtf8Impl(const char *text) {
    const unsigned char *bytes = (const unsigned char *)text;
    kt_int length = 0;
    while (bytes[length] != 0) {
        length++;
    }
    KByteArray *buffer = kt_bytes_new(length * 3);
    char *out = kt_bytes_of(buffer);
    kt_int written = 0;
    kt_int read = 0;
    while (read < length) {
        kt_int sequence = kt_utf8_sequence_length(bytes + read);
        if (sequence == 0) {
            out[written++] = (char)0xEF;
            out[written++] = (char)0xBF;
            out[written++] = (char)0xBD;
            read++;
            continue;
        }
        for (kt_int index = 0; index < sequence; index++) {
            out[written++] = (char)bytes[read + index];
        }
        read += sequence;
    }
    return kt_string_of((KRef)buffer, out, written);
}
