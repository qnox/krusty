// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

import java.util.function.Supplier

fun <X> id(value: () -> X): X = value()

fun <R> supplied(provider: Supplier<R>): R = id(provider::get)

fun box(): String = supplied(Supplier { "OK" })
