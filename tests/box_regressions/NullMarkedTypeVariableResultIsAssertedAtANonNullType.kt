// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: Java nullness annotations on a Java class; the result guard is a JVM intrinsic call.

// FILE: org/jspecify/annotations/NullMarked.java
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Retention(RetentionPolicy.RUNTIME)
@Target({ElementType.PACKAGE, ElementType.TYPE})
public @interface NullMarked {}

// FILE: nm/Source.java
package nm;

import org.jspecify.annotations.NullMarked;

@NullMarked
public class Source<E> {
    private final E element;

    public Source(E element) {
        this.element = element;
    }

    public static Source<String> withoutElement() {
        return new Source<String>(null);
    }

    public E get() {
        return element;
    }

    public <T> T convert(Class<T> type) {
        return type.cast(element);
    }
}

// FILE: main.kt
import nm.Source

class Reader(private val source: Source<String>) {
    var passedTheAssignment = false

    fun classTypeVariable(): Int {
        val value: String = source.get()
        passedTheAssignment = true
        return value.length
    }

    fun methodTypeVariable(): Int {
        val value: String = source.convert(String::class.java)
        passedTheAssignment = true
        return value.length
    }
}

fun assertsNull(call: () -> Int): Boolean =
    try {
        call()
        false
    } catch (e: NullPointerException) {
        true
    }

fun box(): String {
    val present = Reader(Source("abc"))
    if (present.classTypeVariable() != 3) return "class"
    if (present.methodTypeVariable() != 3) return "method"
    val absent = Reader(Source.withoutElement())
    if (!assertsNull { absent.classTypeVariable() }) return "class null"
    if (absent.passedTheAssignment) return "class null reached the val"
    if (!assertsNull { absent.methodTypeVariable() }) return "method null"
    if (absent.passedTheAssignment) return "method null reached the val"
    return "OK"
}
