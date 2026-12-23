// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: Java nullability annotations and java.net.InetSocketAddress are JVM declarations.

// FILE: NotNull.java
package org.jetbrains.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Retention(RetentionPolicy.CLASS)
@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.LOCAL_VARIABLE})
public @interface NotNull {}

// FILE: Request.java
public interface Request {
    @org.jetbrains.annotations.NotNull
    java.net.InetSocketAddress getRemoteAddress();
}

// FILE: Stubs.kt
class Scope

class Stub<T> {
    var value: Any? = null
    infix fun returns(v: T): Stub<T> {
        value = v
        return this
    }
}

fun <T> every(block: Scope.() -> T): Stub<T> = Stub()

fun stub(request: Request): Stub<java.net.InetSocketAddress> =
    every { request.remoteAddress } returns java.net.InetSocketAddress.createUnresolved("unknown", 0)

fun box(): String {
    val request = object : Request {
        override fun getRemoteAddress() = java.net.InetSocketAddress.createUnresolved("a", 1)
    }
    val address = stub(request).value as java.net.InetSocketAddress
    return if (address.hostString == "unknown" && address.port == 0) "OK" else "FAIL ${address.hostString}"
}
