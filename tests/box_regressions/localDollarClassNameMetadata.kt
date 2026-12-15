// TARGET_BACKEND: JVM_IR, WASM
// PLATFORM-SPECIFIC: kotlinc-native rejects `$` in backticked identifiers (`name contains illegal
// characters: "$"`), while JVM and Wasm accept it.
// WITH_STDLIB
package sample

enum class Choice {
    `ENTRY$part` {
        val storage: String
            get() {
                class `Inner$part`(val tag: String)
                return `Inner$part`("entry-getter").tag
            }

        override fun probe(): String = storage
    };

    abstract fun probe(): String
}

enum class `Host$Top` {
    `ENTRY$part` {
        inner class `Inner$part`(val tag: String)

        override fun probe(): String = `Inner$part`("entry-member").tag
    };

    abstract fun probe(): String
}

fun foo(): String {
    open class OuterLocal {
        inner class `Inner$part`(val tag: String)

        fun mark(): String = `Inner$part`("local-nested").tag
    }
    return OuterLocal().mark()
}

fun box(): String {
    val c = Choice.`ENTRY$part`.probe()
    if (c != "entry-getter") return "fail choice: $c"
    val h = `Host$Top`.`ENTRY$part`.probe()
    if (h != "entry-member") return "fail host: $h"
    val l = foo()
    if (l != "local-nested") return "fail local: $l"
    return "OK"
}
