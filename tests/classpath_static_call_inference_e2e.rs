use super::common;

#[test]
fn property_type_from_a_classpath_static_call() {
    let jdk = common::jdk_modules();
    let stdlib = common::stdlib_jar();
    let java = [
        (
            "Item.java".into(),
            r#"
                package fixtures;
                public final class Item {
                    private final String value;
                    public Item(String value) { this.value = value; }
                    public String getValue() { return value; }
                }
            "#
            .into(),
        ),
        (
            "Provider.java".into(),
            r#"
                package fixtures;
                public final class Provider {
                    public static Item create(String value) { return new Item(value); }
                    public static Item create(Class<?> type) { return new Item(type.getSimpleName()); }
                }
            "#
            .into(),
        ),
        (
            "LocalProvider.java".into(),
            r#"
                package fixtures;
                public final class LocalProvider {
                    public String create(String value) { return "local:" + value; }
                }
            "#
            .into(),
        ),
    ];
    let Some((library, _)) = common::javac_compile(&java, &[]) else {
        return;
    };
    let root = library.parent().map(std::path::Path::to_path_buf);
    let classpath = vec![library, stdlib];
    let source = r#"
        import fixtures.LocalProvider
        import fixtures.Provider

        val top = Provider.create("top")
        val qualified = fixtures.Provider.create("qualified")

        class Holder {
            val member = Provider.create("member")
        }

        class LiteralHolder {
            val product = Provider.create(LiteralHolder::class.java)
        }

        class Shadowed {
            val Provider = LocalProvider()
            val member = Provider.create("member")
        }

        fun box(): String {
            if (top.value != "top") return "top"
            if (qualified.value != "qualified") return "qualified"
            if (Holder().member.value != "member") return "member"
            if (LiteralHolder().product.value != "LiteralHolder") return "literal"
            if (Shadowed().member != "local:member") return "shadowed"
            return "OK"
        }
    "#;
    let classes = common::compile_in_process(source, "Main", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                common::front_end_diagnostics(source, &classpath, Some(jdk.as_path()))
            )
        });
    let output = common::run_box(&classes, "MainKt", &classpath).expect("run box");
    if let Some(root) = root {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_eq!(output.trim(), "OK");
}

#[test]
fn class_literal_binds_nested_java_generic_returns() {
    let jdk = common::jdk_modules();
    let stdlib = common::stdlib_jar();
    let java = [
        (
            "Record.java".into(),
            r#"
                package fixtures;
                import java.util.Map;
                public interface Record {
                    String getLabel();
                    Map<String, Object> getData();
                }
            "#
            .into(),
        ),
        (
            "Store.java".into(),
            r#"
                package fixtures;
                import java.util.Map;
                import java.util.Optional;
                public final class Store {
                    public <T> Optional<T> getValue(String key, Class<T> type) {
                        Record record = new Record() {
                            public String getLabel() { return "sample"; }
                            public Map<String, Object> getData() {
                                return Map.of("code", "value");
                            }
                        };
                        return Optional.of(type.cast(record));
                    }
                    public Optional<Object> anyValue() {
                        return Optional.of("value");
                    }
                }
            "#
            .into(),
        ),
    ];
    let Some((library, _)) = common::javac_compile(&java, &[]) else {
        return;
    };
    let root = library.parent().map(std::path::Path::to_path_buf);
    let classpath = vec![library, stdlib];
    let source = r#"
        import fixtures.Record
        import fixtures.Store

        val topRecord =
            Store()
                .getValue("record", Record::class.java)
                .orElse(null)

        fun box(): String {
            val record =
                Store()
                    .getValue("record", Record::class.java)
                    .orElse(null)

            if (record != null) {
                if (record.label != "sample") return "label"
                if (record.data["code"] != "value") return "data"
            }
            if (topRecord?.label != "sample") return "top-level"
            return "OK"
        }
    "#;
    let classes = common::compile_in_process(source, "Main", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                common::front_end_diagnostics(source, &classpath, Some(jdk.as_path()))
            )
        });
    let output = common::run_box(&classes, "MainKt", &classpath).expect("run box");
    let invalid_source = r#"
        import fixtures.Store

        fun bad(): Int =
            Store()
                .anyValue()
                .orElse("fallback")
                .length
    "#;
    let diagnostics =
        common::front_end_diagnostics(invalid_source, &classpath, Some(jdk.as_path()));
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("unresolved reference 'length'")),
        "Optional<Any>.orElse(String) must remain Any, got {diagnostics:?}"
    );
    if let Some(root) = root {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_eq!(output.trim(), "OK");
}

