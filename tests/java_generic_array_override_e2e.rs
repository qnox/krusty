//! A Kotlin override of a Java method declared with a type-variable array (`T[] make(int)`) is
//! compared with kotlinc: the Java element type is flexible (`Array<(out) P!>!`), so a result of
//! `Array<P?>` overrides it and keeps the `Object[]` bridge, byte for byte.

use super::common;
use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};

const MAKER: &str = r#"package demo;

public interface Maker<T> {
    T[] make(int size);
    T[] makeAll(int size);
    void take(T[] values);
}
"#;

const SOURCE: &str = r#"package demo

class Item

object ItemMaker : Maker<Item> {
    override fun make(size: Int): Array<Item?> = arrayOfNulls(size)

    override fun makeAll(size: Int): Array<Item> = Array(size) { Item() }

    override fun take(values: Array<Item?>) {}
}

object NullableItemMaker : Maker<Item?> {
    override fun make(size: Int): Array<Item?> = arrayOfNulls(size)

    override fun makeAll(size: Int): Array<Item?> = arrayOfNulls(size)

    override fun take(values: Array<Item?>) {}
}

fun box(): String {
    val maker: Maker<Item> = ItemMaker
    if (maker.make(2).size != 2 || maker.makeAll(3).size != 3) return "sizes"
    val nullable: Maker<Item?> = NullableItemMaker
    if (nullable.make(2).size != 2 || nullable.makeAll(3).size != 3) return "nullable sizes"
    return "OK"
}
"#;

/// The bridges of an override of `T[]` results and parameters match kotlinc's.
#[test]
fn an_override_of_a_java_type_variable_array_matches_kotlinc() {
    let fixture = PluginFixture::new("java-generic-array-override");
    let sources = [("Source.kt", SOURCE)];
    let (java, _) = common::javac_compile(&[("Maker.java".to_string(), MAKER.to_string())], &[])
        .expect("javac compiles the interface");
    let classpath = vec![java];
    let reference = fixture.kotlinc("main", &sources, &classpath, &[]);
    let krusty = fixture.krusty("main", &sources, &classpath, &[]);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}
