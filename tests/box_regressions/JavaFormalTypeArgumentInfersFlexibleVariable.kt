// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: Java method declarations (Arg.of, Holder.nothing) are JVM interop; the program asserts the null check a flexible result gets at its not-null use.

// FILE: Arg.java
public class Arg<T> {
    public static <T> Arg<T> of(Class<T> type) {
        return new Arg<T>();
    }
}

// FILE: Holder.java
public class Holder {
    public static <X> X nothing() {
        return null;
    }
}

// FILE: test.kt
fun <T : Any> pick(arg: Arg<T>, value: T): T = value

fun fromCall(): String {
    val picked = pick(Arg.of(String::class.java), Holder.nothing())
    return picked
}

fun fromBinding(): String {
    val arg = Arg.of(String::class.java)
    val picked = pick(arg, Holder.nothing())
    return picked
}

fun box(): String {
    try {
        fromCall()
        return "Fail: fromCall returned a null from Java"
    } catch (e: NullPointerException) {
    }
    try {
        fromBinding()
        return "Fail: fromBinding returned a null from Java"
    } catch (e: NullPointerException) {
    }
    return "OK"
}