#[test]
fn generic_extension_property_keeps_nullability_and_kotlin_collection_type() {
    let jdk = common::jdk_modules();
    let stdlib = common::stdlib_jar();
    let Some(library) = common::compile_lib(
        "generic_extension_property",
        r#"
            package fixtures

            class Box<T>(val value: T?)

            val <T> Box<T>.maybe: T?
                get() = value

            val <T : Any> Box<T>.items: List<T>
                get() = listOfNotNull(value)
        "#,
    ) else {
        return;
    };
    let classpath = vec![library, stdlib];
    let source = r#"
        import fixtures.Box
        import fixtures.items
        import fixtures.maybe

        fun box(): String {
            val empty = Box<Int>(null)
            if ((empty.maybe ?: 7) != 7) return "nullable"

            val full = Box(3)
            if (full.items.sum() != 3) return "collection"
            return "OK"
        }
    "#;
    let output = common::compile_and_run_box(source, "Main", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                common::front_end_diagnostics(source, &classpath, Some(jdk.as_path()))
            )
        });
    assert_eq!(output.trim(), "OK");
}

#[test]
fn direct_nullable_type_parameter_property_keeps_scalar_semantics() {
    const SOURCE: &str = r#"
        class Box<T>(var value: T?)
        class ReadBox<T>(val value: T?)

        fun read(box: Box<Int>) = box.value

        fun demand(value: Int?) {}

        fun write(box: Box<Int>) {
            box.value = 7
        }

        fun use(box: Box<Int>) {
            demand(read(box))
        }

        fun narrowed(box: ReadBox<Int>): Int {
            if (box.value != null) return box.value + 1
            return 0
        }
    "#;
    let (code, diagnostics) = common::kotlinc_source_result("NullableTypeParamScalar", SOURCE);
    assert_eq!(
        code, 0,
        "kotlinc rejected the control source: {diagnostics}"
    );
    let same_file = common::front_end_diagnostics(SOURCE, &[], None);
    assert!(
        same_file.is_empty(),
        "a same-file property read/write must substitute T? to Int?: {same_file:?}"
    );
    let krusty = common::front_end_diagnostics_files(
        &[
            "package fixtures\nclass Box<T>(var value: T?)",
            "package consumer\nimport fixtures.Box\n\
             fun read(box: Box<Int>) = box.value\n\
             fun demand(value: Int?) {}\n\
             fun write(box: Box<Int>) { box.value = 7 }\n\
             fun use(box: Box<Int>) { demand(read(box)) }",
        ],
        &[],
        None,
    );
    assert!(
        krusty.is_empty(),
        "a source property read/write must substitute T? to Int?: {krusty:?}"
    );
}

#[test]
fn direct_nullable_type_parameter_setter_rejects_the_wrong_binding() {
    const SOURCE: &str = r#"
        class Box<T>(var value: T?)

        fun invalid(box: Box<String>) {
            box.value = 7
        }
    "#;
    let (code, _) = common::kotlinc_source_result("NullableTypeParamSetter", SOURCE);
    assert_ne!(code, 0, "kotlinc must reject Int assigned to String?");
    let krusty = common::front_end_diagnostics_files(
        &[
            "package fixtures\nclass Box<T>(var value: T?)",
            "package consumer\nimport fixtures.Box\n\
             fun invalid(box: Box<String>) { box.value = 7 }",
        ],
        &[],
        None,
    );
    assert!(
        krusty
            .iter()
            .any(|message| message.contains("type mismatch")),
        "the semantic setter parameter must be String?, got {krusty:?}"
    );
}

