//! A constructor call that leaves a self-bounded Java type parameter unconstrained types as the
//! bound with the recursive occurrence starred and the argument projected `out`, as kotlinc does:
//! `Builder("x")` for `class Builder<SELF extends Builder<SELF>>` is `Builder<out Builder<*>>`.
//! Every fluent member returning `SELF` therefore reads `Builder<*>`, and a chain keeps the
//! classifier's members at every step.

use super::common;

#[test]
fn a_self_bounded_constructor_result_keeps_a_fluent_chain_typed() {
    let builder = "package fixtures;\n\
        public class Builder<SELF extends Builder<SELF>> {\n\
        \x20 private final StringBuilder log;\n\
        \x20 public Builder(String name) { this.log = new StringBuilder(name); }\n\
        \x20 @SuppressWarnings(\"unchecked\")\n\
        \x20 private SELF self() { return (SELF) this; }\n\
        \x20 public SELF withPort(int port) { log.append(':').append(port); return self(); }\n\
        \x20 public SELF withEnv(String key, String value) { log.append(' ').append(key).append('=').append(value); return self(); }\n\
        \x20 public String describe() { return log.toString(); }\n\
        }\n";
    let use_src = "import fixtures.Builder\n\
        fun box(): String {\n\
        \x20 val built = Builder(\"ssh\").withPort(22).withEnv(\"USER\", \"test\").withEnv(\"SUDO\", \"false\")\n\
        \x20 if (built.describe() != \"ssh:22 USER=test SUDO=false\") return built.describe()\n\
        \x20 val exact = Builder(\"plain\")\n\
        \x20 val step: Builder<*> = exact.withPort(1)\n\
        \x20 if (step.withPort(2).withPort(3).describe() != \"plain:1:2:3\") return \"chain\"\n\
        \x20 return \"OK\"\n\
        }\n";
    let out = common::java_interop_box(
        "java_self_bounded_constructor",
        &[("Builder.java", builder)],
        use_src,
    );
    assert_eq!(out, "OK");
}

#[test]
fn an_inferred_property_keeps_the_self_bound_across_a_fluent_chain() {
    let java = [(
        "Fluent.java".into(),
        r#"
        package fixtures;
        interface Steps<S extends Steps<S>> { S step(String name); }
        public class Fluent<S extends Fluent<S>> implements Steps<S> {
            public Fluent(String name) {}
            public Fluent(S seed) {}
            @SuppressWarnings("unchecked")
            public S step(String name) { return (S) this; }
            public static final class Concrete extends Fluent<Concrete> {
                public Concrete() { super("seed"); }
            }
        }
        "#
        .into(),
    )];
    let (library, _) = common::javac_compile(&java, &[]).expect("compile the Java fluent class");
    let stdlib = common::stdlib_jar();
    let classpath = [library.clone(), stdlib.clone()];
    let source = r#"
        import fixtures.Fluent

        class Sample {
            private val item = Fluent("initial").step("one").step("two").step("three").step("four")
            fun inferred() = item
            fun explicit() = Fluent<Fluent.Concrete>("explicit")
            fun argumentBound() = Fluent(Fluent.Concrete())
        }

        fun box(): String {
            val sample = Sample()
            val wildcard: Fluent<*> = sample.inferred()
            val explicit: Fluent<Fluent.Concrete> = sample.explicit()
            val argumentBound: Fluent<Fluent.Concrete> = sample.argumentBound()
            return if (wildcard.javaClass == explicit.javaClass &&
                wildcard.javaClass == argumentBound.javaClass) "OK" else "unexpected class"
        }
    "#;
    let root = common::scratch_dir().expect("allocate compiler output directory");
    let input = root.join("FluentSignature.kt");
    std::fs::write(&input, source).expect("write the Kotlin differential program");
    let reference = root.join("reference");
    let reference_cp = std::env::join_paths(&classpath).expect("join the reference classpath");
    let arguments = [
        "-cp".to_owned(),
        reference_cp.to_string_lossy().into_owned(),
        "-d".to_owned(),
        reference.to_string_lossy().into_owned(),
        input.to_string_lossy().into_owned(),
    ];
    let (status, diagnostics) =
        common::kotlinc_compile(&arguments).expect("invoke the pinned Kotlin oracle");
    assert_eq!(status, 0, "{diagnostics}");

    let jdk = common::jdk_modules();
    let classes =
        common::compile_in_process(source, "FluentSignature", &classpath, Some(jdk.as_path()))
            .expect("compile the self-bounded initializer");
    let actual_bytes = &classes
        .iter()
        .find(|(name, _)| name == "Sample")
        .expect("Krusty emits Sample.class")
        .1;
    let reference_bytes =
        std::fs::read(reference.join("Sample.class")).expect("read Kotlin Sample.class");
    let parse =
        |bytes: &[u8]| krusty::jvm::classreader::parse_class(bytes).expect("parse Sample.class");
    let actual = parse(actual_bytes);
    let reference = parse(&reference_bytes);
    for (name, signature) in [
        ("inferred", "()Lfixtures/Fluent<*>;"),
        (
            "explicit",
            "()Lfixtures/Fluent<Lfixtures/Fluent$Concrete;>;",
        ),
        (
            "argumentBound",
            "()Lfixtures/Fluent<Lfixtures/Fluent$Concrete;>;",
        ),
    ] {
        for class in [&reference, &actual] {
            let method = class
                .methods
                .iter()
                .find(|method| method.name == name)
                .expect("getter");
            assert_eq!(method.descriptor, "()Lfixtures/Fluent;", "{name}");
            assert_eq!(method.signature.as_deref(), Some(signature), "{name}");
        }
    }
    assert_eq!(
        common::run_box(&classes, "FluentSignatureKt", &classpath).as_deref(),
        Some("OK"),
    );
}

#[test]
fn a_top_level_property_of_a_self_bounded_constructor_result_encodes_its_metadata() {
    let builder = "package fixtures;\n\
        public class Builder<SELF extends Builder<SELF>> {\n\
        \x20 public Builder(String name) {}\n\
        }\n";
    let use_src = "import fixtures.Builder\n\
        val container = Builder(\"nginx\")\n\
        fun box(): String = if (container != null) \"OK\" else \"null\"\n";
    let out = common::java_interop_box(
        "java_self_bounded_constructor_property",
        &[("Builder.java", builder)],
        use_src,
    );
    assert_eq!(out, "OK");
}
