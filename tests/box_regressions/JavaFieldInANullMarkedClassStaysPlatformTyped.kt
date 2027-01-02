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

// FILE: nm/Settings.java
package nm;

import java.util.List;
import org.jspecify.annotations.NullMarked;

@NullMarked
public class Settings {
    public static final Settings DEFAULT = new Settings("default");
    public static Settings current = DEFAULT;
    public static List<String> shared = List.of("a", "b");
    public final Settings self = this;
    public final String name;

    public Settings(String name) {
        this.name = name;
    }

    public static Settings make() {
        return DEFAULT;
    }
}

// FILE: main.kt
import nm.Settings

class Reader {
    fun default(): Settings = Settings.DEFAULT
    fun current(): Settings = Settings.current
    fun self(settings: Settings): Settings = settings.self
    fun made(): Settings = Settings.make()
    fun first(): String = Settings.shared[0]
    fun listed(): List<String> = Settings.shared
}

fun box(): String {
    val reader = Reader()
    if (reader.default().name != "default") return "default"
    if (reader.current() !== reader.default()) return "current"
    if (reader.self(reader.default()) !== reader.default()) return "self"
    if (reader.made() !== reader.default()) return "made"
    if (reader.first() != "a") return "first"
    if (reader.listed().size != 2) return "listed"
    return "OK"
}