#[test]
fn java_generic_member_binds_lambda_param_from_receiver_type_argument() {
    // A lambda passed to a classpath generic member
    // (`TransformSequence<T>.mapPresent(Function<? super T, ? extends R>)`) must type `it` from the
    // RECEIVER's type argument (`TransformSequence<InputNode>` → `it: InputNode`). Otherwise the
    // typed `SlotLookup.read(InputNode, TypedSlot<T>)` overload is unreachable inside the lambda.
    // The member signature spells the wildcard argument with the OWNER formal `T`; binding only the
    // return side previously left that parameter to fall back to `Any`. All names here are synthetic:
    // the fixture preserves the generic signature shape without retaining reproduction identities.
    let jdk = common::jdk_modules();
    let stdlib = common::stdlib_jar();
    let java = [
        (
            "InputNode.java".into(),
            r#"
                package fixtures;
                public class InputNode {
                    private final String name;
                    public InputNode(String name) { this.name = name; }
                    public String getName() { return name; }
                }
            "#
            .into(),
        ),
        (
            "TypedSlot.java".into(),
            r#"
                package fixtures;
                public final class TypedSlot<T> {
                    private final String name;
                    private TypedSlot(String name) { this.name = name; }
                    public static <T> TypedSlot<T> create(String name) { return new TypedSlot<T>(name); }
                }
            "#
            .into(),
        ),
        (
            "SlotLookup.java".into(),
            r#"
                package fixtures;
                public final class SlotLookup {
                    public static Object read(InputNode node, Object slot) { return null; }
                    public static <T> T read(InputNode node, TypedSlot<T> slot) { return null; }
                }
            "#
            .into(),
        ),
        (
            "TransformSequence.java".into(),
            r#"
                package fixtures;
                import java.util.function.Function;
                public class TransformSequence<T> {
                    public <R> TransformSequence<R> mapPresent(Function<? super T, ? extends R> fun) { return new TransformSequence<R>(); }
                    public T first() { return null; }
                    public <R> R convert(T value, R fallback) { return fallback; }
                }
            "#
            .into(),
        ),
    ];
    let Some((library, _)) = common::javac_compile(&java, &[]) else {
        return;
    };
    let root = library.parent().map(std::path::Path::to_path_buf);
    let classpath = vec![library, stdlib];
    let source = r#"
        import fixtures.InputNode
        import fixtures.SlotLookup
        import fixtures.TransformSequence
        import fixtures.TypedSlot

        class ResultRecord(val name: String)

        private val SLOT = TypedSlot.create<ResultRecord>("result")

        fun create(node: InputNode?, items: TransformSequence<InputNode>): ResultRecord? {
            // Next iteration: `R` is not yet inferred from the lambda BODY through the Java SAM
            // parameter (the wildcard decodes as `Obj(java/util/function/Function, …)`, which never
            // unifies with the lambda's function type), so `.first()?.name` on the chained result
            // still reports `unresolved reference 'name'.` — kotlinc infers `R` there.
            val parent = items
                .mapPresent { SlotLookup.read(it, SLOT) }
                .first()
            return parent
        }

        // A method whose params mix the CLASS formal (`T value`) and a METHOD formal (`R fallback`)
        // must still infer `R` from the argument — binding the class formal from the receiver must
        // not erase the method formal to `Any` (`label.length` would not resolve).
        fun convertLabel(items: TransformSequence<InputNode>): Int {
            val label = items.convert(InputNode("node"), "OK")
            return label.length
        }

        fun box(): String {
            if (create(null, TransformSequence<InputNode>()) != null) return "create"
            if (convertLabel(TransformSequence<InputNode>()) != 2) return "convert"
            return "OK"
        }
    "#;
    let classes = common::compile_in_process(source, "Main", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                common::front_end_diagnostics(source, &classpath, Some(jdk.as_path()))
            )
        });
    let output = common::run_box(&classes, "MainKt", &classpath).expect("run box");
    if let Some(root) = root {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_eq!(output.trim(), "OK");
}

