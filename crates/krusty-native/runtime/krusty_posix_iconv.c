/* krusty native runtime, POSIX layer: <iconv.h>. The conversions a program reaches by name,
   between UTF-8, UTF-16, UTF-32, ISO-8859-1 and ASCII, as glibc's `iconv` makes them: the same
   names, the same errors (EILSEQ for input that is not valid, EINVAL for a character cut short,
   E2BIG for no room), and the same byte order marks. A name outside that set fails `iconv_open`
   with EINVAL, as glibc's does for a charset it has no module for. `//IGNORE` is honored;
   `//TRANSLIT` is accepted but has no transliteration tables, so a character the target lacks is
   still EILSEQ, where glibc substitutes the locale's look-alike. Hand-written freestanding C; see
   krusty_posix.h. */
#include "krusty_posix.h"

#define KT_E2BIG 7
#define KT_EILSEQ 84

enum {
    KT_CHARSET_UTF8,
    KT_CHARSET_ASCII,
    KT_CHARSET_LATIN1,
    KT_CHARSET_UTF16,   /* byte order marked, little-endian without a mark */
    KT_CHARSET_UTF16LE,
    KT_CHARSET_UTF16BE,
    KT_CHARSET_UTF32,
    KT_CHARSET_UTF32LE,
    KT_CHARSET_UTF32BE,
};

typedef struct {
    int from;
    int to;
    int ignore; /* //IGNORE: input that does not convert is skipped */
    int from_order; /* a UTF-16 or UTF-32 source: 0 undecided, 1 little, 2 big */
    int mark_written;
} KIconv;

static char upper(char c) { return c >= 'a' && c <= 'z' ? (char)(c - 32) : c; }

/* The charset named by the first `length` bytes of `name`, or -1. */
static int charset_of(const char *name, size_t length) {
    static const struct {
        const char *name;
        int charset;
    } names[] = {
        {"UTF-8", KT_CHARSET_UTF8},     {"UTF8", KT_CHARSET_UTF8},
        {"ASCII", KT_CHARSET_ASCII},    {"US-ASCII", KT_CHARSET_ASCII},
        {"ANSI_X3.4-1968", KT_CHARSET_ASCII}, {"ISO646-US", KT_CHARSET_ASCII},
        {"ISO-8859-1", KT_CHARSET_LATIN1}, {"ISO8859-1", KT_CHARSET_LATIN1},
        {"ISO_8859-1", KT_CHARSET_LATIN1}, {"LATIN1", KT_CHARSET_LATIN1},
        {"L1", KT_CHARSET_LATIN1},      {"UTF-16", KT_CHARSET_UTF16},
        {"UTF16", KT_CHARSET_UTF16},    {"UTF-16LE", KT_CHARSET_UTF16LE},
        {"UTF-16BE", KT_CHARSET_UTF16BE}, {"UTF-32", KT_CHARSET_UTF32},
        {"UTF32", KT_CHARSET_UTF32},    {"UTF-32LE", KT_CHARSET_UTF32LE},
        {"UTF-32BE", KT_CHARSET_UTF32BE}, {"WCHAR_T", KT_CHARSET_UTF32LE},
        {"UCS-4LE", KT_CHARSET_UTF32LE}, {"UCS-4BE", KT_CHARSET_UTF32BE},
    };
    for (size_t at = 0; at < sizeof(names) / sizeof(names[0]); at++) {
        const char *candidate = names[at].name;
        size_t index = 0;
        while (index < length && candidate[index] != 0 && upper(name[index]) == candidate[index]) {
            index++;
        }
        if (index == length && candidate[index] == 0) {
            return names[at].charset;
        }
    }
    return -1;
}

/* Parse "CHARSET" or "CHARSET//SUFFIX//SUFFIX": the charset, and the suffixes it asks for. */
static int parse_name(const char *name, int *ignore, int *translit) {
    size_t length = 0;
    while (name[length] != 0 && !(name[length] == '/' && name[length + 1] == '/')) {
        length++;
    }
    const char *suffix = name + length;
    while (suffix[0] == '/' && suffix[1] == '/') {
        suffix += 2;
        size_t size = 0;
        while (suffix[size] != 0 && suffix[size] != '/') {
            size++;
        }
        if (size == 6 && upper(suffix[0]) == 'I' && upper(suffix[1]) == 'G' &&
            upper(suffix[2]) == 'N' && upper(suffix[3]) == 'O' && upper(suffix[4]) == 'R' &&
            upper(suffix[5]) == 'E') {
            *ignore = 1;
        } else if (size == 8 && upper(suffix[0]) == 'T' && upper(suffix[1]) == 'R' &&
                   upper(suffix[2]) == 'A' && upper(suffix[3]) == 'N' && upper(suffix[4]) == 'S' &&
                   upper(suffix[5]) == 'L' && upper(suffix[6]) == 'I' && upper(suffix[7]) == 'T') {
            *translit = 1;
        }
        suffix += size;
    }
    return charset_of(name, length);
}

