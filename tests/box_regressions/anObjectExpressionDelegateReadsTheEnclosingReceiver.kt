// WITH_STDLIB
// A constructor evaluates its class's delegate expressions before the instance exists. Every
// receiver such an expression reads is an enclosing one, carried into the constructor, and never
// the object being built: for an object expression and for a local class alike.

interface Named {
    fun name(): String
}

object Ok : Named {
    override fun name() = "OK"
}

class Holder(val held: Named)

fun Named.wrapped(): Named = object : Named by this {}

fun Named.labeled(): Named = object : Named by this@labeled {}

fun Named.inArgument(): Named = object : Named by identity(this) {}

fun identity(value: Named): Named = value

fun Holder.throughMember(): Named = object : Named by held {}

fun Named.alsoInAMethod(): Named = object : Named by this@alsoInAMethod {
    override fun name() = this@alsoInAMethod.name()
}

fun fromALambdaReceiver(): Named = with(Ok) { object : Named by this@with {} }

fun fromABareLambdaReceiver(): Named = with(Ok) { object : Named by this {} }

fun insideTheDelegate(): Named = object : Named by with(Ok, { this }) {}

fun Named.throughALocalClass(): Named {
    class Delegating : Named by this
    return Delegating()
}

class Self : Named {
    override fun name() = "OK"

    fun delegating(): Named {
        class Delegating : Named by this@Self
        return Delegating()
    }

    fun delegatingToThis(): Named {
        class Delegating : Named by this
        return Delegating()
    }
}

class Outer(val own: Named) {
    fun Holder.both(): Named = object : Named by pick(held, own) {}

    fun both() = Holder(Ok).both()

    fun pick(first: Named, second: Named) = if (first === second) first else second
}

fun box(): String {
    val all = listOf(
        Ok.wrapped(),
        Ok.labeled(),
        Ok.inArgument(),
        Holder(Ok).throughMember(),
        Ok.alsoInAMethod(),
        fromALambdaReceiver(),
        fromABareLambdaReceiver(),
        insideTheDelegate(),
        Outer(Ok).both(),
        Ok.throughALocalClass(),
        Self().delegating(),
        Self().delegatingToThis(),
    )
    val names = all.joinToString("") { it.name() }
    return if (names == "OK".repeat(all.size)) "OK" else names
}