/// One domain-neutral Java provider shared by the null-argument inference cases. Keeping the overload,
/// interface, primitive, and return-type shapes together makes the tests vary only the semantic boundary
/// under examination instead of duplicating classpath setup and reproduction-derived class families.
struct NullCallFixture {
    root: Option<std::path::PathBuf>,
    classpath: Vec<std::path::PathBuf>,
    jdk: std::path::PathBuf,
}

impl NullCallFixture {
    fn new() -> Self {
        let jdk = common::jdk_modules();
        let stdlib = common::stdlib_jar();
        let java = [(
            "NullCallProvider.java".into(),
            r#"
            package fixtures;
            public final class NullCallProvider {
                public interface Contract { }
                public static final class Marker { }
                public static final class Product {
                    public String label() { return "product"; }
                }

                public static Product create(String name, Marker marker, boolean enabled) {
                    return new Product();
                }
                public static String choose(String value) { return "string"; }
                public static String choose(Marker marker) { return "marker"; }
                public static String choose(String value, boolean enabled) {
                    return "string:" + enabled;
                }
                public static String choose(String value, Marker marker) {
                    return "string:marker";
                }
                public static String describe(Contract value) { return "contract"; }
                public static String primitive(boolean value) { return "boolean"; }
                public static String primitiveInt(int value) { return "int"; }
            }
        "#
            .into(),
        )];
        let (library, _) = common::javac_compile(&java, &[])
            .expect("the neutral null-call Java fixture must compile");
        let root = library.parent().map(std::path::Path::to_path_buf);
        Self {
            root,
            classpath: vec![library, stdlib],
            jdk,
        }
    }

    fn expect_box(&self, source: &str) -> String {
        common::expect_box_run(
            source,
            "NullCallInference",
            &self.classpath,
            Some(self.jdk.as_path()),
        )
    }

    fn diagnostics(&self, source: &str) -> Vec<String> {
        common::front_end_diagnostics(source, &self.classpath, Some(self.jdk.as_path()))
    }
}

