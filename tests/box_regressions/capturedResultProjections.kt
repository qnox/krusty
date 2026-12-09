class Bound<T : Any>(val value: T)
class MaybeBound<T>(val value: T)
class Wrapper<T>(val value: T)

fun <T : Any> Bound<T>.wrapped(): Wrapper<T> = Wrapper(value)

fun <T> MaybeBound<T>.nonNullWrapped(): Wrapper<T & Any>? {
    val value = value ?: return null
    return Wrapper(value)
}

fun <T> MaybeBound<T>.wrapped(): Wrapper<T> = Wrapper(value)

fun bounded(value: Bound<*>) = value.wrapped()
fun boundedExplicit(value: Bound<*>): Wrapper<*> = value.wrapped()
fun narrowed(value: MaybeBound<*>) = value.nonNullWrapped()
fun unspecified(value: MaybeBound<*>) = value.wrapped()
fun mapped(values: List<MaybeBound<*>>) = values.mapNotNull { it.nonNullWrapped() }

class Slot<T>(val value: T) {
    fun checked(): Slot<T & Any>? {
        val item = value ?: return null
        return Slot(item)
    }
    fun wrappedMember(): Wrapper<T & Any>? {
        val item = value ?: return null
        return Wrapper(item)
    }
    fun explicit(): Wrapper<*>? = wrappedMember()
}
fun <T> Slot<T>.checkedExtension(): Slot<T & Any>? {
    val item = value ?: return null
    return Slot(item)
}
fun <T> Slot<T>.wrappedExtension(): Wrapper<T & Any>? {
    val item = value ?: return null
    return Wrapper(item)
}
fun memberOwner(value: Slot<*>) = value.checked()
fun memberDistinct(value: Slot<*>) = value.wrappedMember()
fun memberExplicit(value: Slot<*>) = value.explicit()
fun memberOut(value: Slot<out String?>) = value.wrappedMember()
fun memberIn(value: Slot<in String>) = value.wrappedMember()
fun extensionOut(value: Slot<out String?>) = value.wrappedExtension()
fun extensionIn(value: Slot<in String>) = value.wrappedExtension()
class Producer<out T>(val value: T)
fun <T> Slot<T>.narrowProducer(): Producer<T & Any>? {
    val item = value ?: return null
    return Producer(item)
}
fun <T> Slot<T>.narrowConsumer(): Consumer<T & Any> = Consumer()
fun inNullable(value: Slot<in String?>) = value.wrappedExtension()
fun outCovariant(value: Slot<out String?>) = value.narrowProducer()
fun inCovariant(value: Slot<in String?>) = value.narrowProducer()
fun outContravariant(value: Slot<out String?>) = value.narrowConsumer()
fun inContravariant(value: Slot<in String?>) = value.narrowConsumer()
fun extensionOwner(value: Slot<*>) = value.checkedExtension()
fun extensionDistinct(value: Slot<*>) = value.wrappedExtension()
fun memberOwnerMap(values: List<Slot<*>>) = values.mapNotNull { it.checked() }
fun memberDistinctMap(values: List<Slot<*>>) = values.mapNotNull { it.wrappedMember() }
fun extensionOwnerMap(values: List<Slot<*>>) = values.mapNotNull { it.checkedExtension() }
fun extensionDistinctMap(values: List<Slot<*>>) = values.mapNotNull { it.wrappedExtension() }

class PairSlot<A, B>(val first: A, val second: B) {
    fun same(): PairSlot<A, B> = this
    fun swap(): PairSlot<B, A> = PairSlot(second, first)
    fun sameNested(): List<PairSlot<A, B>> = listOf(this)
    fun cross(): PairSlot<A, A> = PairSlot(first, first)
}
fun samePartial(value: PairSlot<*, String>) = value.same()
fun swapPartial(value: PairSlot<*, String>) = value.swap()
fun sameNestedPartial(value: PairSlot<*, String>) = value.sameNested()
fun crossPartial(value: PairSlot<*, String>) = value.cross()
open class Base<T>(val value: T) {
    fun sameBase(): Base<T> = this
    fun wrappedBase(): Wrapper<T> = Wrapper(value)
    val wrappedProperty: Wrapper<T> get() = Wrapper(value)
}
class Sub<T>(value: T) : Base<T>(value)
fun inheritedSame(value: Sub<*>) = value.sameBase()
fun inheritedOther(value: Sub<*>) = value.wrappedBase()
fun inheritedProperty(value: Sub<*>) = value.wrappedProperty
fun propertyDirect(value: Base<*>) = value.wrappedProperty
fun <T> fromArgument(value: Slot<T>): Wrapper<T> = Wrapper(value.value)
fun <T> preserveArgument(value: Slot<T>): Slot<T> = value
fun argumentDistinct(value: Slot<*>) = fromArgument(value)
fun argumentSame(value: Slot<*>) = preserveArgument(value)

class TextBound<T : CharSequence>(val value: T)
fun <T : CharSequence> wrapBounded(value: TextBound<T>): Wrapper<T> = Wrapper(value.value)
fun boundedRead(value: TextBound<*>) = wrapBounded(value)

class Consumer<in T>
fun <T : CharSequence> wrapNested(value: TextBound<T>): Wrapper<Wrapper<T>> = Wrapper(Wrapper(value.value))
fun <T : CharSequence> listNested(value: TextBound<T>): List<Wrapper<T>> = listOf(Wrapper(value.value))
fun <T : CharSequence> consumeNested(value: TextBound<T>): Consumer<Wrapper<T>> = Consumer()
fun invariantNestedRead(value: TextBound<*>) = wrapNested(value)
fun covariantNestedRead(value: TextBound<*>) = listNested(value)
fun contravariantNestedRead(value: TextBound<*>) = consumeNested(value)

fun <T> collect(emit: MutableList<T>.() -> Unit): List<T> {
    val list = mutableListOf<T>()
    list.emit()
    return list
}
fun combined(left: Slot<*>, right: Slot<*>) = collect {
    add(fromArgument(left))
    add(fromArgument(right))
}

fun box(): String {
    val slot = Slot("OK")
    check(memberOwner(slot)?.value == "OK")
    check(memberOut(slot)?.value == "OK")
    check(memberIn(slot)?.value == "OK")
    check(extensionOut(slot)?.value == "OK")
    check(extensionIn(slot)?.value == "OK")
    check(extensionDistinctMap(listOf(slot)).single().value == "OK")
    val combined = combined(Slot("O"), Slot("K"))
    check(combined[0].value == "O" && combined[1].value == "K")
    val pair = PairSlot("O", "K")
    val swapped = swapPartial(pair)
    return swapped.second.toString() + swapped.first
}
