// LANGUAGE: +MultiPlatformProjects +AllowExpectValueClassesWithNoPrimaryConstructor
// WITH_STDLIB

// MODULE: common
// FILE: Common.kt
package valueclasses

expect value class Value

// MODULE: platform()()(common)
// FILE: Platform.kt
package valueclasses

OPTIONAL_JVM_INLINE_ANNOTATION
actual value class Value(val number: Int)

fun box(): String = if (Value(42).number == 42) "OK" else "value"
