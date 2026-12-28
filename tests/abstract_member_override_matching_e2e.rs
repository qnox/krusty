//! A class implements an inherited abstract member when its declaration occupies the same override
//! slot, whichever way the inherited declaration spells the flexibility of a type variable.

use super::common;

const PROMISE_JAVA: &str = "import java.util.function.Consumer;

public interface Promise<T> {
    Promise<T> onProcessed(Consumer<? super T> consumer);
}
";

const PROMISE_KOTLIN: &str = "import java.util.function.Consumer

class Plain<T> : Promise<T> {
    override fun onProcessed(consumer: Consumer<in T>): Promise<T> = this
}

class Nullable<T> : Promise<T> {
    override fun onProcessed(consumer: Consumer<in T?>): Promise<T> = this
}

class NotNull<T : Any> : Promise<T> {
    override fun onProcessed(consumer: Consumer<in T>): Promise<T> = this
}

class Missing<T> : Promise<T>
";

fn render(diagnostics: Vec<common::CompilerError>) -> Vec<String> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            format!(
                "{}:{}:{}: {}",
                diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
            )
        })
        .collect()
}

/// `Consumer<? super T>` takes the argument `T!` once a Kotlin class binds `T` to its own type
/// parameter, so `Consumer<in T?>` and `Consumer<in T>` are both overrides of it and only the class
/// that declares nothing is missing the member.
#[test]
fn a_flexible_type_variable_bound_to_a_class_type_parameter_admits_either_face() {
    let library = [("Promise.java".to_string(), PROMISE_JAVA.to_string())];
    let (library, _) = common::javac_compile(&library, &[common::stdlib_jar()])
        .expect("javac compiles the library");
    let result = common::compiler_diagnostics(&[("Use.kt", PROMISE_KOTLIN)], &[library]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        ["Use.kt:15:1: class 'Missing' is not abstract and does not implement abstract member:"]
    );
}

const BOX_JAVA: &str = "public interface Foo<T> {
    void foo(KotlinBox<? extends T> box);
    void invariant(KotlinBox<T> box);
}
";

const BOX_KOTLIN: &str = "class Plain<E> : Foo<E> {
    override fun foo(box: KotlinBox<out E>) {}
    override fun invariant(box: KotlinBox<E & Any>) {}
}

class Nullable<E> : Foo<E> {
    override fun foo(box: KotlinBox<out E?>) {}
    override fun invariant(box: KotlinBox<E?>) {}
}

class NotNull<E> : Foo<E> {
    override fun foo(box: KotlinBox<out E & Any>) {}
    override fun invariant(box: KotlinBox<E>) {}
}
";

/// A flexible variable bound to a type parameter `E` is an invariant argument equal to `E`, `E?` and
/// `E & Any`, but under a projection it spans `E` to `E?`: `KotlinBox<out E & Any>` overrides
/// nothing, and its class misses the member.
#[test]
fn a_projected_flexible_type_variable_does_not_admit_the_not_null_face() {
    let result = common::compiler_diagnostics(
        &[
            ("KotlinBox.kt", "class KotlinBox<T>\n"),
            ("Foo.java", BOX_JAVA),
            ("Use.kt", BOX_KOTLIN),
        ],
        &[],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        [
            "Use.kt:11:1: class 'NotNull' is not abstract and does not implement abstract member:",
            "Use.kt:12:5: 'foo' overrides nothing. Potential signatures for overriding:"
        ]
    );
}
