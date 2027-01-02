/* `StringBuilder` operations taking a `CharSequence?`: materialize any program/library
   implementation into a string or builder before forwarding to the string-builder entry point so
   a throwing `length` or `get` aborts before mutating the receiver. */
#include "krusty_internal.h"

/* What a `CharSequence?` operand appends: a string or builder holding the characters a class of the
   program or a library answers, and any other value itself. NULL with an exception pending when one
   of those answers threw. */
static KRef kt_char_sequence_text(KRef value) {
    if (value != NULL && KT_WALK(value->header.type, walk_length) != NULL) {
        return kt_string_builder_with_text(value);
    }
    return value;
}

KRef kt_string_builder_append_sequence(KRef self, KRef value) {
    KRef text = kt_char_sequence_text(value);
    return kt_pending_exception() != NULL ? self : kt_string_builder_append(self, text);
}

KRef kt_string_builder_append_line_sequence(KRef self, KRef value) {
    KRef text = kt_char_sequence_text(value);
    return kt_pending_exception() != NULL ? self : kt_string_builder_append_line(self, text);
}

KRef kt_string_builder_insert_sequence(KRef self, kt_int index, KRef value) {
    KRef text = kt_char_sequence_text(value);
    return kt_pending_exception() != NULL ? self : kt_string_builder_insert(self, index, text);
}
