/* The stdlib's native String searches: `indexOf` by a `String` or a `Char`, and `lastIndexOf` by a
   `Char`, which the Native stdlib declares as `nativeIndexOf` and `nativeLastIndexOf` externals.
   Every offset counts UTF-16 units, as the language does. */
#include "krusty_internal.h"

/* Kotlin/Native's `Kotlin_String_indexOfString`: the first unit offset at or after `from` where
   `other` occurs in `self`. A negative start counts from zero; a start at or past the end finds
   only an empty `other`, at the end. */
kt_int kt_string_index_of_string(KRef self, KRef other, kt_int from) {
    kt_int length = kt_string_length(self);
    kt_int wanted = kt_string_length(other);
    if (from < 0) {
        from = 0;
    }
    if (from >= length) {
        return wanted == 0 ? length : -1;
    }
    if (wanted == 0) {
        return from;
    }
    /* All-ASCII text has a byte per unit, and a needle holding any other character cannot occur
       in it, so the search is by bytes and an offset is a unit offset. */
    if (self->header.type == &kt_type_string && length == ((KString *)self)->byte_length) {
        const char *bytes = kt_string_bytes(self);
        KUnits sought_text = kt_units_of(other);
        if (sought_text.byte_length != wanted) {
            return -1;
        }
        const char *sought = sought_text.bytes;
        kt_int needle_length = wanted;
        for (kt_int at = from; at + needle_length <= length; at++) {
            kt_int matched = 0;
            while (matched < needle_length && bytes[at + matched] == sought[matched]) {
                matched++;
            }
            if (matched == needle_length) {
                return at;
            }
        }
        return -1;
    }
    /* One cursor walks the receiver for the whole search, so a candidate costs the units it
       compares rather than the prefix before it. Each comparison runs on copies of the walks. */
    KUnits cursor = kt_units_from(self, from);
    KUnits needle = kt_units_of(other);
    kt_char unit = 0;
    for (kt_int at = from; at + wanted <= length; at++) {
        KUnits text = cursor;
        KUnits sought = needle;
        kt_char have = 0;
        kt_char want = 0;
        kt_boolean matches = 1;
        while (kt_units_next(&sought, &want)) {
            if (!kt_units_next(&text, &have) || have != want) {
                matches = 0;
                break;
            }
        }
        if (matches) {
            return at;
        }
        (void)kt_units_next(&cursor, &unit);
    }
    return -1;
}

/* Kotlin/Native's `Kotlin_String_indexOfChar`: the first unit offset at or after `from` holding
   `ch`, or -1. */
kt_int kt_string_index_of_char(KRef self, kt_char ch, kt_int from) {
    if (from < 0) {
        from = 0;
    }
    kt_int length = kt_string_length(self);
    if (from >= length) {
        return -1;
    }
    if (self->header.type == &kt_type_string && length == ((KString *)self)->byte_length) {
        if (ch >= 0x80u) {
            return -1;
        }
        for (kt_int at = from; at < length; at++) {
            if ((kt_char)(unsigned char)kt_string_bytes(self)[at] == ch) {
                return at;
            }
        }
        return -1;
    }
    KUnits units = kt_units_from(self, from);
    kt_char unit = 0;
    kt_int at = from;
    while (kt_units_next(&units, &unit)) {
        if (unit == ch) {
            return at;
        }
        at++;
    }
    return -1;
}

/* Kotlin/Native's `Kotlin_String_lastIndexOfChar`: the last unit offset at or before `from` holding
   `ch`, or -1; a negative `from` finds nothing, and one past the end starts at the last unit. */
kt_int kt_string_last_index_of_char(KRef self, kt_char ch, kt_int from) {
    if (from < 0) {
        return -1;
    }
    kt_int length = kt_string_length(self);
    if (self->header.type == &kt_type_string && length == ((KString *)self)->byte_length) {
        if (ch >= 0x80u || length == 0) {
            return -1;
        }
        for (kt_int back = from < length ? from : length - 1; back >= 0; back--) {
            if ((kt_char)(unsigned char)kt_string_bytes(self)[back] == ch) {
                return back;
            }
        }
        return -1;
    }
    /* Walk BACK from `from`, so a search that starts near the end costs what it covers; a
       caller that repeats it for each match steps through the text once in total. */
    if (from >= length) {
        from = length - 1;
    }
    if (from < 0) {
        return -1;
    }
    kt_boolean split = 0;
    kt_int at = kt_string_offset(self, from, &split);
    if (at < 0) {
        return -1;
    }
    const char *bytes = kt_units_of(self).bytes;
    kt_int unit = split ? from - 1 : from;
    /* `at` and `unit` name the character `from` falls in and its first unit. */
    for (;;) {
        kt_int width = 0;
        uint32_t code = kt_code_point_at(bytes, at, &width);
        if (width == 4) {
            uint32_t rest = code - 0x10000u;
            if (unit + 1 <= from && (kt_char)(0xDC00u + (rest & 0x3FFu)) == ch) {
                return unit + 1;
            }
            if ((kt_char)(0xD800u + (rest >> 10)) == ch) {
                return unit;
            }
        } else if ((kt_char)code == ch) {
            return unit;
        }
        if (at == 0) {
            return -1;
        }
        at--;
        while (at > 0 && ((unsigned char)bytes[at] & 0xC0u) == 0x80u) {
            at--;
        }
        unit -= (unsigned char)bytes[at] >= 0xF0u ? 2 : 1;
    }
}
