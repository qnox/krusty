use super::*;

#[test]
fn deferred_and_non_backing_field_forward_references_finalize_in_pass_one() {
    let source = "\
class Delegate<T>(private val compute: () -> T) {
    operator fun getValue(thisRef: Any?, property: Any): T = compute()
}
class Keys {
    fun get(name: String): String? = name
}
class Key<T>(val default: Keys.() -> T) {
    operator fun getValue(thisRef: Keys, property: Any): T = default(thisRef)
}
fun <T> key(default: Keys.() -> T) = Key(default)
object KeysHost {
    val holder = Keys()
}
fun interface Box {
    fun get(): Int
}

inline fun <T> myRun(block: () -> T): T = block()
inline fun <T> myCrossinline(crossinline block: () -> T): () -> T = { block() }
inline fun <T> myNoinline(noinline block: () -> T): () -> T = block
inline fun takeSam(box: Box): Int = box.get()
fun <T> nonInline(block: () -> T): T = block()

val Keys.firstKey by key { get(KeysHost.holder.secondKey) }
val Keys.secondKey by key { \"second\" }

val fromPlainLambda = { laterBacking }
val fromCrossinline = myCrossinline { laterBacking }
val fromNoinline = myNoinline { laterBacking }
val fromNonInline = nonInline { laterBacking }
val fromAnonFun = fun(): Int { return laterBacking }
val fromNonInlineAnon = nonInline(fun(): Int { return laterBacking })
val fromSamInline = takeSam { laterBacking }
val fromNestedLambda = myRun { { laterBacking } }
val fromConst = laterConst
val fromGetterOnly = laterGetter
val fromExtensionGetter = KeysHost.holder.laterExtGetter
val fromVarGetterOnly = laterVarGetterOnly
val fromFunCall = laterFun()
val fromObjectMember = LaterObject.member
val fromCallableRef = ::laterBacking
val chainedDeferred = { middleProp }
val middleProp = laterConst

fun readLateinit(): String = laterLateinit
fun laterFun(): Int = 7

object LaterObject {
    val member: Int = 8
}

val laterBacking = 1
const val laterConst = 2
val laterGetter: Int
    get() = 3
val Keys.laterExtGetter: Int
    get() = 4
var laterVarGetterOnly: Int
    get() = 5
    set(_) {}
lateinit var laterLateinit: String
";
    let inputs = [SourceInput::kotlin(source).with_file_stem("DeferredForwardRefs")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );

    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    assert!(analysis.streamed.is_some(), "Pass 1 must finalize");
    let census = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}

#[test]
fn eager_top_level_forward_references_report_exact_uninitialized_diagnostics() {
    let cases = [
        (
            "InlineRun",
            "inline fun <T> myRun(block: () -> T): T = block()\n\
             val eager = myRun { later }\n\
             val later = 1",
            "later",
        ),
        (
            "DelegateArg",
            "class Delegate<T>(val v: T) {\n\
                 operator fun getValue(thisRef: Any?, property: Any): T = v\n\
             }\n\
             val eager by Delegate(later)\n\
             val later = 1",
            "later",
        ),
        (
            "ExtDelegateArg",
            "class Keys\n\
             class Key<T>(val v: T) {\n\
                 operator fun getValue(thisRef: Keys, property: Any): T = v\n\
             }\n\
             val Keys.eager by Key(later)\n\
             val later = 1",
            "later",
        ),
        (
            "TargetDelegated",
            "class Delegate<T>(val v: T) {\n\
                 operator fun getValue(thisRef: Any?, property: Any): T = v\n\
             }\n\
             val eager = later\n\
             val later by Delegate(1)",
            "later",
        ),
        (
            "InvokeProp",
            "val eager = later()\n\
             val later = { 1 }",
            "later",
        ),
        (
            "BackingVar",
            "val eager = later\n\
             var later = 1",
            "later",
        ),
    ];

    for (stem, source, target_name) in cases {
        let inputs = [SourceInput::kotlin(source).with_file_stem(stem)];
        let mut diagnostics = DiagSink::new();
        let analysis = analyze_source_set_in(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
            &Session::default(),
            &mut diagnostics,
        );

        let streamed = analysis
            .streamed
            .as_ref()
            .expect("failed forward read must retain Pass-1 diagnostic state");
        assert!(streamed.diagnostic_recovery, "{stem}");
        let start = source
            .match_indices(target_name)
            .next()
            .expect("target reference in source")
            .0 as u32;
        let expected_span = Span::new(start, start + target_name.len() as u32);
        let expected_msg = format!("Variable '{target_name}' must be initialized.");
        assert_eq!(
            diagnostics
                .diags
                .iter()
                .map(|diagnostic| (diagnostic.file, diagnostic.span, diagnostic.msg.clone()))
                .collect::<Vec<_>>(),
            vec![(0, expected_span, expected_msg)],
            "unexpected diagnostics for {stem}",
        );
    }
}
