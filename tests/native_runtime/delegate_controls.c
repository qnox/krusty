/* The raw ABI controls of the compiler-produced delegate bodies: the checked Native entries that
   `Delegates.observable` and `Delegates.notNull` delegates expose to a C caller. A read or write
   through a null or invalid receiver raises the managed exception and leaves the held sentinels
   untouched; a notNull read before any write throws
   `IllegalStateException("Property <name> should be initialized before get.")`, and after a write
   answers the latest value, by identity. The complete portable Kotlin contract (callback order,
   mutation before a throwing callback, a legitimate user-defined delegate) is
   `tests/box_regressions/nativeDelegateDriverContract.kt`, compared with kotlinc by the harness. */
#include "driver_exceptions.h"
#include "native_driver_fixture.h"

static KRef not_null;
static KRef nn_property;
static KRef set;
static KRef again;

typedef struct Custom {
    KObjectHeader header;
    KRef held;
} Custom;

static const KType custom_type = {.name = "pkg.CustomDelegate",
                                  .name_length = sizeof("pkg.CustomDelegate") - 1,
                                  .instance_size = sizeof(Custom),
                                  .super = &kt_type_any};
static KRef custom_root;
static KRef held_root;
static KRef new_root;


static void check_unknown_get(void) {
    custom_root = (KRef)kt_gc_allocate(&custom_type, sizeof(Custom));
    held_root = kt_string_utf8("held", 4);
    new_root = kt_string_utf8("new", 3);
    ((Custom *)custom_root)->held = held_root;
    CHECK(native_fixture_read(custom_root, NULL) == NULL,
          "an invalid read returned a value instead of the exception placeholder\n");
    CHECK(took_message(&kt_type_class_cast_exception,
          "class pkg.CustomDelegate cannot be cast to class kotlin.properties.ReadWriteProperty"),
          "the invalid receiver did not fail the checked interface boundary\n");
    CHECK(((Custom *)custom_root)->held == held_root,
          "an invalid delegate's held sentinel was changed\n");
    CHECK(text_is(new_root, "new", 3), "the new-value sentinel was changed\n");
    CHECK(text_is(native_fixture_calls(), "OK", 2), "an invalid receiver invoked an operator\n");
    CHECK(kt_pending_exception() == NULL, "the boundary left an exception in flight\n");
}

static void check_unknown_set(void) {
    custom_root = (KRef)kt_gc_allocate(&custom_type, sizeof(Custom));
    held_root = kt_string_utf8("held", 4);
    new_root = kt_string_utf8("new", 3);
    ((Custom *)custom_root)->held = held_root;
    native_fixture_write(custom_root, NULL, new_root);
    CHECK(took_message(&kt_type_class_cast_exception,
          "class pkg.CustomDelegate cannot be cast to class kotlin.properties.ReadWriteProperty"),
          "the invalid receiver did not fail the checked interface boundary\n");
    CHECK(((Custom *)custom_root)->held == held_root,
          "an invalid delegate's held sentinel was changed\n");
    CHECK(text_is(new_root, "new", 3), "the new-value sentinel was changed\n");
    CHECK(text_is(native_fixture_calls(), "OK", 2), "an invalid receiver invoked an operator\n");
    CHECK(kt_pending_exception() == NULL, "the boundary left an exception in flight\n");
}

void kt_program_entry(void) {
    DRIVER_BEGIN();
    kt_gc_add_global_root((void **)&custom_root);
    kt_gc_add_global_root((void **)&held_root);
    kt_gc_add_global_root((void **)&new_root);
    check_unknown_get();
    check_unknown_set();

    /* The exact observable/notNull/property/callback observations above now execute real
       KLIB-produced bodies. The complete portable Kotlin contract also checks callback throws
       and a legitimate user-defined ReadWriteProperty; no C delegate stands in for those bodies. */
    KRef contract = native_fixture_contract();
    CHECK(kt_pending_exception() == NULL && contract != NULL && text_is(contract, "OK", 2),
          "the compiler-generated delegate contract\n");

    /* Preserve the raw positive boundary too: the setter's unused KProperty operand is NULL,
       while reads receive the actual compiler-produced ::nn reference. Both values retain identity. */
    kt_gc_add_global_root((void **)&not_null);
    kt_gc_add_global_root((void **)&nn_property);
    kt_gc_add_global_root((void **)&set);
    kt_gc_add_global_root((void **)&again);
    not_null = native_fixture_not_null();
    nn_property = native_fixture_nn_property();
    CHECK(not_null != NULL && nn_property != NULL && kt_pending_exception() == NULL,
          "the compiled notNull factory and property reference\n");
    (void)native_fixture_read(not_null, nn_property);
    CHECK(took_message(&kt_type_illegal_state_exception,
                      "Property nn should be initialized before get."), "the notNull message\n");
    set = kt_string_utf8("set", 3);
    native_fixture_write(not_null, NULL, set);
    CHECK(native_fixture_read(not_null, nn_property) == set, "a notNull read after a write\n");
    again = kt_string_utf8("again", 5);
    native_fixture_write(not_null, NULL, again);
    CHECK(native_fixture_read(not_null, nn_property) == again,
          "a notNull read after a second write\n");

    CHECK(kt_pending_exception() == NULL, "a delegate raised\n");
    kt_sys_write(1, "OK\n", 3);
}