void *iconv_open(const char *to, const char *from) {
    int ignore = 0;
    int translit = 0;
    int ignored_from = 0;
    int translit_from = 0;
    int target = parse_name(to, &ignore, &translit);
    int source = parse_name(from, &ignored_from, &translit_from);
    if (target < 0 || source < 0) {
        *__errno_location() = KT_EINVAL;
        return (void *)-1L;
    }
    KIconv *state = (KIconv *)malloc(sizeof(KIconv));
    if (state == NULL) {
        return (void *)-1L;
    }
    state->from = source;
    state->to = target;
    state->ignore = ignore;
    state->from_order = 0;
    state->mark_written = 0;
    return state;
}

int iconv_close(void *descriptor) {
    if (descriptor == (void *)-1L || descriptor == NULL) {
        *__errno_location() = KT_EBADF;
        return -1;
    }
    free(descriptor);
    return 0;
}

#define KT_STEP_OK 0
#define KT_STEP_SHORT 1   /* the input ends inside a character */
#define KT_STEP_INVALID 2 /* the input is not valid */

/* Decode one code point from `bytes` (`left` of them), writing the count consumed to `used`. */
static int decode(KIconv *state, const unsigned char *bytes, size_t left, uint32_t *point,
                  size_t *used) {
    switch (state->from) {
    case KT_CHARSET_ASCII:
        if (bytes[0] >= 0x80) {
            return KT_STEP_INVALID;
        }
        *point = bytes[0];
        *used = 1;
        return KT_STEP_OK;
    case KT_CHARSET_LATIN1:
        *point = bytes[0];
        *used = 1;
        return KT_STEP_OK;
    case KT_CHARSET_UTF8: {
        unsigned first = bytes[0];
        size_t size;
        uint32_t value;
        uint32_t least;
        if (first < 0x80) {
            *point = first;
            *used = 1;
            return KT_STEP_OK;
        } else if (first >= 0xC2 && first < 0xE0) {
            size = 2, value = first & 0x1F, least = 0x80;
        } else if (first >= 0xE0 && first < 0xF0) {
            size = 3, value = first & 0x0F, least = 0x800;
        } else if (first >= 0xF0 && first < 0xF5) {
            size = 4, value = first & 0x07, least = 0x10000;
        } else {
            return KT_STEP_INVALID;
        }
        for (size_t at = 1; at < size; at++) {
            if (at >= left) {
                /* a prefix that could still become valid is a character cut short */
                return KT_STEP_SHORT;
            }
            if ((bytes[at] & 0xC0) != 0x80) {
                return KT_STEP_INVALID;
            }
            value = (value << 6) | (bytes[at] & 0x3F);
            if (at == 1) {
                if ((size == 3 && first == 0xE0 && bytes[1] < 0xA0) ||
                    (size == 3 && first == 0xED && bytes[1] >= 0xA0) ||
                    (size == 4 && first == 0xF0 && bytes[1] < 0x90) ||
                    (size == 4 && first == 0xF4 && bytes[1] >= 0x90)) {
                    return KT_STEP_INVALID;
                }
            }
        }
        if (value < least) {
            return KT_STEP_INVALID;
        }
        *point = value;
        *used = size;
        return KT_STEP_OK;
    }
    case KT_CHARSET_UTF16:
    case KT_CHARSET_UTF16LE:
    case KT_CHARSET_UTF16BE: {
        int big = state->from == KT_CHARSET_UTF16BE;
        size_t skipped = 0;
        if (state->from == KT_CHARSET_UTF16) {
            if (state->from_order == 0) {
                if (left < 2) {
                    return KT_STEP_SHORT;
                }
                if (bytes[0] == 0xFF && bytes[1] == 0xFE) {
                    state->from_order = 1;
                    skipped = 2;
                } else if (bytes[0] == 0xFE && bytes[1] == 0xFF) {
                    state->from_order = 2;
                    skipped = 2;
                } else {
                    state->from_order = 1;
                }
            }
            big = state->from_order == 2;
            if (skipped != 0) {
                *used = skipped;
                *point = 0xFFFFFFFFu; /* a mark is consumed, nothing is converted */
                return KT_STEP_OK;
            }
        }
        if (left < 2) {
            return KT_STEP_SHORT;
        }
        uint32_t unit = big ? (uint32_t)(bytes[0] << 8 | bytes[1]) : (uint32_t)(bytes[1] << 8 | bytes[0]);
        if (unit >= 0xDC00 && unit < 0xE000) {
            return KT_STEP_INVALID;
        }
        if (unit >= 0xD800 && unit < 0xDC00) {
            if (left < 4) {
                return KT_STEP_SHORT;
            }
            uint32_t low = big ? (uint32_t)(bytes[2] << 8 | bytes[3]) : (uint32_t)(bytes[3] << 8 | bytes[2]);
            if (low < 0xDC00 || low >= 0xE000) {
                return KT_STEP_INVALID;
            }
            *point = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
            *used = 4;
            return KT_STEP_OK;
        }
        *point = unit;
        *used = 2;
        return KT_STEP_OK;
    }
    default: { /* UTF-32 */
        int big = state->from == KT_CHARSET_UTF32BE;
        if (state->from == KT_CHARSET_UTF32) {
            if (state->from_order == 0) {
                if (left < 4) {
                    return KT_STEP_SHORT;
                }
                if (bytes[0] == 0xFF && bytes[1] == 0xFE && bytes[2] == 0 && bytes[3] == 0) {
                    state->from_order = 1;
                    *used = 4;
                    *point = 0xFFFFFFFFu;
                    return KT_STEP_OK;
                }
                if (bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 0xFE && bytes[3] == 0xFF) {
                    state->from_order = 2;
                    *used = 4;
                    *point = 0xFFFFFFFFu;
                    return KT_STEP_OK;
                }
                state->from_order = 1;
            }
            big = state->from_order == 2;
        }
        if (left < 4) {
            return KT_STEP_SHORT;
        }
        uint32_t value = big ? ((uint32_t)bytes[0] << 24 | (uint32_t)bytes[1] << 16 | (uint32_t)bytes[2] << 8 | bytes[3])
                             : ((uint32_t)bytes[3] << 24 | (uint32_t)bytes[2] << 16 | (uint32_t)bytes[1] << 8 | bytes[0]);
        if (value > 0x10FFFF || (value >= 0xD800 && value < 0xE000)) {
            return KT_STEP_INVALID;
        }
        *point = value;
        *used = 4;
        return KT_STEP_OK;
    }
    }
}

