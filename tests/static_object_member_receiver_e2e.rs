//! A `@JvmStatic` member of a classpath `object` (`Dispatchers.IO`) is an `invokestatic`: the
//! object's own instance read is not written in front of it, whatever the value is used as.
//! PLATFORM-SPECIFIC: `@JvmStatic` is a JVM realization of an ordinary member.
use super::common;

const SOURCE: &str = "import kotlinx.coroutines.Dispatchers\n\
    import kotlinx.coroutines.coroutineScope\n\
    import kotlinx.coroutines.delay\n\
    import kotlinx.coroutines.launch\n\
    fun asAny(): Any = Dispatchers.IO\n\
    suspend fun launched(): Int = coroutineScope {\n\
    \x20 delay(1)\n\
    \x20 val job = launch(Dispatchers.IO) { delay(1) }\n\
    \x20 job.join()\n\
    \x20 1\n\
    }\n\
    fun box(): String = if (asAny() === Dispatchers.IO) \"OK\" else \"fail\"\n";

#[test]
fn a_static_object_member_read_loads_no_object_instance() {
    let coroutines = vec![common::coroutines_jar()];
    for class in [
        "StaticObjectMemberReceiverKt",
        "StaticObjectMemberReceiverKt$launched$2",
    ] {
        common::assert_class_code_matches_kotlinc_jdk_cp(
            "StaticObjectMemberReceiver",
            SOURCE,
            class,
            &coroutines,
        );
    }
}
