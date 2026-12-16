#include "krusty_rt.h"
#include "krusty_internal.h"
#include "krusty_unicode_tables.h"

/* The Unicode canonical decomposition tables `kotlin.text.regex` reads: combining classes, the
 * singleton decompositions, and each code point's full canonical decomposition. Hangul syllables
 * are not here; the standard library decomposes them itself. */

#define COUNT(table) ((kt_int)(sizeof(table) / sizeof((table)[0])))

static kt_int find_code_point(const uint32_t (*table)[2], kt_int count, uint32_t code_point) {
	kt_int low = 0;
	kt_int high = count - 1;
	while (low <= high) {
		kt_int middle = low + (high - low) / 2;
		if (table[middle][0] == code_point) {
			return middle;
		}
		if (table[middle][0] < code_point) {
			low = middle + 1;
		} else {
			high = middle - 1;
		}
	}
	return -1;
}

static kt_int find_entry(uint32_t code_point) {
	kt_int low = 0;
	kt_int high = COUNT(canonical_entries) - 1;
	while (low <= high) {
		kt_int middle = low + (high - low) / 2;
		if (canonical_entries[middle][0] == code_point) {
			return middle;
		}
		if (canonical_entries[middle][0] < code_point) {
			low = middle + 1;
		} else {
			high = middle - 1;
		}
	}
	return -1;
}

static kt_int *int_elements(KRef array) {
	return (kt_int *)((unsigned char *)(KArray *)array + sizeof(KArray));
}

kt_int Kotlin_text_regex_getCanonicalClassInternal(kt_int code_point) {
	kt_int at = find_code_point(canonical_classes, COUNT(canonical_classes), (uint32_t)code_point);
	return at < 0 ? 0 : (kt_int)canonical_classes[at][1];
}

kt_boolean Kotlin_text_regex_hasSingleCodepointDecompositionInternal(kt_int code_point) {
	kt_int low = 0;
	kt_int high = COUNT(canonical_singletons) - 1;
	while (low <= high) {
		kt_int middle = low + (high - low) / 2;
		if (canonical_singletons[middle] == (uint32_t)code_point) {
			return 1;
		}
		if (canonical_singletons[middle] < (uint32_t)code_point) {
			low = middle + 1;
		} else {
			high = middle - 1;
		}
	}
	return 0;
}

/* Write the full canonical decomposition of `code_point` (the code point itself when it has none)
 * into the code point array `output` from `from`, and answer how many code points that is. */
kt_int Kotlin_text_regex_decomposeCodePoint(kt_int code_point, KRef output, kt_int from) {
	kt_int *slots = int_elements(output);
	kt_int at = find_entry((uint32_t)code_point);
	if (at < 0) {
		slots[from] = code_point;
		return 1;
	}
	kt_int offset = (kt_int)canonical_entries[at][1];
	kt_int length = (kt_int)canonical_entries[at][2];
	for (kt_int i = 0; i < length; i++) {
		slots[from + i] = (kt_int)canonical_pool[offset + i];
	}
	return length;
}

kt_int Kotlin_text_regex_decomposeString(KRef input, kt_int input_length, KRef output) {
	const kt_int *codes = int_elements(input);
	kt_int written = 0;
	for (kt_int i = 0; i < input_length; i++) {
		written += Kotlin_text_regex_decomposeCodePoint(codes[i], output, written);
	}
	return written;
}