/* The bytes of `point` in the target charset, written at `out` (room for 8), or -1 when the target
   has no such character. */
static int encode(KIconv *state, uint32_t point, unsigned char *out) {
    switch (state->to) {
    case KT_CHARSET_ASCII:
        if (point >= 0x80) {
            return -1;
        }
        out[0] = (unsigned char)point;
        return 1;
    case KT_CHARSET_LATIN1:
        if (point >= 0x100) {
            return -1;
        }
        out[0] = (unsigned char)point;
        return 1;
    case KT_CHARSET_UTF8:
        if (point < 0x80) {
            out[0] = (unsigned char)point;
            return 1;
        } else if (point < 0x800) {
            out[0] = (unsigned char)(0xC0 | point >> 6);
            out[1] = (unsigned char)(0x80 | (point & 0x3F));
            return 2;
        } else if (point < 0x10000) {
            out[0] = (unsigned char)(0xE0 | point >> 12);
            out[1] = (unsigned char)(0x80 | (point >> 6 & 0x3F));
            out[2] = (unsigned char)(0x80 | (point & 0x3F));
            return 3;
        }
        out[0] = (unsigned char)(0xF0 | point >> 18);
        out[1] = (unsigned char)(0x80 | (point >> 12 & 0x3F));
        out[2] = (unsigned char)(0x80 | (point >> 6 & 0x3F));
        out[3] = (unsigned char)(0x80 | (point & 0x3F));
        return 4;
    case KT_CHARSET_UTF16:
    case KT_CHARSET_UTF16LE:
    case KT_CHARSET_UTF16BE: {
        int big = state->to == KT_CHARSET_UTF16BE;
        uint32_t units[2];
        int count = 1;
        if (point >= 0x10000) {
            uint32_t rest = point - 0x10000;
            units[0] = 0xD800 + (rest >> 10);
            units[1] = 0xDC00 + (rest & 0x3FF);
            count = 2;
        } else {
            units[0] = point;
        }
        for (int at = 0; at < count; at++) {
            out[at * 2] = (unsigned char)(big ? units[at] >> 8 : units[at]);
            out[at * 2 + 1] = (unsigned char)(big ? units[at] : units[at] >> 8);
        }
        return count * 2;
    }
    default: {
        int big = state->to == KT_CHARSET_UTF32BE;
        for (int at = 0; at < 4; at++) {
            out[at] = (unsigned char)(big ? point >> (24 - 8 * at) : point >> (8 * at));
        }
        return 4;
    }
    }
}

