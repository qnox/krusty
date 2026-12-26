// TARGET_BACKEND: JVM
// FULL_JDK
// WITH_STDLIB
// PLATFORM-SPECIFIC: only a Java member gives the captured `val` a platform type, whose check
// in the anonymous constructor reads the captured parameter directly.

import java.lang.reflect.Method
import java.lang.reflect.Type
abstract class Base(val type: Type, val count: Int) {
    abstract fun get(): String
}
fun make(method: Method): Base {
    val result = method.genericReturnType
    val params = method.genericParameterTypes
    return object : Base(type = result, count = params.size) {
        override fun get(): String = "" + result + params.size
    }
}
fun box(): String = if (make(java.lang.Object::class.java.getMethod("toString")).get().contains("String")) "OK" else "no"
