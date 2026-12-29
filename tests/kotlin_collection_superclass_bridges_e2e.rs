//! A class whose superclass is a Kotlin collection base (`kotlin.collections.AbstractCollection`,
//! `AbstractList`, `AbstractSet`, `AbstractMap`) inherits that base's generic members as fake
//! overrides in its own type arguments, so like kotlinc it writes the bridges a Java collection
//! superclass would get: `contains(String)` calling the base's `contains(Object)` with
//! `invokespecial`, then the final type-safe `contains(Object)` that tests its argument. The fake
//! overrides come from the class's own read-only faces and are mapped like Kotlin declarations: a
//! substituted `Int` parameter is `int` (`containsValue(int)` boxes it for the base), the result of
//! a type parameter is boxed (`Integer get(String)`), and their locals keep the builtin's names.
//! The inherited `java.util.Map.getOrDefault` default joins them. Each class is compared byte for
//! byte with kotlinc's, and Java's `java.util` interface calls reach the members.

use super::common;

const ABSTRACT_BASES: &str = "abstract class Items : AbstractCollection<String>()
abstract class Rows : AbstractList<String>()
abstract class Tags : AbstractSet<String>()
abstract class Counts : AbstractMap<String, Int>()
";

#[test]
fn a_kotlin_collection_base_leaves_its_type_safe_bridges_to_the_class_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "KotlinCollectionBases",
        ABSTRACT_BASES,
        &["Items", "Rows", "Tags", "Counts"],
    );
}

const CONCRETE_BASES: &str = "class Names : AbstractList<String>() {
    override val size: Int get() = 2
    override fun get(index: Int): String = \"n$index\"
}

class Totals : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> get() = mapOf(\"a\" to 1).entries
}

class Labels : AbstractSet<String>() {
    override val size: Int get() = 1
    override fun iterator(): Iterator<String> = listOf(\"t\").iterator()
}
";

#[test]
fn a_concrete_kotlin_collection_subclass_gets_the_bridges_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "KotlinCollectionSubclasses",
        CONCRETE_BASES,
        &["Names", "Totals", "Labels"],
    );
}

