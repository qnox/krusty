// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `String @NotNull ...` is a Java vararg. `@NotNull` makes the packed array
// the non-null interval `Array<String!>..Array<out String!>`. An expanded call passes elements
// of that array, so the element type is read through the interval. kotlinc 2.4.21 accepts the
// call and reports no diagnostics.
// FILE: NotNull.java
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.CLASS)
@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.LOCAL_VARIABLE, ElementType.TYPE_USE})
public @interface NotNull {}

// FILE: Take.java
import org.jetbrains.annotations.NotNull;

public class Take {
    public static String take(String @NotNull ... values) {
        return values.length == 1 && "OK".equals(values[0]) ? "OK" : "";
    }
}

// FILE: box.kt
fun box(): String = Take.take("OK")
