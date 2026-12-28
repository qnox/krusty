// WITH_STDLIB
// The marker accessor of a secondary constructor taking a value class carries the constructor's
// parameter annotations, behind the synthetic outer instance of an inner class.
@Retention(AnnotationRetention.RUNTIME)
annotation class Kept

@Retention(AnnotationRetention.BINARY)
annotation class Recorded

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

class Holder {
    var text = ""

    constructor(@Kept count: Count, @Recorded name: String, plain: Any?) {
        text = name
    }
}

class Outer {
    inner class Entry {
        var text = ""

        constructor(@Kept count: Count, @Recorded name: String) {
            text = name
        }
    }
}

fun box(): String = Holder(Count(1), "O", null).text + Outer().Entry(Count(2), "K").text