impl Drop for NullCallFixture {
    fn drop(&mut self) {
        if let Some(root) = self.root.take() {
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

#[test]
fn null_literal_args_into_a_classpath_static_call() {
    // Every reference argument is `null`; ordinary static-call applicability must still select the
    // declaration and publish its return type to the surrounding property signature.
    let fixture = NullCallFixture::new();
    let source = r#"
        import fixtures.NullCallProvider

        private val inferred = NullCallProvider.create(null, null, true)

        fun box(): String {
            return if (inferred.label() == "product") "OK" else "label"
        }
    "#;
    assert_eq!(fixture.expect_box(source), "OK");
}

#[test]
fn null_mixed_with_non_null_args_and_overload_ambiguity() {
    // A `null` literal mixed with non-null arguments must not disturb overload selection: only the
    // arity-matching overload applies. A bare `null` between two single-reference-parameter
    // overloads is ambiguous in kotlinc ("overload resolution ambiguity between candidates"), so it
    // must NOT silently pick one — krusty reports the call unresolved, its existing shape for a
    // failed static call.
    let fixture = NullCallFixture::new();
    let source = r#"
        import fixtures.NullCallProvider

        private val mixed = NullCallProvider.choose(null, true)
        private val second = NullCallProvider.choose("n", null)

        fun box(): String {
            if (mixed != "string:true") return "mixed"
            if (second != "string:marker") return "second"
            return "OK"
        }
    "#;
    let output = fixture.expect_box(source);
    let ambiguous_source = r#"
        import fixtures.NullCallProvider

        fun bad(): String = NullCallProvider.choose(null)
    "#;
    let diagnostics = fixture.diagnostics(ambiguous_source);
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("unresolved Java static 'NullCallProvider.choose'")),
        "a bare null between single-reference-parameter overloads must stay an error, got {diagnostics:?}"
    );
    assert_eq!(output, "OK");
}

#[test]
fn null_literal_into_a_java_interface_parameter() {
    // Interface and class reference parameters use the same assignability rule; provider kind does not
    // participate once the selected callable exposes its declared slot type.
    let fixture = NullCallFixture::new();
    let source = r#"
        import fixtures.NullCallProvider

        private val described = NullCallProvider.describe(null)

        fun box(): String = if (described == "contract") "OK" else "describe"
    "#;
    assert_eq!(fixture.expect_box(source), "OK");
}

#[test]
fn null_literal_into_a_primitive_parameter_still_fails() {
    // Negative pin: `null` into a primitive `boolean`/`int` parameter stays an error. kotlinc 2.4.20
    // resolves each call to its one candidate and reports the null argument.
    let fixture = NullCallFixture::new();
    let source = r#"
        import fixtures.NullCallProvider

        fun badBoolean(): String = NullCallProvider.primitive(null)
        fun badInt(): String = NullCallProvider.primitiveInt(null)
    "#;
    assert_eq!(
        fixture.diagnostics(source),
        [
            "null cannot be a value of a non-null type 'Boolean'.",
            "null cannot be a value of a non-null type 'Int'.",
        ]
    );
}

/// A domain-neutral unannotated-signature provider shared by the instance and static return-policy
/// cases. One fixture prevents setup or class naming from becoming part of the behavior under test;
/// each test varies only the resolver path that consumes the same semantic signature policy.
struct FlexibleReturnFixture {
    root: Option<std::path::PathBuf>,
    classpath: Vec<std::path::PathBuf>,
    jdk: std::path::PathBuf,
}

impl FlexibleReturnFixture {
    fn new() -> Self {
        let jdk = common::jdk_modules();
        let stdlib = common::stdlib_jar();
        let java = [
            (
                "TypedSlot.java".into(),
                r#"
                    package fixtures;
                    public final class TypedSlot<T> {
                        private TypedSlot() { }
                        public static <T> TypedSlot<T> create() { return new TypedSlot<T>(); }
                    }
                "#
                .into(),
            ),
            (
                "GenericReturnProvider.java".into(),
                r#"
                    package fixtures;
                    public final class GenericReturnProvider {
                        public <T> T read(TypedSlot<T> slot) { return null; }
                        public <T> void write(TypedSlot<T> slot, T value) { }
                        public <T> T first(java.util.List<T> values) { return values.get(0); }
                        public String text() { return null; }
                        public Boolean flag() { return null; }
                        public static <T> T echo(T value) { return value; }
                    }
                "#
                .into(),
            ),
        ];
        let (library, _) = common::javac_compile(&java, &[])
            .expect("the neutral flexible-return fixture must compile");
        let root = library.parent().map(std::path::Path::to_path_buf);
        Self {
            root,
            classpath: vec![library, stdlib],
            jdk,
        }
    }

