// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: Java nullness annotations on a Java interface; the result guard is a JVM intrinsic call.

// FILE: org/jspecify/annotations/NonNull.java
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Retention(RetentionPolicy.RUNTIME)
@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.FIELD, ElementType.TYPE_USE})
public @interface NonNull {}

// FILE: Credentials.java
import java.util.Map;
import org.jspecify.annotations.NonNull;

public interface Credentials {
    @NonNull
    static Credentials build(String name, Map<String, Object> attributes) {
        return new Credentials() {
            @Override
            public String describe() {
                return name + attributes;
            }
        };
    }

    String describe();
}

// FILE: main.kt
fun describe(tokenOrg: String?): String {
    val credentials =
        if (tokenOrg != null) {
            Credentials.build("u", mapOf("org" to tokenOrg))
        } else {
            Credentials.build("u", emptyMap())
        }
    return credentials.describe()
}

fun box(): String {
    val with = describe("a")
    if (with != "u{org=a}") return "with=$with"
    val without = describe(null)
    if (without != "u{}") return "without=$without"
    return "OK"
}