#[test]
fn java_reaches_a_kotlin_collection_subclass_through_its_bridges_like_kotlinc() {
    let program = format!(
        "{CONCRETE_BASES}
fun call(owner: Class<*>, receiver: Any, name: String, vararg arguments: Any?): Any? =
    owner.methods.single {{ it.name == name && it.parameterCount == arguments.size }}
        .invoke(receiver, *arguments)

fun box(): String {{
    val list = Names()
    val map = Totals()
    val set = Labels()
    val outcome = listOf(
        call(java.util.Collection::class.java, list, \"contains\", \"n1\"),
        call(java.util.Collection::class.java, list, \"contains\", 1),
        call(java.util.List::class.java, list, \"indexOf\", \"n1\"),
        call(java.util.List::class.java, list, \"lastIndexOf\", 1),
        call(java.util.Map::class.java, map, \"containsValue\", 1),
        call(java.util.Map::class.java, map, \"containsValue\", \"1\"),
        call(java.util.Map::class.java, map, \"getOrDefault\", \"a\", 5),
        call(java.util.Map::class.java, map, \"getOrDefault\", \"b\", 5),
        call(java.util.Map::class.java, map, \"getOrDefault\", 3, 5),
        call(java.util.Map::class.java, map, \"get\", 3),
        call(java.util.Collection::class.java, set, \"contains\", \"t\"),
        call(java.util.Collection::class.java, set, \"contains\", 2),
    ).joinToString()
    val expected = \"true, false, 1, -1, true, false, 1, 5, 5, null, true, false\"
    return if (outcome == expected) \"OK\" else outcome
}}
"
    );
    common::expect_box_same_as_kotlinc(&program, "kotlin_collection_superclass_bridges");
}

const RENAMED_AND_DEFAULT_MEMBERS: &str = "package inherited

abstract class Rows : AbstractMutableList<String>()

class JavaTotals : java.util.AbstractMap<String, Int>() {
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>>
        get() = java.util.HashMap<String, Int>().entries
}
";

/// `AbstractMutableList`'s abstract `removeAt` gives `abstract String removeAt(int)`, the final
/// `String remove(int)` and the ordinary `Object removeAt(int)` bridge; every method of `Rows` is
/// kotlinc's, compared as a set because kotlinc orders the inherited members differently (SPEC:
/// not yet like kotlinc). Under a Java base, `java.util.Map`'s `getOrDefault` and `remove(K, V)`
/// defaults give kotlinc's methods, and their specializations keep the builtin's parameter names.
/// Of `JavaTotals`, the declarations are compared as a set and those two bridges byte for byte:
/// its final type-safe bridges still lack kotlinc's `null` shortcut, a gap the class had before.
#[test]
fn a_renamed_member_and_an_inherited_default_get_their_bridges_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "RenamedAndDefaultMembers.kt",
        RENAMED_AND_DEFAULT_MEMBERS,
    )]);
    let (mut reference, mut krusty) = classes.method_blocks("inherited/Rows");
    reference.sort();
    krusty.sort();
    assert_eq!(krusty, reference, "Rows: every method as kotlinc writes it");

    let (reference, krusty) = classes.method_blocks("inherited/JavaTotals");
    let declarations = |blocks: &[(String, String)]| {
        let mut declarations: Vec<_> = blocks
            .iter()
            .map(|(declaration, _)| declaration.clone())
            .collect();
        declarations.sort();
        declarations
    };
    assert_eq!(
        declarations(&krusty),
        declarations(&reference),
        "JavaTotals: kotlinc's methods"
    );
    for member in [
        "public java.lang.Integer getOrDefault(java.lang.String, java.lang.Integer);",
        "public boolean remove(java.lang.String, java.lang.Integer);",
    ] {
        let block = |blocks: &[(String, String)]| {
            blocks
                .iter()
                .find(|(declaration, _)| declaration == member)
                .map(|(_, body)| body.clone())
                .unwrap_or_else(|| panic!("JavaTotals declares no `{member}`"))
        };
        assert_eq!(block(&krusty), block(&reference), "JavaTotals `{member}`");
    }
}

/// A Kotlin class over a Java collection keeps its Java members' reference slots: `Child` takes
/// `getOrDefault` from `java.util.HashMap` through `Parent`, so `Parent`'s final
/// `getOrDefault(Object, Integer)` bridge is not written again, whatever language `Parent` is in.
#[test]
fn a_java_member_inherited_through_a_kotlin_class_keeps_its_reference_slots_like_kotlinc() {
    let library = common::compile_libs_build(
        "KotlinOverJavaMapLibrary",
        &[(
            "Lib.kt",
            "package lib\n\nopen class Parent : java.util.HashMap<String, Int>()\n",
        )],
    )
    .expect("krusty builds the dependency");
    let reference = library
        .reference_out()
        .expect("reference kotlinc builds the dependency")
        .to_path_buf();
    common::assert_classes_identical_to_kotlinc_over_own_libraries(
        "KotlinOverJavaMap",
        "package app\n\nclass Child : lib.Parent()\n",
        &["app/Child"],
        &[reference],
        &[library.krusty_out().to_path_buf()],
    );
}

const MUTABLE_BASES: &str = "package inherited

class Keys : AbstractMutableSet<String>() {
    override val size: Int get() = 0
    override fun add(element: String): Boolean = false
    override fun iterator(): MutableIterator<String> = ArrayList<String>().iterator()
}

class Entries : AbstractMutableCollection<String>() {
    override val size: Int get() = 0
    override fun add(element: String): Boolean = false
    override fun iterator(): MutableIterator<String> = ArrayList<String>().iterator()
}
";

/// The bridges of a `kotlin.collections.AbstractMutable*` subclass follow kotlinc's order of the
/// class's fake overrides: the mutable interface's own `remove`, then the read-only `contains` it
/// inherits, not the order `java.util.AbstractCollection`'s class file lists them (`contains`
/// first). The declarations are compared in their emitted order.
#[test]
fn a_mutable_collection_base_orders_its_special_bridges_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("MutableBases.kt", MUTABLE_BASES)]);
    for class in ["inherited/Keys", "inherited/Entries"] {
        let (reference, krusty) = classes.method_blocks(class);
        let declarations = |blocks: &[(String, String)]| {
            blocks
                .iter()
                .map(|(declaration, _)| declaration.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            declarations(&krusty),
            declarations(&reference),
            "{class}: methods in kotlinc's order"
        );
    }
}

const MUTABLE_LIST: &str = "package inherited

class Names : AbstractMutableList<String>() {
    override val size: Int get() = 0
    override fun get(index: Int): String = \"\"
    override fun add(index: Int, element: String) {}
    override fun removeAt(index: Int): String = \"\"
    override fun set(index: Int, element: String): String = \"\"
}
";

/// A class that declares `removeAt` itself still writes kotlinc's final `String remove(int)`, the
/// bridge under the physical name `java.util.List.remove(int)` at the substituted result, just
/// before its `Object removeAt(int)` override bridge. The declarations are compared in their
/// emitted order and that bridge byte for byte; the other bridges' local names are a separate gap.
#[test]
fn a_mutable_list_subclass_writes_the_final_remove_by_index_bridge_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("MutableList.kt", MUTABLE_LIST)]);
    let (reference, krusty) = classes.method_blocks("inherited/Names");
    let declarations = |blocks: &[(String, String)]| {
        blocks
            .iter()
            .map(|(declaration, _)| declaration.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(declarations(&krusty), declarations(&reference));
    let block = |blocks: &[(String, String)]| {
        blocks
            .iter()
            .find(|(declaration, _)| declaration == "public final java.lang.String remove(int);")
            .map(|(_, body)| body.clone())
            .expect("Names declares the final remove(int) bridge")
    };
    assert_eq!(block(&krusty), block(&reference));
}

const MUTABLE_MAPS: &str = "package inherited

class Counts : AbstractMutableMap<String, Int>() {
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>>
        get() = HashMap<String, Int>().entries
    override fun put(key: String, value: Int): Int? = null
}

class Keyed : AbstractMutableMap<Int, String>() {
    override val entries: MutableSet<MutableMap.MutableEntry<Int, String>>
        get() = HashMap<Int, String>().entries
    override fun put(key: Int, value: String): String? = null
}
";

/// `Map.remove(key, value)` is one of the mutable-only JDK members kotlinc's mapped scope adds, so
/// a class below `AbstractMutableMap` sees it as a Java declaration: both positions are boxed
/// reference slots (`remove(Integer, String)` beside `getOrDefault(int, String)`), and the final
/// `remove(Object, Object)` bridge lets a null argument through before its type test.
#[test]
fn a_mutable_map_subclass_sees_the_jdk_remove_with_java_reference_slots_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("MutableMaps.kt", MUTABLE_MAPS)]);
    for class in ["inherited/Counts", "inherited/Keyed"] {
        let (reference, krusty) = classes.method_blocks(class);
        let declarations = |blocks: &[(String, String)]| {
            blocks
                .iter()
                .map(|(declaration, _)| declaration.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(declarations(&krusty), declarations(&reference), "{class}");
        for block in reference.iter().filter(|(declaration, _)| {
            declaration.contains(" remove(") && declaration.contains(",")
        }) {
            let found = krusty
                .iter()
                .find(|(declaration, _)| *declaration == block.0)
                .unwrap_or_else(|| panic!("{class} declares no `{}`", block.0));
            assert_eq!(found, block, "{class}: `{}`", block.0);
        }
    }
}

const JAVA_ABSTRACT_COLLECTIONS: &str = "package inherited

abstract class Totals : java.util.AbstractMap<String, Int>()

abstract class Rows : java.util.AbstractList<String>()

class Pairs : java.util.HashMap<String, Int>() {
    override fun get(key: String): Int? = null
}
";

/// kotlinc lists a fake override where its Kotlin name first enters the callable names of the
/// superclass chain, a Java class's fields before its methods: `java.util.AbstractMap` has a field
/// `values`, so `getValues` leads the class, and `remove(Object)` follows `AbstractList.remove(int)`,
/// which names it, ahead of `contains`. `keys` is reached last, where `Map`'s own names enter, as
/// it is `keySet` in Java. The declarations are compared in their emitted order.
#[test]
fn a_java_collection_subclass_lists_its_bridges_in_kotlincs_name_order() {
    let classes = common::classes_against_kotlinc_module(&[(
        "JavaAbstractCollections.kt",
        JAVA_ABSTRACT_COLLECTIONS,
    )]);
    for class in ["inherited/Totals", "inherited/Rows", "inherited/Pairs"] {
        let (reference, krusty) = classes.method_blocks(class);
        let declarations = |blocks: &[(String, String)]| {
            blocks
                .iter()
                .map(|(declaration, _)| declaration.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(declarations(&krusty), declarations(&reference), "{class}");
    }
}

const JAVA_COLLECTION_BASES: &str = "package inherited

abstract class Keyed : java.util.AbstractMap<String, Int>()

abstract class Positioned : java.util.AbstractList<String>()

abstract class Members : java.util.AbstractSet<String>()

class Pure : java.util.ArrayList<String>()

class PureMap : java.util.HashMap<String, Int>()

class Synchronized : java.util.Vector<String>()

class Sorted : java.util.TreeMap<String, Int>()

class Linked : java.util.LinkedList<String>()

class Queue : java.util.ArrayDeque<String>()

class Ordered : java.util.LinkedHashSet<String>()

class Keys : java.util.IdentityHashMap<String, Int>()

class Concurrent : java.util.concurrent.ConcurrentHashMap<String, Int>()
";

/// A special bridge tests its argument before it reaches the member. kotlinc takes the type of the
/// tested position from the member the bridge forwards to, and a Java class states its members over
/// platform type variables, whose positions accept null: the test lets null through. Only a Java
/// class kotlinc treats as a pure implementation of the mutable collection (`ArrayList`, `HashMap`)
/// has rigid, non-null variables, and a Kotlin declaration keeps its own types.
#[test]
fn a_java_collection_subclass_tests_bridge_arguments_by_the_platform_type_of_its_member() {
    let classes = common::classes_against_kotlinc_module(&[("Bases.kt", JAVA_COLLECTION_BASES)]);
    for class in [
        "inherited/Keyed",
        "inherited/Positioned",
        "inherited/Members",
        "inherited/Pure",
        "inherited/PureMap",
        "inherited/Synchronized",
        "inherited/Sorted",
        "inherited/Linked",
        "inherited/Queue",
        "inherited/Ordered",
        "inherited/Keys",
        "inherited/Concurrent",
    ] {
        let (reference, krusty) = classes.method_blocks(class);
        let bridges = |blocks: &[(String, String)]| {
            blocks
                .iter()
                .filter(|(declaration, _)| {
                    declaration.starts_with("public final ")
                        && declaration.contains("(java.lang.Object")
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        assert!(
            !bridges(&reference).is_empty(),
            "{class} has special bridges"
        );
        for block in bridges(&reference) {
            let found = bridges(&krusty)
                .into_iter()
                .find(|(declaration, _)| *declaration == block.0)
                .unwrap_or_else(|| panic!("{class} declares no `{}`", block.0));
            assert_eq!(found, block, "{class}: `{}`", block.0);
        }
        assert_eq!(bridges(&krusty).len(), bridges(&reference).len(), "{class}");
    }
}

const PURE_MAP_DEFAULTS: &str = "package inherited

class Sorted : java.util.TreeMap<String, Int>()

class Boxed : java.util.AbstractMap<String, Int>() {
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>>
        get() = HashMap<String, Int>().entries
}
";

/// The interface defaults a class inherits through a pure implementation (`TreeMap` over
/// `NavigableMap`) are the builtin's own Kotlin members over the class's rigid type arguments, so
/// a substituted `Int` is the primitive slot; through any other Java class its type arguments are
/// platform types and the slot is the boxed reference.
#[test]
fn an_interface_default_under_a_pure_implementation_takes_the_kotlin_slots_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("PureDefaults.kt", PURE_MAP_DEFAULTS)]);
    for class in ["inherited/Sorted", "inherited/Boxed"] {
        let (reference, krusty) = classes.method_blocks(class);
        let declarations = |blocks: &[(String, String)]| {
            blocks
                .iter()
                .filter(|(declaration, _)| declaration.contains("getOrDefault"))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(declarations(&krusty), declarations(&reference), "{class}");
    }
}

const VALUE_CLASS_MAP_VALUES: &str =
    include_str!("box_regressions/sourceSuperclassValueClassMapValues.kt");

fn value_class_map_values() -> String {
    VALUE_CLASS_MAP_VALUES.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline")
}

/// A map value that is a value class takes the carrier in the entries and the final bridges that
/// mention it as a non-null type (`getOrDefault-0ailtsU(String, int)`, the final
/// `getOrDefault(Object, int)`), while the nullable `get` result stays the box. The erased
/// `getOrDefault(Object, Object)` unboxes its default and boxes the carrier it answers.
#[test]
fn a_value_class_map_value_uses_the_carrier_in_the_inherited_bridges_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassMapValues",
        &value_class_map_values(),
        &["Sub"],
    );
}

#[test]
fn a_value_class_map_value_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(&value_class_map_values(), "ValueClassMapValuesRun");
}

/// PLATFORM-SPECIFIC: `Map.getOrDefault` is a JVM interface default that Kotlin/Native and Wasm
/// lack, so the default's carrier reaching the bridges is only exercised here.
#[test]
fn a_value_class_map_value_default_reaches_the_bridges_through_the_map_interface() {
    let program = format!(
        "{}\nfun defaults(): String {{
    val sub = Sub(mapOf(\"a\" to Key(1)))
    val map: Map<String, Key> = sub
    if (map.getOrDefault(\"b\", Key(7)).id != 7) return \"fail default\"
    if (map.getOrDefault(\"a\", Key(7)).id != 1) return \"fail present\"
    @Suppress(\"UNCHECKED_CAST\")
    val erased = sub as Map<Any?, Any?>
    if (erased.getOrDefault(3, 4) != 4) return \"fail foreign key\"
    if (erased.getOrDefault(\"a\", Key(5)) != Key(1)) return \"fail erased\"
    return \"OK\"
}}
",
        value_class_map_values().replace("fun box(): String {", "fun boxShared(): String {")
    )
    .replace("fun defaults(): String {", "fun box(): String {\n    val shared = boxShared()\n    if (shared != \"OK\") return shared");
    common::expect_box_same_as_kotlinc(&program, "ValueClassMapValueDefault");
}

const VALUE_CLASS_ELEMENT: &str = "@JvmInline
value class Z(val x: Int)

class Zs : AbstractMutableList<Z>() {
    private val items = mutableListOf(Z(1), Z(2))
    override val size: Int get() = items.size
    override fun get(index: Int): Z = items[index]
    override fun set(index: Int, element: Z): Z = items.set(index, element)
    override fun add(index: Int, element: Z) = items.add(index, element)
    override fun removeAt(index: Int): Z = items.removeAt(index)
}
";

/// The inherited `remove(element)` of a collection over an `Int`-backed value class is mangled over
/// the declared `Z` (`remove-IQRRRT4`) and takes the box `Z` in its physical slot, never `int`, beside
/// the final `remove(Object)` that tests its argument. Its name and descriptor are kotlinc's; the
/// value-class `removeAt` members are left out, whose names differ from kotlinc's for another reason.
#[test]
fn a_collection_over_an_int_backed_value_class_mangles_remove_over_the_declared_element() {
    let program = format!(
        "{VALUE_CLASS_ELEMENT}
fun box(): String {{
    val outcome = Zs::class.java.declaredMethods
        .filter {{ it.name.startsWith(\"remove\") && !it.name.startsWith(\"removeAt\") }}
        .map {{ method -> method.name + method.parameterTypes.joinToString(prefix = \"(\", postfix = \")\") {{ it.name }} + method.returnType.name }}
        .sorted()
        .joinToString()
    val expected = \"remove(int)int, remove(java.lang.Object)boolean, remove-IQRRRT4(Z)boolean\"
    return if (outcome == expected) \"OK\" else outcome
}}
"
    );
    common::expect_box_same_as_kotlinc(&program, "int_backed_value_class_remove_bridges");
}
