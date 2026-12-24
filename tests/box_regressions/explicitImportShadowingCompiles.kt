// The full-compile contract: the imported class is the one actually constructed, so the module
// emits classes rather than failing on the sibling's parameter names.
// FILE: Payload.kt
package app.dto
data class Payload(val alpha: String, val beta: String)
// FILE: Local.kt
package app.ctl
data class Payload(val gamma: String)
// FILE: Use.kt
package app.ctl
import app.dto.Payload
fun make(): Payload = Payload(alpha = "a", beta = "b")
fun box(): String = if (make().alpha == "a") "OK" else "wrong class"
