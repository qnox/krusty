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

// The same call inside another lambda: the lambda's result is the type variable the call infers,
// so its body is not checked against the solved non-null type either.
fun nested(request: Request): Stub<java.net.InetSocketAddress> {
    var result: Stub<java.net.InetSocketAddress>? = null
    run {
        result = every { request.remoteAddress } returns java.net.InetSocketAddress("10.0.0.1", 8080)
    }
    return result!!
}

fun nestedCall(request: Request): Stub<java.net.InetSocketAddress> {
    var result: Stub<java.net.InetSocketAddress>? = null
    run {
        result = every { request.getRemoteAddress() } returns java.net.InetSocketAddress("10.0.0.1", 8080)
    }
    return result!!
}

fun box(): String {
    val request = object : Request {
        override fun getRemoteAddress() = java.net.InetSocketAddress.createUnresolved("a", 1)
    }
    val address = stub(request).value as java.net.InetSocketAddress
    val nestedAddress = nested(request).value as java.net.InetSocketAddress
    if (nestedAddress.port != 8080) return "FAIL nested ${nestedAddress.port}"
    val nestedCallAddress = nestedCall(request).value as java.net.InetSocketAddress
    if (nestedCallAddress.port != 8080) return "FAIL nestedCall ${nestedCallAddress.port}"
    return if (address.hostString == "unknown" && address.port == 0) "OK" else "FAIL ${address.hostString}"
}
