// FILE: Left.kt
package left

class Token

// FILE: Right.kt
package right

class Token

// FILE: Main.kt
import left.Token as LeftToken
import right.Token as RightToken

typealias AliasToken = left.Token

fun box(): String = if (AliasToken::class == LeftToken::class &&
    LeftToken::class != RightToken::class) "OK" else "FAIL"
