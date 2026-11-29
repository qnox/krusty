class Holder {
    var stored = 1

    inline var counter: Int
        get() = stored
        set(value) {
            stored = value
        }

    inline val doubled: Int get() = stored * 2

    var plain: Int
        inline get() = stored + 1
        set(value) {
            stored = value
        }

    inline val Int.shifted: Int get() = this + stored
}

fun box(): String = if (Holder().stored == 1) "OK" else "fail"
