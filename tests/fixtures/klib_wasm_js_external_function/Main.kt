import fixture.host.absent
import fixture.host.bridgedCounter
import fixture.host.castCounter
import fixture.host.chars
import fixture.host.counterAsAny
import fixture.host.composed
import fixture.host.counted
import fixture.host.described
import fixture.host.factory
import fixture.host.flipped
import fixture.host.functionResult
import fixture.host.hostFunctionText
import fixture.host.greeting
import fixture.host.longs
import fixture.host.mapped
import fixture.host.narrowCallback
import fixture.host.narrow
import fixture.host.nullableCallback
import fixture.host.nullableScalars
import fixture.host.privateSum
import fixture.host.privateTick
import fixture.host.ran
import fixture.host.recorded
import fixture.host.referenceCallback
import fixture.host.sum
import fixture.host.unsigned
import fixture.host.wide

external interface SourceCounter

fun sourceCastKeepsHostValue(): Boolean {
    val value = counterAsAny()
    return (value as SourceCounter) === value
}

fun main() {
    recorded()
    println(
        if (sum() == 7 && greeting() == "hello krusty" && !flipped() && narrow() == -1 && counted() == 42 &&
            ran() == 11 && mapped() == 109 && described() == "KOTLIN:true" && absent() &&
            chars() == 'b' && longs() == 5_000_000_001L && unsigned() == 4_000_000_001u &&
            wide() == 18_446_744_073_709_551_615uL &&
            privateSum() == 42 && privateTick() == 3 && narrowCallback() == -1001 &&
            nullableScalars() && nullableCallback() == 1 && castCounter() == 42 && bridgedCounter() == 42 &&
            sourceCastKeepsHostValue() && referenceCallback() == 1 && composed() == 12 &&
            hostFunctionText() == "fixture.host.__JsClosureToKotlinClosure_((Int)->Int)" &&
            functionResult() == 7 && factory() == 21
        ) "OK" else "FAIL"
    )
}
