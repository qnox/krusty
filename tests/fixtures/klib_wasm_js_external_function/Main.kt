import fixture.host.absent
import fixture.host.counted
import fixture.host.described
import fixture.host.flipped
import fixture.host.greeting
import fixture.host.mapped
import fixture.host.narrowCallback
import fixture.host.narrow
import fixture.host.ran
import fixture.host.recorded
import fixture.host.sum

fun main() {
    recorded()
    println(
        if (sum() == 7 && greeting() == "hello krusty" && !flipped() && narrow() == -1 && counted() == 42 &&
            ran() == 11 && mapped() == 109 && described() == "KOTLIN:true" && absent() && narrowCallback() == -1001
        ) "OK" else "FAIL"
    )
}
