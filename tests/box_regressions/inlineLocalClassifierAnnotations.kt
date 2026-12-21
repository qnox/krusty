@Retention(AnnotationRetention.RUNTIME)
annotation class Tag(val name: String)

@Retention(AnnotationRetention.RUNTIME)
annotation class PropTag(val name: String)

@Retention(AnnotationRetention.RUNTIME)
annotation class ParamTag(val name: String)

interface S<E> {
    fun ser(value: E): String
}

fun callBefore(): String {
    val base = object : S<String> {
        override fun ser(value: String): String = value
    }
    return base.bind { "before" }.ser("ignored")
}

inline fun <E> S<E>.bind(crossinline getter: () -> E): S<E> {
    return object : S<E> {
        @PropTag("tag")
        val label: String
            get() = "B"

        @Tag("ser-method")
        @Suppress("UNCHECKED_CAST")
        override fun ser(@ParamTag("p") value: E): String = label + ":" + this@bind.ser(getter())
    }
}

inline fun bindStored(): S<String> {
    return object : S<String> {
        @PropTag("stored")
        val label: String = "P"

        @Tag("stored-ser")
        override fun ser(@ParamTag("s") value: String): String = "$label:$value"
    }
}

class Host {
    annotation class MemberTag(val label: String)

    companion object {
        const val LABEL = "host"
    }

    fun other(): Int = 1

    inline fun <E> bindMember(crossinline getter: () -> E): S<E> {
        return object : S<E> {
            @MemberTag(LABEL)
            @Suppress("UNCHECKED_CAST")
            override fun ser(value: E): String = "M:" + getter().toString()
        }
    }
}

class HostNoOther {
    inline fun <E> bindStandalone(crossinline getter: () -> E): S<E> {
        return object : S<E> {
            @Tag("standalone-member")
            @Suppress("UNCHECKED_CAST")
            override fun ser(value: E): String = "S:" + getter().toString()
        }
    }
}

inline val S<String>.wrapped: S<String>
    get() {
        return object : S<String> {
            @Tag("val-getter")
            @Suppress("UNCHECKED_CAST")
            override fun ser(value: String): String = "W:" + this@wrapped.ser(value)
        }
    }

fun box(): String {
    val base = object : S<String> {
        override fun ser(value: String): String = value
    }
    val before = callBefore()
    val after = base.bind { "after" }.ser("ignored")
    val stored = bindStored().ser("ok")
    val member = Host().bindMember { "m" }.ser("ignored")
    val standalone = HostNoOther().bindStandalone { "k" }.ser("ignored")
    if (before != "B:before") return "fail before: $before"
    if (after != "B:after") return "fail after: $after"
    if (stored != "P:ok") return "fail stored: $stored"
    if (member != "M:m") return "fail member: $member"
    if (standalone != "S:k") return "fail standalone: $standalone"
    if (Host().other() != 1) return "fail other"
    return "OK"
}
