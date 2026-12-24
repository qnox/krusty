// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the qualifiers are Java TYPE_USE annotations on the type arguments of a Java
// member's type. `Holder` is a Java class, so its arguments are invariant: `Holder<@Nullable A, ...>`
// is `Holder<A?, ...>` and only a Kotlin value of exactly that type fits it.
// FILE: Nullable.java
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.CLASS)
@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.FIELD, ElementType.TYPE_USE})
public @interface Nullable {}

// FILE: Executor.java
import java.util.List;
import org.jetbrains.annotations.Nullable;

public class Executor<T> {
    public static class Pair<A, B> {
        public final A first;
        public final B second;
        public Pair(A first, B second) { this.first = first; this.second = second; }
    }

    private final T task;
    public Pair<@Nullable T, @Nullable Throwable> field;

    public Executor(T task) {
        this.task = task;
        this.field = new Pair<>(task, null);
    }

    public Pair<@Nullable T, @Nullable Throwable> unfinishedOrError() {
        return new Pair<>(task, null);
    }

    public int describe(Pair<@Nullable T, @Nullable Throwable> pair) {
        return pair.first == null ? 0 : 1;
    }

    public List<Pair<@Nullable String, String>> pairs() {
        return java.util.Collections.singletonList(new Pair<>((String) null, "x"));
    }

    public List<? extends @Nullable String> names() {
        return java.util.Arrays.asList("a", null);
    }
}

// FILE: box.kt
class Wrapper(private val executor: Executor<String>) {
    fun current(): Executor.Pair<String?, Throwable?> = executor.unfinishedOrError()

    val held: Executor.Pair<String?, Throwable?> get() = executor.field

    fun count(pair: Executor.Pair<String?, Throwable?>): Int = executor.describe(pair)

    fun pairs(): List<Executor.Pair<String?, String>> = executor.pairs()

    fun names(): List<String?> = executor.names()
}

fun box(): String {
    val wrapper = Wrapper(Executor("task"))
    val current = wrapper.current()
    val task: String? = current.first
    val error: Throwable? = current.second
    if (task == null || error != null) return "current"
    val held: String? = wrapper.held.first
    if (held == null) return "held"
    if (wrapper.count(current) != 1) return "count"
    val value: String? = wrapper.pairs().single().first
    if (value != null) return "pairs"
    val names: List<String?> = wrapper.names()
    if (names.size != 2) return "names"
    return "OK"
}
