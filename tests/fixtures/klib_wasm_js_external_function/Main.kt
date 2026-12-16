import fixture.host.counted
import fixture.host.flipped
import fixture.host.greeting
import fixture.host.narrow
import fixture.host.recorded
import fixture.host.sum

fun main() {
    recorded()
    println(
        if (sum() == 7 && greeting() == "hello krusty" && !flipped() && narrow() == -1 && counted() == 42) "OK" else "FAIL"
    )
}
