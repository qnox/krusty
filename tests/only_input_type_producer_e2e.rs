//! An `@OnlyInputTypes` variable may be solved by a result-only producer's completed type.
//!
//! `assertEquals(emptyList(), calls)` with `calls: MutableList<String>` solves `T = List<String>`.
//! That is an input type: `emptyList()` is completed to `List<String>`, the type it has once the
//! call is solved. The witness search only saw its provisional `List<T>`, so neither occurrence
//! admitted both arguments and every `assertEquals` overload was rejected.

use super::common;

const SOURCE: &str = r#"
import kotlin.test.assertEquals

class Recorder {
    val calls = mutableListOf<String>()
    val sizes = mutableMapOf<String, Int>()
}

fun box(): String {
    val recorder = Recorder()
    assertEquals(emptyList(), recorder.calls, "no calls yet")
    assertEquals(recorder.calls, emptyList())
    assertEquals(listOf(), recorder.calls)
    assertEquals(emptyMap(), recorder.sizes)
    recorder.calls += "a"
    assertEquals(listOf("a"), recorder.calls)
    return "OK"
}
"#;

#[test]
fn a_result_only_producer_witnesses_the_only_input_type() {
    let test_jar = common::kotlin_test_jar()
        .expect("no kotlin-test jar found; provision the reference toolchain (`just` fetches it)");
    common::assert_classes_identical_to_kotlinc_against(
        "OnlyInputTypeProducer",
        SOURCE,
        &["OnlyInputTypeProducerKt", "Recorder"],
        std::slice::from_ref(&test_jar),
    );
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(
            SOURCE,
            "OnlyInputTypeProducer",
            &[common::stdlib_jar(), test_jar, jdk.clone()],
            Some(jdk.as_path()),
        ),
        "OK"
    );
}

#[test]
fn a_java_wildcard_read_witnesses_the_only_input_type() {
    // PLATFORM-SPECIFIC: the platform type and wildcard come from Java classfile signatures.
    let java = [
        (
            "javax/annotation/Nullable.java".to_owned(),
            "package javax.annotation;\n\
             @java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME)\n\
             public @interface Nullable {}"
                .to_owned(),
        ),
        (
            "Entry.java".to_owned(),
            r#"
public final class Entry {
    public static final class Value<T> {
        private final T value;
        public Value(T value) { this.value = value; }
        public T getValue() { return value; }
    }

    private final Value<?> body;
    public Entry(Value<?> body) { this.body = body; }
    @javax.annotation.Nullable public Value<?> getBody() { return body; }
    public Value<?> getPlatformBody() { return body; }
    public Value<? extends Number> getNumber() { return new Value<>(2); }
}
"#
            .to_owned(),
        ),
    ];
    let source = r#"
import kotlin.test.assertEquals

fun box(): String {
    val entry = Entry(Entry.Value("OK"))
    assertEquals("OK", entry.body?.value)
    assertEquals("OK", entry.platformBody?.value)
    val observed = entry.body?.value
    assertEquals("OK", observed)
    assertEquals<Any?>("OK", entry.body?.value)
    return "OK"
}
"#;
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac compiles the wildcard fixture");
    let test_jar =
        common::kotlin_test_jar().expect("the reference distribution supplies kotlin-test");
    let oracle_classpath = [library.clone(), test_jar.clone()];
    assert_eq!(
        common::kotlinc_box_result_with_classpath(source, &oracle_classpath),
        "OK"
    );
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(
            source,
            "OnlyInputWildcardRead",
            &[library, test_jar, common::stdlib_jar(), jdk.clone()],
            Some(jdk.as_path()),
        ),
        "OK"
    );

    let invalid = r#"import kotlin.test.assertEquals

fun invalid(entry: Entry) {
    assertEquals("no", entry.number?.value)
}
"#;
    let diagnostics =
        common::compiler_diagnostics(&[("InvalidWitness.kt", invalid)], &oracle_classpath);
    let expected = [super::diagnostics_parity_support::ObservedError {
        file: "InvalidWitness.kt".to_owned(),
        line: 4,
        column: 5,
        message: "type inference failed. The value of the type parameter 'T' must be mentioned in input types (argument types, receiver type, or expected type). Try to specify it explicitly.".to_owned(),
    }];
    assert_ne!(diagnostics.reference_code, 0);
    assert_ne!(diagnostics.krusty_code, 0);
    assert_eq!(
        super::diagnostics_parity_support::errors(&diagnostics.reference_stderr),
        expected
    );
    assert_eq!(
        super::diagnostics_parity_support::errors(&diagnostics.krusty_stderr),
        expected
    );
}
