/* Kotlin/Native 2.4.21 `intBitsToFloat` and `longBitsToDouble` (`@GCUnsafeCall` externals of the
   hex-string parser), verified against exact IEEE-754 bit patterns. */
#include "krusty_rt.h"
#include "krusty_sys.h"

#include <stdint.h>

typedef struct {
    kt_int bits;
    uint32_t expected;
} FloatBitsCase;

typedef struct {
    kt_long bits;
    uint64_t expected;
} DoubleBitsCase;

static const FloatBitsCase float_cases[] = {
    {0, 0x00000000u},
    {(kt_int)0x3F800000, 0x3F800000u},   /* 1.0f */
    {(kt_int)0xC0200000, 0xC0200000u},   /* -2.5f */
    {(kt_int)0x7F800000, 0x7F800000u},   /* +Infinity */
    {(kt_int)0x7FC00001, 0x7FC00001u},   /* a NaN payload survives */
    {(kt_int)0x80000000, 0x80000000u},   /* -0.0f */
    {1, 0x00000001u},                    /* min subnormal */
};

static const DoubleBitsCase double_cases[] = {
    {0, 0x0000000000000000ull},
    {(kt_long)0x3FF0000000000000ull, 0x3FF0000000000000ull},  /* 1.0 */
    {(kt_long)0xC004000000000000ull, 0xC004000000000000ull},  /* -2.5 */
    {(kt_long)0x7FF0000000000000ull, 0x7FF0000000000000ull},  /* +Infinity */
    {(kt_long)0x7FF8000000000001ull, 0x7FF8000000000001ull},  /* a NaN payload survives */
    {(kt_long)0x8000000000000000ull, 0x8000000000000000ull},  /* -0.0 */
    {1, 0x0000000000000001ull},                               /* min subnormal */
};

static uint64_t bits_of_double(kt_double value) {
    union { kt_double value; uint64_t bits; } pun = {value};
    return pun.bits;
}

static uint32_t bits_of_float(kt_float value) {
    union { kt_float value; uint32_t bits; } pun = {value};
    return pun.bits;
}

void kt_program_entry(void) {
    for (unsigned i = 0; i < sizeof float_cases / sizeof float_cases[0]; i++) {
        if (bits_of_float(Kotlin_native_int_bits_to_float(float_cases[i].bits)) != float_cases[i].expected) {
            KT_SYS_FAIL("intBitsToFloat changed the bits\n");
        }
    }
    for (unsigned i = 0; i < sizeof double_cases / sizeof double_cases[0]; i++) {
        if (bits_of_double(Kotlin_native_long_bits_to_double(double_cases[i].bits)) != double_cases[i].expected) {
            KT_SYS_FAIL("longBitsToDouble changed the bits\n");
        }
    }
    kt_sys_write(1, "OK\n", 3);
}
