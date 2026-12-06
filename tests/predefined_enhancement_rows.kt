import java.lang.ref.Reference
import java.util.Collection
import java.util.LinkedHashMap
import java.util.LinkedHashSet
import java.util.LinkedList
import java.util.List
import java.util.Optional
import java.util.Spliterator
import java.util.function.BiConsumer
import java.util.function.BiFunction
import java.util.function.BiPredicate
import java.util.function.Consumer
import java.util.function.Function
import java.util.function.Predicate
import java.util.function.Supplier
import java.util.stream.Stream

fun emptyBad(): Optional<String?> = Optional.empty<String?>()
fun ofBad(x: String?): Optional<String> = Optional.of<String>(x)
fun ofNull(): Optional<String> = Optional.of<String>(null)
fun getExact(o: Optional<String?>): String = o.get()
fun ifNull(o: Optional<String>) { o.ifPresent(null) }
fun ifInt(o: Optional<String>, c: Consumer<Int>) { o.ifPresent(c) }
fun ifValue(o: Optional<String?>) { o.ifPresent { val s: String = it } }
fun refGet(r: Reference<String>): String = r.get()
fun predNull(p: Predicate<String>, x: String?) = p.test(x)
fun bipredNull(p: BiPredicate<String, Int>, x: String?) = p.test(x, 1)
fun consNull(c: Consumer<String>, x: String?) { c.accept(x) }
fun biconsNull(c: BiConsumer<String, Int>, x: String?) { c.accept(x, 1) }
fun fnRet(f: Function<String?, String?>): String = f.apply(null)
fun fnResult(f: Function<String, String>): Int = f.apply("ok")
fun bifnRet(f: BiFunction<String, Int, String?>): String = f.apply("a", 1)
fun bifnResult(f: BiFunction<String, Int, String>): Int = f.apply("ok", 1)
fun sup(s: Supplier<String?>): String = s.get()
fun split(i: java.lang.Iterable<String?>): Spliterator<String> = i.spliterator()
fun streamBad(c: Collection<String?>): Stream<String> = c.stream()
fun pstreamBad(c: Collection<String?>): Stream<String> = c.parallelStream()
fun llAdd(xs: LinkedList<String>, x: String?) { xs.addFirst(x); xs.addLast(x) }
fun llRem(xs: LinkedList<String?>): String = xs.removeFirst()
fun llRemL(xs: LinkedList<String?>): String = xs.removeLast()
fun lhsAdd(xs: LinkedHashSet<String>, x: String?) { xs.addFirst(x); xs.addLast(x) }
fun lhsRem(xs: LinkedHashSet<String?>): String = xs.removeFirst()
fun lhsRemL(xs: LinkedHashSet<String?>): String = xs.removeLast()
fun lhsGet(xs: LinkedHashSet<String?>): String = xs.getFirst()
fun lhsGetL(xs: LinkedHashSet<String?>): String = xs.getLast()
fun lhmPut(m: LinkedHashMap<String, String>, k: String?, v: String?): String? = m.putFirst(k, v)
fun lhmRet(m: LinkedHashMap<String, String>): String = m.putLast("a", "b")
fun listRem(xs: List<String?>): String = xs.removeFirst()
fun iterNull(i: Iterator<String>) { i.forEachRemaining(null) }
fun iterInt(i: Iterator<String>, c: Consumer<Int>) { i.forEachRemaining(c) }
fun iterJavaNull(i: java.util.Iterator<String>) { i.forEachRemaining(null) }
fun iterJava(i: java.util.Iterator<String>, c: Consumer<Int>) { i.forEachRemaining(c) }
fun mutNull(i: MutableIterator<String>) { i.forEachRemaining(null) }
fun mutInt(i: MutableIterator<String>, c: Consumer<Int>) { i.forEachRemaining(c) }
