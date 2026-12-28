// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the lambdas implement Java functional interfaces (`Supplier`, `Callable`,
// `Function`), whose result is a flexible `T!` that only the JVM has.

import java.util.concurrent.Callable
import java.util.concurrent.CompletableFuture
import java.util.function.Function
import java.util.function.Supplier

fun truth(): Boolean = true

fun supplied(): Boolean = CompletableFuture.supplyAsync(Supplier { truth() }).get()

fun suppliedLiteral(): Any = Supplier { 5 }.get()

fun called(): Boolean = Callable { truth() }.call()

fun mapped(): Int = java.util.Optional.of(1).map { it + 1 }.get()

fun applied(c: CompletableFuture<Boolean>): String = c.thenApply { allowed -> if (allowed) "y" else "n" }.get()

fun explicit(): Any = Supplier<Boolean> { truth() }.get()

fun box(): String {
    if (!supplied()) return "supplied"
    if (suppliedLiteral() != 5) return "suppliedLiteral"
    if (!called()) return "called"
    if (mapped() != 2) return "mapped"
    if (applied(CompletableFuture.completedFuture(true)) != "y") return "applied"
    if (explicit() != true) return "explicit"
    return "OK"
}
