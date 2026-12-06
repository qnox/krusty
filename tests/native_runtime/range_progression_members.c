/* Integral ranges and progressions share runtime storage. Their virtual members must match
   the selected Kotlin release for non-empty and empty ranges, including wide unsigned bounds.
   The harness compares these answers with the executable Kotlin fixture. */
#include "transcript.h"

/* The three `kotlin.Any` members, through the table the way a virtual call reaches them. */
static void say_equals(KRef self, KRef other) {
    const KType *type = type_of(self);
    say_bool(((kt_boolean(*)(KRef, KRef))type->vtable[KT_SLOT_EQUALS])(self, other));
}

static void say_hash_code(KRef self) {
    const KType *type = type_of(self);
    say_long(((kt_int(*)(KRef))type->vtable[KT_SLOT_HASH_CODE])(self));
}

static void say_rendering(KRef self) {
    const KType *type = type_of(self);
    say_text(((KRef(*)(KRef))type->vtable[KT_SLOT_TO_STRING])(self));
}

void kt_program_entry(void) {
    DRIVER_BEGIN();

    KRef one_to_ten = kt_int_range(1, 10);
    KRef odd = kt_range_step(one_to_ten, 2);
    KRef ten_down = kt_int_range_down_to(10, 1);
    KRef ten_to_one = kt_int_range(10, 1);

    /* `toString`: a range is its bounds, a progression names its step, and a descending one is
       written the way it was built. */
    KRef rendered[] = {
        one_to_ten,
        odd,
        ten_down,
        kt_range_step(kt_int_range(1, 3), 1),
        kt_range_reversed(kt_range_step(kt_int_range(1, 9), 3)),
        kt_range_step(kt_long_range_down_to(5, 1), 2),
        kt_range_step(kt_char_range('a', 'e'), 2),
        kt_char_range_down_to('e', 'a'),
    };
    for (unsigned at = 0; at < sizeof(rendered) / sizeof(rendered[0]); at++) {
        say(at == 0 ? "" : " | ");
        say_rendering(rendered[at]);
    }
    say("\n");

    /* Compare equal and unequal walks, in both receiver directions where the classes differ. */
    say_equals(ten_down, ten_to_one);
    say(" ");
    say_equals(ten_to_one, ten_down);
    say(" ");
    say_equals(kt_range_step(kt_int_range(1, 9), 2), kt_range_step(kt_int_range(1, 9), 4));
    say(" ");
    say_equals(odd, kt_range_step(kt_int_range(1, 9), 2));
    say("\n");
    say_equals(kt_range_step(kt_int_range(1, 3), 1), kt_int_range(1, 3));
    say(" ");
    say_equals(kt_int_range(1, 3), kt_range_step(kt_int_range(1, 3), 1));
    say(" ");
    say_equals(kt_int_range_down_to(1, 10), kt_int_range(5, 1));
    say(" ");
    say_equals(kt_int_range(5, 1), kt_int_range_down_to(1, 10));
    say(" ");
    say_equals(kt_int_range(1, 3), kt_int_range(1, 3));
    say("\n");

    /* Hash non-empty and empty walks with different steps and element types. */
    KRef hashed[] = {
        one_to_ten,
        odd,
        ten_down,
        kt_range_step(kt_long_range_down_to(5, 1), 2),
        kt_range_step(kt_char_range('a', 'e'), 2),
        kt_int_range_down_to(1, 10),
    };
    for (unsigned at = 0; at < sizeof(hashed) / sizeof(hashed[0]); at++) {
        say(at == 0 ? "" : " ");
        say_hash_code(hashed[at]);
    }
    say("\n");

    KRef ranges[] = {kt_int_range(1, 5), kt_long_range(4294967300LL, 4294967304LL),
                     kt_char_range('a', 'e'), kt_uint_range((kt_int)4000000000U, (kt_int)4000000004U),
                     kt_ulong_range(INT64_MIN, INT64_MIN + 4)};
    KRef empty_ranges[] = {kt_int_range(5, 1), kt_long_range(5, 1), kt_char_range('e', 'a'),
                           kt_uint_range(5, 1), kt_ulong_range(5, 1)};
    KRef empty_progressions[] = {kt_int_range_down_to(1, 5), kt_long_range_down_to(1, 5),
                                 kt_char_range_down_to('a', 'e'), kt_uint_range_down_to(1, 5),
                                 kt_ulong_range_down_to(1, 5)};
    for (unsigned at = 0; at < sizeof(ranges) / sizeof(ranges[0]); at++) {
        KRef range = ranges[at];
        KRef one = kt_range_step(range, 1);
        KRef two = kt_range_step(range, 2);
        say_equals(range, one);
        say(" ");
        say_equals(one, range);
        say(" ");
        say_equals(range, two);
        say(" ");
        say_equals(empty_ranges[at], empty_progressions[at]);
        say(" ");
        say_equals(empty_progressions[at], empty_ranges[at]);
        say(" ");
        say_hash_code(range);
        say(" ");
        say_hash_code(one);
        say(" ");
        say_hash_code(empty_ranges[at]);
        say(" ");
        say_hash_code(empty_progressions[at]);
        say("\n");
    }

    CHECK(kt_pending_exception() == NULL, "a progression member raised\n");
    kt_sys_write(1, "OK\n", 3);
}
