/* The canonical decomposition `kotlin.text.regex` asks of its platform: `decomposeCodePoint`,
   `decomposeString`, `getDecompositionInternal` and the single-code-point query agree with
   `java.text.Normalizer`'s NFD for every non-Hangul BMP code point and a few supplementary ones
   (a Hangul syllable is decomposed by the regex engine itself, so the runtime answers it as no
   decomposition). The combining class has no Kotlin counterpart outside the regex engine, so known
   values are checked here instead.

   The driver prints one line per code point that decomposes, and the harness compares them with
   what `regex_decomposition.kt` builds from `Normalizer`. */
#include "transcript.h"

static void say_code_points(const kt_int *code_points, kt_int length) {
    for (kt_int at = 0; at < length; at++) {
        if (at != 0) {
            say(" ");
        }
        say_long(code_points[at]);
    }
}

static const kt_int *elements_of(KRef array) {
    return (const kt_int *)((const unsigned char *)array + sizeof(KArray));
}

static void say_decomposition_of(kt_int code_point, KRef scratch) {
    kt_int length = kt_regex_decompose_code_point(code_point, scratch, 0);
    KRef direct = kt_regex_decomposition(code_point);
    kt_boolean single = kt_regex_has_single_codepoint_decomposition(code_point);
    if (length == 1 && elements_of(scratch)[0] == code_point) {
        CHECK(direct == NULL && !single, "a code point without a decomposition claimed one\n");
        return;
    }
    CHECK(direct != NULL && ((const KArray *)direct)->length == length,
          "the decomposition array disagrees with decomposeCodePoint\n");
    for (kt_int at = 0; at < length; at++) {
        CHECK(elements_of(direct)[at] == elements_of(scratch)[at],
              "the decomposition array differs from decomposeCodePoint\n");
    }
    CHECK(single == (length == 1), "the single-code-point query disagrees with the length\n");
    say_long(code_point);
    say(": ");
    say_code_points(elements_of(scratch), length);
    say(single ? " single\n" : "\n");
}

void kt_program_entry(void) {
    DRIVER_BEGIN();
    KRef scratch = kt_array_new(&kt_type_int_array, 32);
    CHECK(scratch != NULL, "allocating the scratch array failed\n");
    for (kt_int code_point = 0; code_point <= 0xFFFF; code_point++) {
        if ((code_point >= 0xD800 && code_point <= 0xDFFF) ||
            (code_point >= 0xAC00 && code_point <= 0xD7A3)) {
            continue;
        }
        say_decomposition_of(code_point, scratch);
    }
    static const kt_int supplementary[] = {0x1D15E, 0x1D1BF, 0x2F800, 0x2FA1D};
    for (unsigned at = 0; at < sizeof(supplementary) / sizeof(supplementary[0]); at++) {
        say_decomposition_of(supplementary[at], scratch);
    }

    /* A string decomposes code point by code point, into the array at the running length. */
    KRef input = kt_array_new(&kt_type_int_array, 3);
    KRef output = kt_array_new(&kt_type_int_array, 12);
    CHECK(input != NULL && output != NULL, "allocating the arrays failed\n");
    kt_int *input_elements = (kt_int *)((unsigned char *)input + sizeof(KArray));
    input_elements[0] = 0x1E69;
    input_elements[1] = 'a';
    input_elements[2] = 0x212B;
    kt_int total = kt_regex_decompose_string(input, 3, output);
    say("string: ");
    say_code_points(elements_of(output), total);
    say("\n");

    /* The combining class: known values. */
    CHECK(kt_regex_canonical_class('a') == 0, "a letter has combining class 0\n");
    CHECK(kt_regex_canonical_class(0x0300) == 230, "U+0300 is above, class 230\n");
    CHECK(kt_regex_canonical_class(0x0316) == 220, "U+0316 is below, class 220\n");
    CHECK(kt_regex_canonical_class(0x0345) == 240, "U+0345 is class 240\n");
    CHECK(kt_regex_canonical_class(0x05B0) == 10, "U+05B0 is class 10\n");
    CHECK(kt_regex_canonical_class(0x10FFFF) == 0, "the last code point has class 0\n");
    kt_sys_write(1, "OK\n", 3);
}
