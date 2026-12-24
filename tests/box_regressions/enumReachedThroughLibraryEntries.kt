// WITH_STDLIB
// The library's default random source reaches an enum only through its implicit `entries`, whose
// synthetic body calls the entries factory; the factory's own members need checked edges.
import kotlin.random.Random

fun box(): String {
    if (Random.nextInt(1) != 0) return "FAIL nextInt"
    val flag = Random.nextBoolean()
    return if (flag || !flag) "OK" else "FAIL"
}
