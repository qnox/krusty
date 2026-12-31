interface I { fun f() }
abstract class B : I
interface J : I
sealed class S : I

fun box() = "OK"
