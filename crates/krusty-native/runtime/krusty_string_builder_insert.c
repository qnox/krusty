/* `StringBuilder.insert(index, value)`, built from the builder's own cut and append so that an index
   between the halves of a surrogate pair behaves as Kotlin's does: the cut keeps the high half, the
   inserted text follows it, and the tail starts with the low half. */
#include "krusty_internal.h"

/* The text at an index the caller checked lies within the builder. */
static KRef kt_string_builder_insert_text(KRef self, kt_int index, KRef text) {
    /* Both strings stay in locals across the calls that allocate. */
    KRef tail = kt_string_substring_from(self, index);
    kt_string_builder_set_length(self, index);
    (void)kt_string_builder_append(self, text);
    (void)kt_string_builder_append(self, tail);
    return self;
}

/* The value renders before the index is checked, as kotlinc's `insert(index, Any?)` is
   `insert(index, value.toString())`: a `toString` that records an effect or throws does so even
   for an index outside the builder. */
KRef kt_string_builder_insert(KRef self, kt_int index, KRef value) {
    KRef text = kt_to_string(value);
    if (kt_pending_exception() != NULL) {
        return self;
    }
    kt_int units = kt_string_length(self);
    if (index < 0 || index > units) {
        kt_index_out_of_bounds(index, units);
        return self;
    }
    return kt_string_builder_insert_text(self, index, text);
}

/* `insert(index, chars)`: the characters a `CharArray` holds, converted before the index check. */
KRef kt_string_builder_insert_chars(KRef self, kt_int index, KRef chars) {
    KRef text = kt_string_from_char_array(chars, 0, kt_length_of(chars));
    kt_int units = kt_string_length(self);
    if (index < 0 || index > units) {
        kt_index_out_of_bounds(index, units);
        return self;
    }
    return kt_string_builder_insert_text(self, index, text);
}

/* `deleteAt(index)`: the UTF-16 unit at `index` removed, answering the builder. An index outside
   `0 until length` raises with the builder unchanged. The tail is cut and put back as `insert`
   does, so an index on the high half of a pair leaves its low half as the lone unit it becomes. */
KRef kt_string_builder_delete_at(KRef self, kt_int index) {
    kt_int units = kt_string_length(self);
    if (index < 0 || index >= units) {
        kt_index_out_of_bounds(index, units);
        return self;
    }
    KRef tail = kt_string_substring_from(self, index + 1);
    kt_string_builder_set_length(self, index);
    (void)kt_string_builder_append(self, tail);
    return self;
}
