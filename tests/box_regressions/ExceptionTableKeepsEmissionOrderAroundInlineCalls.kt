// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the exception table order is JVM bytecode.

import java.io.*

var log = ""

fun note(s: String) {
    log += s
}

fun normalized(s: String): String? = s.ifEmpty { null }

fun finishesWithANothingCall(x: String): String {
    try {
        val value = x.let { error("never $it") }
        return value
    } finally {
        runCatching { note("f") }
            .onFailure { ex -> note("failed ${ex.message}") }
    }
}

fun returnsAfterAnInlineCall(x: String): String {
    try {
        val value = x.let { normalized(it) ?: "none" }
        return value
    } finally {
        runCatching { note("g") }
            .onFailure { ex -> note("failed ${ex.message}") }
    }
}

fun letWithTryFinally(x: String): String =
    x.let { try { it.trim() } finally { runCatching { note("l") } } }

fun f1(r: BufferedReader): String =
    r.use { try { r.readLine() ?: return "" } finally { runCatching { r.close() } } }

fun f2(r: BufferedReader): String =
    r.use { try { r.readLine() } finally { runCatching { r.close() } } }

fun f3(r: BufferedReader): String {
    r.use { try { return r.readLine() } finally { try { r.close() } catch (e: Exception) { println("k") } } }
}

fun f4(r: BufferedReader) {
    r.use { try { println(r) } catch (e: IOException) { println("z") } finally { runCatching { r.close() } } }
}

fun box(): String {
    try {
        finishesWithANothingCall("a")
        return "no error"
    } catch (_: IllegalStateException) {
    }
    if (returnsAfterAnInlineCall("") != "none") return "none"
    if (returnsAfterAnInlineCall("b") != "b") return "value"
    if (letWithTryFinally(" x ") != "x") return "let"
    if (f1(BufferedReader(StringReader(""))) != "") return "f1empty"
    if (f1(BufferedReader(StringReader("a"))) != "a") return "f1a"
    if (f2(BufferedReader(StringReader("b"))) != "b") return "f2"
    if (f3(BufferedReader(StringReader("c"))) != "c") return "f3"
    f4(BufferedReader(StringReader("d")))
    return if (log == "fggl") "OK" else "fail $log"
}
