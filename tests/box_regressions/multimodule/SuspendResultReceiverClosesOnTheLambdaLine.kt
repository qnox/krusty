// MODULE: lib
// FILE: Library.kt
package fixtures

class Credential(val fingerprint: String)

interface Session {
    suspend fun addKey(label: String): Credential
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

// A `runCatching` lambda ends in `also` on a suspension result. The result is `Object` until the
// lambda's own return casts it, and kotlinc casts before it writes the lambda's closing line, so the
// `nop` after the cast keeps that line.
suspend fun add(session: Session, audit: MutableList<String>): Result<Credential> =
    runCatching {
        session.addKey("a").also { audit.add(it.fingerprint) }
    }

fun box(): String {
    val audit = ArrayList<String>()
    var result: Result<Credential>? = null
    val session = object : Session {
        override suspend fun addKey(label: String) = Credential("fp-$label")
    }
    suspend { add(session, audit) }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrNull() })
    val fingerprint = result?.getOrNull()?.fingerprint
    return if (fingerprint == "fp-a" && audit == listOf("fp-a")) "OK" else "fail: $fingerprint $audit"
}
