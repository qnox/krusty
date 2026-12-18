use super::common;

fn run(src: &str) -> Option<String> {
    common::compile_and_run_with_stdlib(src, "Main")
}

#[test]
fn lambda_param_binds_from_receiver_type_args() {
    const SRC: &str = "class Box<T>(val head: T)\n\
fun <T> Box<T>.mapHead(f: (T) -> T): Box<T> = Box(f(head))\n\
fun box(): String {\n\
    val a: Int = Box(1).mapHead { it * 2 }.head\n\
    return if (a == 2) \"OK\" else \"fail: $a\"\n\
}\n";
    assert_eq!(run(SRC).expect("receiver-bound lambda param"), "OK");
}

#[test]
fn plain_extensions_unaffected() {
    const SRC: &str = "class C(val v: Int)\n\
fun C.twice(f: (Int) -> Int): Int = f(f(v))\n\
fun box(): String = if (C(10).twice { it + 1 } == 12) \"OK\" else \"fail\"\n";
    assert_eq!(run(SRC).expect("plain ext"), "OK");
}

#[test]
fn same_named_extension_on_other_class_does_not_bind() {
    const SRC: &str = "class Wrap<T>(val w: T)\n\
class Box<T>(val head: T)\n\
fun <T> Wrap<T>.mapHead(f: (T) -> T): Wrap<T> = Wrap(f(w))\n\
fun <T> Box<T>.mapHead(f: (T) -> T): Box<T> = Box(f(head))\n\
fun box(): String {\n\
    val a: Int = Box(20).mapHead { it + 1 }.head\n\
    val b: String = Wrap(\"O\").mapHead { it + \"K\" }.w\n\
    return if (a == 21 && b == \"OK\") \"OK\" else \"fail: $a $b\"\n\
}\n";
    assert_eq!(run(SRC).expect("overload disambiguation"), "OK");
}

/// The same inference shape with repository-owned classifiers and a neutral callable name. This
/// guards the generic receiver constraint independently of any stdlib `plus` realization.
#[test]
fn a_custom_subtype_receiver_binds_before_overload_selection() {
    common::expect_box_same_as_kotlinc(
        "open class Carrier<out T>\n\
class Parcel<T> : Carrier<T>()\n\
@JvmName(\"routeOne\") fun <T> Carrier<T>.route(value: T): String = \"one\"\n\
@JvmName(\"routeMany\") fun <T> Carrier<T>.route(values: Iterable<T>): String = \"many\"\n\
fun <E> forward(receiver: Parcel<E>, values: List<E>): String = receiver.route(values)\n\
fun box(): String {\n\
    if (forward(Parcel<Int>(), listOf(1, 2)) != \"many\") return \"collection\"\n\
    if (Parcel<Int>().route(1) != \"one\") return \"element\"\n\
    return \"OK\"\n\
}\n",
        "custom_subtype_receiver_binds_declared_formal",
    );
}
