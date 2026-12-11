interface SearchParameters<R>
interface Query<Result>
class XResult<out R>(val value: R)

typealias Transformation<B, R> = (B) -> Collection<R>
typealias XTransformation<B, R> = Transformation<B, XResult<R>>

fun <R> idTransform(): XTransformation<R, R> = { listOf(XResult(it)) }

class Requests<out R>(
    val parametersRequests: Collection<ParametersRequest<*, R>> = emptyList(),
    val queryRequests: Collection<QueryRequest<*, R>> = emptyList(),
)

class ParametersRequest<B, out R>(
    val params: SearchParameters<out B>,
    val transformation: XTransformation<B, R>,
)

class QueryRequest<B, out R>(
    val query: Query<out B>,
    val transformation: XTransformation<B, R>,
)

class SearchParametersQuery<R>(
    private val myParameters: SearchParameters<out R>,
) {
    fun decompose(): Requests<R> {
        return Requests(parametersRequests = listOf(ParametersRequest(myParameters, idTransform())))
    }
}

fun <T> decomposeQuery(query: Query<T>): Requests<T> {
    return Requests(queryRequests = listOf(QueryRequest(query, idTransform())))
}

class PairBox<in A, out B>(val convert: (A) -> B)
fun <T> idPair(): PairBox<T, T> = PairBox { it }
class PairReq<B, out R>(val params: SearchParameters<out B>, val t: PairBox<B, R>)
class CovReq<B, out R>(val params: SearchParameters<out B>, val t: (B) -> Collection<XResult<R>>)
class CovReqRev<B, out R>(val t: (B) -> Collection<XResult<R>>, val params: SearchParameters<out B>)

fun <B, R> mkPair(p: SearchParameters<out B>, t: PairBox<B, R>) = PairReq(p, t)
fun <B, R> mkCov(p: SearchParameters<out B>, t: (B) -> Collection<XResult<R>>) = CovReq(p, t)
fun <B, R> mkCovRev(t: (B) -> Collection<XResult<R>>, p: SearchParameters<out B>) = CovReqRev(t, p)

fun starCovCtor(p: SearchParameters<out String>): CovReq<*, String> = CovReq(p, idTransform())
fun starCovFn(p: SearchParameters<out String>): CovReq<*, String> = mkCov(p, idTransform())
fun starPairCtor(p: SearchParameters<out String>): PairReq<*, String> = PairReq(p, idPair())
fun starPairFn(p: SearchParameters<out String>): PairReq<*, String> = mkPair(p, idPair())

fun outAnyCovCtor(p: SearchParameters<out String>): CovReq<out Any?, String> = CovReq(p, idTransform())
fun outAnyCovFn(p: SearchParameters<out String>): CovReq<out Any?, String> = mkCov(p, idTransform())
fun outSeqCovCtor(p: SearchParameters<out String>): CovReq<out CharSequence, String> = CovReq(p, idTransform())
fun outSeqCovFn(p: SearchParameters<out String>): CovReq<out CharSequence, String> = mkCov(p, idTransform())

fun revStarCtor(p: SearchParameters<out String>): CovReqRev<*, String> = CovReqRev(idTransform(), p)
fun revStarFn(p: SearchParameters<out String>): CovReqRev<*, String> = mkCovRev(idTransform(), p)
fun revOutSeqCtor(p: SearchParameters<out String>): CovReqRev<out CharSequence, String> = CovReqRev(idTransform(), p)
fun revOutSeqFn(p: SearchParameters<out String>): CovReqRev<out CharSequence, String> = mkCovRev(idTransform(), p)

class Box<T>(val value: T)
fun <T> boxOf(value: T): Box<T> = Box(value)
fun outLambdaFn(): Box<out (String) -> Int> = boxOf { s -> s.length }
fun outLambdaCtor(): Box<out (String) -> Int> = Box { s -> s.length }
fun <T> unwrapBox(b: Box<T>): T = b.value

fun <B, R> applyTransform(req: ParametersRequest<B, R>, input: B): R =
    req.transformation(input).first().value

fun <B, R> applyQuery(req: QueryRequest<B, R>, input: B): R =
    req.transformation(input).first().value

fun box(): String {
    val sp = object : SearchParameters<String> {}
    val q = object : Query<String> {}
    val reqs = SearchParametersQuery(sp).decompose()
    if (reqs.parametersRequests.size != 1) return "size"
    val d = decomposeQuery(q)
    if (d.queryRequests.size != 1) return "qsize"
    if (starCovCtor(sp).params !== sp) return "starCovCtor"
    if (starCovFn(sp).params !== sp) return "starCovFn"
    if (starPairCtor(sp).params !== sp) return "starPairCtor"
    if (starPairFn(sp).params !== sp) return "starPairFn"
    if (outAnyCovCtor(sp).params !== sp) return "outAnyCovCtor"
    if (outAnyCovFn(sp).params !== sp) return "outAnyCovFn"
    if (outSeqCovCtor(sp).params !== sp) return "outSeqCovCtor"
    if (outSeqCovFn(sp).params !== sp) return "outSeqCovFn"
    if (revStarCtor(sp).params !== sp) return "revStarCtor"
    if (revStarFn(sp).params !== sp) return "revStarFn"
    if (revOutSeqCtor(sp).params !== sp) return "revOutSeqCtor"
    if (revOutSeqFn(sp).params !== sp) return "revOutSeqFn"
    if (unwrapBox(outLambdaFn())("ok") != 2) return "outLambdaFn"
    if (unwrapBox(outLambdaCtor())("yes") != 3) return "outLambdaCtor"
    return "OK"
}
