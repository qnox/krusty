// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmField` is a JVM annotation and the check compares JVM class files with
// kotlinc's, so the program runs only in the JVM class comparison below.
import kotlin.reflect.KClass

var topVar: KClass<*>? = null
@JvmField var fieldTop: KClass<*>? = null
var sinkK: KClass<*>? = null
private var privSink: KClass<*>? = null
var sinkJ: Class<*>? = null

inline fun <reified T> asKClass(): KClass<*> = T::class

inline fun <reified T> assignKClass() {
    sinkK = T::class
}

private inline fun <reified T> assignPrivateKClass() {
    privSink = T::class
}

fun caller(): String {
    assignKClass<String>()
    assignPrivateKClass<String>()
    topVar =
        String::class
    fieldTop =
        String::class
    sinkJ =
        String::class.java
    return "${asKClass<String>().simpleName}:${privSink?.simpleName}:${sinkJ?.simpleName}"
}

fun box(): String = if (caller() == "String:String:String") "OK" else "FAIL"
