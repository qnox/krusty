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

const JAVA_CONTAINER_JAVA: &str = "import java.util.function.Function;
import java.util.function.Supplier;

public interface Slots<T> {
    Slots<T> supply(Supplier<? extends T> supplier);
    void apply(Function<? super T, ? extends T> function);
}
";

const JAVA_CONTAINER_KOTLIN: &str = "import java.util.function.Function
import java.util.function.Supplier

abstract class NotNull<T> : Slots<T> {
    override fun supply(supplier: Supplier<out T & Any>): Slots<T> = this
    override fun apply(function: Function<in T, out T & Any>) {}
}

abstract class Projected<T> : Slots<T> {
    override fun apply(function: Function<in T & Any, out T>) {}
}
";

/// The parameters of a Java classifier are flexible themselves, so an `out` projection of `T & Any`
/// overrides `Supplier<? extends T>`; an `in` projection still excludes it.
#[test]
fn an_out_projection_of_the_not_null_face_overrides_a_java_classifier_argument() {
    let library = [("Slots.java".to_string(), JAVA_CONTAINER_JAVA.to_string())];
    let (library, _) = common::javac_compile(&library, &[common::stdlib_jar()])
        .expect("javac compiles the library");
    let result = common::compiler_diagnostics(&[("Use.kt", JAVA_CONTAINER_KOTLIN)], &[library]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        ["Use.kt:10:5: 'apply' overrides nothing. Potential signatures for overriding:"]
    );
}

const TWO_JAVA: &str = "import java.util.function.Consumer;

public interface Two<T, U> {
    void u(Consumer<? super U> consumer);
}
";

const TWO_KOTLIN: &str = "import java.util.function.Consumer

class Nullable : Two<String, Int> {
    override fun u(consumer: Consumer<in Int?>) {}
}

class NotNull : Two<String, Int> {
    override fun u(consumer: Consumer<in Int>) {}
}
";

/// A Java type variable bound to a scalar is that scalar's boxed platform type in an override
/// slot, so `Consumer<? super U>` with `U = Int` is overridden by `Consumer<in Int?>` as well.
#[test]
fn a_flexible_type_variable_bound_to_a_scalar_admits_either_face() {
    let library = [("Two.java".to_string(), TWO_JAVA.to_string())];
    let (library, _) = common::javac_compile(&library, &[common::stdlib_jar()])
        .expect("javac compiles the library");
    let result = common::compiler_diagnostics(&[("Use.kt", TWO_KOTLIN)], &[library]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(kotlinc, Vec::<String>::new());
}

const NESTED_JAVA: &str = "import java.util.List;
import java.util.Map;
import java.util.Set;

public interface Nested<T> {
    void list(List<? super T> list);
    void map(Map<String, List<? super T>> map);
    void set(Map<String, Set<List<? super T>>> map);
}
";

const NESTED_KOTLIN: &str = "class Plain<T> : Nested<T> {
    override fun list(list: MutableList<in T>) {}
    override fun map(map: Map<String, MutableList<in T>>) {}
    override fun set(map: Map<String, Set<MutableList<in T>>>) {}
}

class NotNullList<T> : Nested<T> {
    override fun list(list: MutableList<in T & Any>) {}
    override fun map(map: Map<String, MutableList<in T>>) {}
    override fun set(map: Map<String, Set<MutableList<in T>>>) {}
}

class NotNullMap<T> : Nested<T> {
    override fun list(list: MutableList<in T>) {}
    override fun map(map: Map<String, MutableList<in T & Any>>) {}
    override fun set(map: Map<String, Set<MutableList<in T>>>) {}
}

class NotNullSet<T> : Nested<T> {
    override fun list(list: MutableList<in T>) {}
    override fun map(map: Map<String, MutableList<in T>>) {}
    override fun set(map: Map<String, Set<MutableList<in T & Any>>>) {}
}
";

/// The read-only face a Kotlin override states for a flexible `(Mutable)Map` argument has the
/// classifier's arguments in the same positions, so a not-null face nested under it is as
/// distinct as it is at the top.
#[test]
fn a_nested_not_null_face_under_a_read_only_collection_overrides_nothing() {
    let library = [("Nested.java".to_string(), NESTED_JAVA.to_string())];
    let (library, _) = common::javac_compile(&library, &[common::stdlib_jar()])
        .expect("javac compiles the library");
    let result = common::compiler_diagnostics(&[("Use.kt", NESTED_KOTLIN)], &[library]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(kotlinc.len(), 6, "{kotlinc:#?}");
}
