// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a function value adapted to a Java functional interface.

// A local class numbers the adapter after the value it wraps, between its members' own lambdas.
import java.util.function.Supplier

fun text(f: () -> String): String = f()

fun box(): String {
    val o = object {
        fun a(): String = text { "O" }

        fun b(f: () -> String): Supplier<String> = Supplier(f)

        fun c(): String = text { "K" }
    }
    return o.a() + o.b(o::c).get().substring(1) + o.c()
}
