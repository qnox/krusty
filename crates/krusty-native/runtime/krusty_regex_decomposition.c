/* krusty native runtime: the canonical decomposition `kotlin.text.regex` asks of its platform.

   Kotlin/Native backs these five stdlib `external` functions with tables of its own; the tables
   here are generated (`krusty_regex_decomposition_data.c`). */
#include "krusty_internal.h"
#include "krusty_rt.h"

static kt_int *kt_int_elements(KRef array) {
    return (kt_int *)((unsigned char *)(KArray *)array + sizeof(KArray));
}

kt_int kt_regex_canonical_class(kt_int code_point) {
    kt_int low = 0;
    kt_int high = kt_combining_class_range_count - 1;
    while (low <= high) {
        kt_int middle = low + (high - low) / 2;
        const KtCombiningClassRange *range = &kt_combining_class_ranges[middle];
        if (code_point < range->first) {
            high = middle - 1;
        } else if (code_point > range->last) {
            low = middle + 1;
        } else {
            return range->combining_class;
        }
    }
    return 0;
}

static const KtDecompositionEntry *kt_decomposition_of(kt_int code_point) {
    kt_int low = 0;
    kt_int high = kt_decomposition_entry_count - 1;
    while (low <= high) {
        kt_int middle = low + (high - low) / 2;
        const KtDecompositionEntry *entry = &kt_decomposition_entries[middle];
        if (code_point < entry->code_point) {
            high = middle - 1;
        } else if (code_point > entry->code_point) {
            low = middle + 1;
        } else {
            return entry;
        }
    }
    return NULL;
}

kt_boolean kt_regex_has_single_codepoint_decomposition(kt_int code_point) {
    const KtDecompositionEntry *entry = kt_decomposition_of(code_point);
    return entry != NULL && entry->length == 1;
}

KRef kt_regex_decomposition(kt_int code_point) {
    const KtDecompositionEntry *entry = kt_decomposition_of(code_point);
    if (entry == NULL) {
        return NULL;
    }
    KRef result = kt_array_new(&kt_type_int_array, entry->length);
    if (result == NULL) {
        return NULL;
    }
    kt_int *elements = kt_int_elements(result);
    for (kt_int at = 0; at < entry->length; at++) {
        elements[at] = kt_decomposition_pool[entry->pool_offset + at];
    }
    return result;
}

/* Stores the decomposition of `code_point` (the code point itself when it has none) at
   `output[from_index..]` and answers how many code points that is. Output that would not fit is
   not written, the way the array's bounds would refuse it, and still counts. */
kt_int kt_regex_decompose_code_point(kt_int code_point, KRef output, kt_int from_index) {
    const KtDecompositionEntry *entry = kt_decomposition_of(code_point);
    kt_int length = entry == NULL ? 1 : entry->length;
    kt_int capacity = ((const KArray *)output)->length;
    kt_int *elements = kt_int_elements(output);
    for (kt_int at = 0; at < length; at++) {
        kt_int target = from_index + at;
        if (target < 0 || target >= capacity) {
            continue;
        }
        elements[target] = entry == NULL ? code_point : kt_decomposition_pool[entry->pool_offset + at];
    }
    return length;
}

kt_int kt_regex_decompose_string(KRef input, kt_int input_length, KRef output) {
    const kt_int *code_points = kt_int_elements(input);
    kt_int written = 0;
    for (kt_int at = 0; at < input_length; at++) {
        written += kt_regex_decompose_code_point(code_points[at], output, written);
    }
    return written;
}
