// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: Java nullness annotations on a Java class; the field read guard is a JVM intrinsic call.

// FILE: org/jspecify/annotations/NullMarked.java
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Retention(RetentionPolicy.RUNTIME)
@Target({ElementType.PACKAGE, ElementType.TYPE})
public @interface NullMarked {}

// FILE: nm/Counts.java
package nm;

import org.jspecify.annotations.NullMarked;

@NullMarked
public class Counts {
    public static final Integer SMALL = Integer.valueOf(1);
    public static Long large = Long.valueOf(2);
    public final Boolean flag = Boolean.TRUE;
    public Integer count = Integer.valueOf(1);
    public Double ratio = Double.valueOf(1.5);
}

// FILE: main.kt
import nm.Counts

class Reader {
    fun small(): Int = Counts.SMALL
    fun large(): Long = Counts.large
    fun flag(counts: Counts): Boolean = counts.flag
    fun above(counts: Counts): Boolean = counts.ratio > 1.0 && counts.count > 0
    fun negated(counts: Counts): Int = -counts.count
}

fun box(): String {
    val reader = Reader()
    if (reader.small() != 1) return "small"
    if (reader.large() != 2L) return "large"
    if (!reader.flag(Counts())) return "flag"
    val counts = Counts()
    if (!reader.above(counts)) return "above"
    if (reader.negated(counts) != -1) return "negated"
    return "OK"
}
