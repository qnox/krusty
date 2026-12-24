// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `null` passed to a Java method's platform type variable takes the call's
// expected type. `CompletableFuture.completedFuture(null)` expected as `Future<String?>` is that
// future, and its result is null.

import java.util.concurrent.CompletableFuture
import java.util.concurrent.Future

fun box(): String {
    val future: Future<String?> = CompletableFuture.completedFuture(null)
    return if (future.get() == null) "OK" else "fail"
}
