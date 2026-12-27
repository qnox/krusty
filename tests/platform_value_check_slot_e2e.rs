//! kotlinc declares a temporary for a platform value that is checked in place, before it evaluates
//! the value, so a local the value's own evaluation allocates (a vararg array) sits one slot above
//! it. The temporary folds into a `dup` afterwards and the unused-slot pass closes the gap, which
//! leaves a `try` result reservation and the catch parameter sharing the array's slot.

use super::common;

const PLAIN: &str = "\
fun spell(vararg parts: String): String = parts[0]\n\
\n\
fun count(text: String): Int = text.length\n\
\n\
class Reader {\n\
    fun read() {\n\
        try {\n\
            count(java.lang.String.valueOf(spell(\"x\")))\n\
        } catch (e: IllegalStateException) {\n\
            throw e\n\
        }\n\
    }\n\
}\n\
";

const SUSPENDING: &str = "\
fun spell(vararg parts: String): String = parts[0]\n\
\n\
suspend fun count(text: String): Int = text.length\n\
\n\
class Reader {\n\
    suspend fun read() {\n\
        try {\n\
            count(java.lang.String.valueOf(spell(\"x\")))\n\
        } catch (e: IllegalStateException) {\n\
            throw e\n\
        }\n\
    }\n\
}\n\
";

#[test]
fn a_platform_value_check_reserves_its_slot_while_the_value_is_evaluated() {
    common::assert_class_code_matches_kotlinc("PlatformValueCheckSlot", PLAIN, "Reader");
}

#[test]
fn a_suspending_caller_keeps_the_catch_parameter_in_the_arrays_slot() {
    common::assert_class_code_matches_kotlinc(
        "PlatformValueCheckSlotSuspending",
        SUSPENDING,
        "Reader",
    );
}

const EXTENSION_RECEIVER: &str = "\
fun spell(vararg parts: String): String = parts[0]\n\
\n\
suspend fun StringBuilder.count(): Int = length\n\
\n\
class Reader {\n\
    suspend fun read() {\n\
        try {\n\
            java.lang.StringBuilder().append(spell(\"x\")).count()\n\
        } catch (e: IllegalStateException) {\n\
            throw e\n\
        }\n\
    }\n\
}\n\
";

#[test]
fn a_checked_extension_receiver_reserves_its_slot_too() {
    common::assert_class_code_matches_kotlinc(
        "PlatformValueCheckSlotReceiver",
        EXTENSION_RECEIVER,
        "Reader",
    );
}

/// An inline call inside a receiver stores its own checked receiver at its own slot and hands it
/// back, so it does not move the slot of the call the receiver belongs to (`use` over
/// `bufferedReader()` over a platform `inputStream`).
const INLINE_CALL_IN_RECEIVER: &str = "\
fun read(process: Process): String {\n\
    val text = process.inputStream.bufferedReader().use { it.readText() }.trim()\n\
    return text\n\
}\n\
";

#[test]
fn an_inline_call_inside_a_receiver_keeps_the_receivers_own_slot() {
    common::assert_class_code_matches_kotlinc(
        "PlatformValueCheckInlineReceiver",
        INLINE_CALL_IN_RECEIVER,
        "PlatformValueCheckInlineReceiverKt",
    );
}

/// A receiver the inlined body reads twice keeps one slot for the checked value: the temporary
/// kotlinc declares for the check is that receiver's own slot, so a vararg array in the checked
/// value's evaluation sits directly above it.
const READ_TWICE: &str = "\
fun keepFirst(): Any {\n\
    val first = java.util.Arrays.asList(\"a\", \"b\").first().also { println(it) }\n\
    return first\n\
}\n\
";

#[test]
fn a_receiver_read_twice_shares_the_checked_values_slot() {
    common::assert_class_code_matches_kotlinc(
        "PlatformValueCheckReadTwice",
        READ_TWICE,
        "PlatformValueCheckReadTwiceKt",
    );
}