/* The byte order mark glibc writes first when the target is UTF-16 or UTF-32 without an order. */
static int mark(KIconv *state, unsigned char *out) {
    if (state->to == KT_CHARSET_UTF16) {
        out[0] = 0xFF;
        out[1] = 0xFE;
        return 2;
    }
    if (state->to == KT_CHARSET_UTF32) {
        out[0] = 0xFF;
        out[1] = 0xFE;
        out[2] = 0;
        out[3] = 0;
        return 4;
    }
    return 0;
}

/* The least bytes a character of the charset takes, which glibc demands of the input and of the
   output room before it converts any input. */
static size_t minimum(int charset) {
    switch (charset) {
    case KT_CHARSET_UTF16:
    case KT_CHARSET_UTF16LE:
    case KT_CHARSET_UTF16BE:
        return 2;
    case KT_CHARSET_UTF32:
    case KT_CHARSET_UTF32LE:
    case KT_CHARSET_UTF32BE:
        return 4;
    default:
        return 1;
    }
}

size_t iconv(void *descriptor, char **input, size_t *input_left, char **output,
             size_t *output_left) {
    if (descriptor == (void *)-1L || descriptor == NULL) {
        *__errno_location() = KT_EBADF;
        return (size_t)-1;
    }
    KIconv *state = (KIconv *)descriptor;
    if (input == NULL || *input == NULL) {
        /* A reset, or a flush: the next call starts a new stream, which writes its own byte order
           mark with its first character; nothing is held back, so nothing is written here. */
        state->from_order = 0;
        state->mark_written = 0;
        return 0;
    }
    const unsigned char *at = (const unsigned char *)*input;
    /* Where the input stood after the last character written: glibc takes back what //IGNORE
       skipped since then when the output fills up. */
    char *committed_input = *input;
    size_t committed_left = *input_left;
    int skipped = 0; /* something //IGNORE dropped */
    while (*input_left > 0) {
        uint32_t point;
        size_t used = 0;
        int status = decode(state, at, *input_left, &point, &used);
        if (status == KT_STEP_SHORT) {
            *__errno_location() = skipped ? KT_EILSEQ : KT_EINVAL;
            return (size_t)-1;
        }
        if (status == KT_STEP_INVALID) {
            if (state->ignore) {
                skipped = 1;
                size_t unit = minimum(state->from);
                at += unit;
                *input += unit;
                *input_left -= unit;
                continue;
            }
            *__errno_location() = KT_EILSEQ;
            return (size_t)-1;
        }
        if (point == 0xFFFFFFFFu) { /* a byte order mark of the source */
            at += used;
            *input += used;
            *input_left -= used;
            committed_input = *input;
            committed_left = *input_left;
            continue;
        }
        /* The order glibc keeps: the input must read, then the mark goes out (and stays out even
           if the character after it finds no room), then the target must have room for a
           character, and only then can the character be refused for not existing there. */
        if (!state->mark_written) {
            unsigned char mark_bytes[4];
            int size = mark(state, mark_bytes);
            if ((size_t)size > *output_left) {
                *__errno_location() = KT_E2BIG;
                *input = committed_input;
                *input_left = committed_left;
                return (size_t)-1;
            }
            memcpy(*output, mark_bytes, (size_t)size);
            *output += size;
            *output_left -= (size_t)size;
            state->mark_written = 1;
        }
        if (*output_left < minimum(state->to)) {
            *__errno_location() = KT_E2BIG;
            *input = committed_input;
            *input_left = committed_left;
            return (size_t)-1;
        }
        unsigned char bytes[8];
        int written = encode(state, point, bytes);
        if (written < 0) {
            if (state->ignore) {
                skipped = 1;
                at += used;
                *input += used;
                *input_left -= used;
                continue;
            } else {
                *__errno_location() = KT_EILSEQ;
                return (size_t)-1;
            }
        }
        if ((size_t)written > *output_left) {
            *__errno_location() = KT_E2BIG;
            *input = committed_input;
            *input_left = committed_left;
            return (size_t)-1;
        }
        memcpy(*output, bytes, (size_t)written);
        *output += written;
        *output_left -= (size_t)written;
        at += used;
        *input += used;
        *input_left -= used;
        committed_input = *input;
        committed_left = *input_left;
    }
    /* glibc reports what //IGNORE skipped only once the input is used up: -1 with EILSEQ. */
    if (skipped) {
        *__errno_location() = KT_EILSEQ;
        return (size_t)-1;
    }
    return 0;
}