    fn expect_box(&self, source: &str, module: &str) -> String {
        common::expect_box_run(source, module, &self.classpath, Some(self.jdk.as_path()))
    }
}

impl Drop for FlexibleReturnFixture {
    fn drop(&mut self) {
        if let Some(root) = self.root.take() {
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

#[test]
fn flexible_method_typevar_return_survives_specialization() {
    // An outer method formal is a reference in the unannotated declaration even when inference binds it
    // to a non-null source primitive. The realized result must remain null-checkable and smart-castable;
    // declared references and reference-valued substitutions are controls for the unchanged paths.
    let fixture = FlexibleReturnFixture::new();
    let source = r#"
        import fixtures.GenericReturnProvider
        import fixtures.TypedSlot

        private val SLOT: TypedSlot<Boolean> = TypedSlot.create()

        fun box(): String {
            val provider = GenericReturnProvider()
            val value = provider.read(SLOT)
            if (value != null && !value) return "typevar"

            val text = provider.text()
            if (text != null && text.isEmpty()) return "text"
            val flag = provider.flag()
            if (flag != null && !flag) return "flag"

            val firstText = provider.first(listOf("x"))
            if (firstText != null && firstText.length != 1) return "firstText"
            val firstFlag = provider.first(listOf(true))
            if (firstFlag != null && !firstFlag) return "firstFlag"

            // Equality and elvis consume the same wrapper-to-primitive capability as smart casts.
            if (provider.read(SLOT) == false) return "eqFalse"
            if (provider.first(listOf(1)) != 1) return "eqInt"
            if (provider.read(SLOT) ?: true != true) return "elvis"

            // Parameter flexibility is an independent control: preserving the return policy must not
            // disturb the existing unannotated-parameter call shape.
            provider.write(SLOT, null)
            return "OK"
        }
    "#;
    assert_eq!(fixture.expect_box(source, "FlexibleMemberReturn"), "OK");
}

#[test]
fn flexible_static_typevar_return_uses_the_same_policy() {
    // Static selection has a different candidate path, but return realization must consume the exact
    // same declaration-owned policy after binding. Reference substitutions remain ordinary references.
    let fixture = FlexibleReturnFixture::new();
    let source = r#"
        import fixtures.GenericReturnProvider

        fun box(): String {
            val flag = GenericReturnProvider.echo(true)
            if (flag != null && !flag) return "primitive"
            val text = GenericReturnProvider.echo("x")
            if (text != null && text.length != 1) return "reference"
            return "OK"
        }
    "#;
    assert_eq!(fixture.expect_box(source, "FlexibleStaticReturn"), "OK");
}

#[test]
fn kotlin_non_null_return_allows_constant_null_check() {
    // Kotlin accepts structural equality with `null` for a statically non-null value and reports
    // only an always-true warning. Keep the expression checked as Boolean; flexible Java return
    // policy is irrelevant to whether the source expression itself is legal.
    let source = r#"
        fun nonNull(): Boolean = true

        fun bad(): Boolean = nonNull() != null
        fun box(): String = if (bad()) "OK" else "fail"
    "#;
    assert_eq!(
        common::compile_and_run_with_stdlib(source, "NonNullNullComparison").as_deref(),
        Some("OK")
    );
}

// The lightweight signature inferer's `null` literal arm also admits a bare
// `val x = null` (typed `Nothing?`, as kotlinc accepts) where it previously
// reported "cannot infer the type of property 'x'".
#[test]
fn null_literal_property_initializer_compiles() {
    let source = r#"
        val x = null

        fun box(): String = if (x == null) "OK" else "F"
    "#;
    let outcome = common::compile_and_run_with_stdlib(source, "Main");
    assert_eq!(outcome.as_deref(), Some("OK"));
}

#[test]
fn an_expected_result_does_not_retype_a_variable_a_class_argument_fixes() {
    let jdk = common::jdk_modules();
    let stdlib = common::stdlib_jar();
    let java = [(
        "Matcher.java".into(),
        r#"
            package fixtures;
            public final class Matcher<T> {
                private final Class<T> type;
                public Matcher(Class<T> type) { this.type = type; }
                public static <T> Matcher<T> any(Class<T> type) { return new Matcher<>(type); }
                public String name() { return type.getSimpleName(); }
            }
        "#
        .into(),
    )];
    let Some((library, _)) = common::javac_compile(&java, &[]) else {
        return;
    };
    let root = library.parent().map(std::path::Path::to_path_buf);
    let classpath = vec![library, stdlib];
    let source = r#"
        import fixtures.Matcher

        fun name(matcher: Matcher<Long?>?): String = matcher!!.name()
        fun count(matcher: Matcher<Int?>): String = matcher.name()
        fun passed(type: Class<Long>): String = name(Matcher.any(type))
        fun text(matcher: Matcher<String?>): String = matcher.name()
        fun built(type: Class<Long>): String = name(Matcher(type))
        fun argument(type: Class<String>): String = text(Matcher(type))
        fun local(type: Class<String>): String {
            val matcher: Matcher<String?> = Matcher(type)
            return matcher.name()
        }
        fun <T : Any> nullable(type: Class<T>): Matcher<T?> = Matcher(type)

        fun box(): String {
            if (name(Matcher.any(Long::class.java)) != "long") return "literal"
            if (count(Matcher.any(Int::class.java)) != "int") return "int"
            if (passed(Long::class.java) != "long") return "parameter"
            if (name(Matcher(Long::class.java)) != "long") return "constructed literal"
            if (built(Long::class.java) != "long") return "constructed parameter"
            if (argument(String::class.java) != "String") return "constructed argument"
            if (local(String::class.java) != "String") return "constructed local"
            if (nullable(String::class.java).name() != "String") return "constructed generic"
            return "OK"
        }
    "#;
    let classes = common::compile_in_process(source, "Main", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                common::front_end_diagnostics(source, &classpath, Some(jdk.as_path()))
            )
        });
    let output = common::run_box(&classes, "MainKt", &classpath).expect("run box");

    // The variable stays what the argument made it, so the result is what gets reported.
    let rejected = common::compiler_diagnostics(
        &[(
            "Use.kt",
            "import fixtures.Matcher\n\
             fun take(matcher: Matcher<Number?>) {}\n\
             fun use(type: Class<Int>) = take(Matcher.any(type))\n",
        )],
        &classpath,
    );
    common::expect_identical_rejection(&rejected, "a class argument fixes the matcher's type");
    let constructed = common::compiler_diagnostics(
        &[(
            "Use.kt",
            "import fixtures.Matcher\n\
             fun take(matcher: Matcher<Number?>) {}\n\
             fun use(type: Class<Int>) = take(Matcher(type))\n",
        )],
        &classpath,
    );
    common::expect_identical_rejection(&constructed, "and a constructed matcher's type");
    if let Some(root) = root {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_eq!(output.trim(), "OK");
}

// The same rule for a construction: a library class's argument fixes the variable too.
#[test]
fn an_expected_result_does_not_retype_a_variable_a_constructor_argument_fixes() {
    let stdlib = common::stdlib_jar();
    let library = common::scratch_dir().expect("scratch directory");
    let cell = library.join("Cell.kt");
    std::fs::write(
        &cell,
        "package fixtures\n\nclass Cell<T>(val items: MutableList<T>)\n",
    )
    .expect("write the library source");
    let output = library.join("classes");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_owned(),
        output.display().to_string(),
        cell.display().to_string(),
    ])
    .expect("kotlinc is provisioned");
    assert_eq!(code, 0, "{stderr}");
    let rejected = common::compiler_diagnostics(
        &[(
            "Use.kt",
            "import fixtures.Cell\n\
             fun take(cell: Cell<Number>) {}\n\
             fun use(items: MutableList<Int>) = take(Cell(items))\n",
        )],
        &[output, stdlib],
    );
    common::expect_identical_rejection(&rejected, "a constructor argument fixes the cell's type");
    let _ = std::fs::remove_dir_all(library);
}

// A JDK generic constructor written as an argument of a signature-inferred property takes its type
// arguments from the parameter it is passed to, as a generic function call does.
#[test]
fn a_jdk_constructor_argument_takes_the_parameters_type_arguments() {
    let source = r#"
        import java.util.concurrent.SynchronousQueue
        import java.util.concurrent.ThreadFactory
        import java.util.concurrent.ThreadPoolExecutor
        import java.util.concurrent.TimeUnit

        class Backend(threadFactory: ThreadFactory) {
            val executor = ThreadPoolExecutor(
                0, Int.MAX_VALUE, 60L, TimeUnit.SECONDS, SynchronousQueue(), threadFactory,
            )
        }

        class Names(val list: MutableList<String>)
        class Table(val map: MutableMap<String, Int>)

        fun size(list: MutableList<String>) = list.size

        val names = Names(java.util.ArrayList())
        val table = Table(java.util.HashMap())
        val count = size(java.util.LinkedList())

        fun box(): String {
            if (Backend(ThreadFactory { Thread(it) }).executor.poolSize != 0) return "pool"
            names.list.add("a")
            table.map["a"] = 1
            if (names.list.size != 1 || table.map["a"] != 1) return "generic"
            return if (count == 0) "OK" else "count"
        }
    "#;
    assert_eq!(
        common::compile_and_run_with_stdlib(source, "JdkConstructorArgument").as_deref(),
        Some("OK")
    );
}
