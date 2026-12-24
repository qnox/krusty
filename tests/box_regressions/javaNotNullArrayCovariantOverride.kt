// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `String @NotNull []` is a Java array. The array reference is not null and
// its elements stay flexible, so the type is the non-null interval `Array<String!>..Array<out
// String!>`. A Kotlin override may state that covariant upper bound, `Array<out String>`, as
// the return and as a parameter. A Kotlin `Array<String>` is invariant and is not this Java type.
// FILE: NotNull.java
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.CLASS)
@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.LOCAL_VARIABLE, ElementType.TYPE_USE})
public @interface NotNull {}

// FILE: Provider.java
import org.jetbrains.annotations.NotNull;

public abstract class Provider {
    public abstract String @NotNull [] values();

    public abstract void take(String @NotNull [] values);
}

// FILE: box.kt
class Impl : Provider() {
    var taken: String = ""

    override fun values(): Array<out String> = arrayOf("OK")

    override fun take(values: Array<out String>) {
        taken = if (values.size == 1) values[0] else ""
    }
}

fun box(): String {
    val impl = Impl()
    val provider: Provider = impl
    val values = provider.values()
    if (values.size != 1 || values[0] != "OK") return "return"
    provider.take(arrayOf("OK"))
    if (impl.taken != "OK") return "parameter"
    provider.take(values)
    if (impl.taken != "OK") return "flexible argument"
    return "OK"
}
