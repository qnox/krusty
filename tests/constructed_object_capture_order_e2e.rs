//! kotlinc lays out the constructor parameters of an anonymous object that reads captured values
//! in its property initializers as the values the object reads itself first, then the values it
//! passes on to objects its initializers construct, each group in source order.

use super::common;

#[test]
fn constructor_captures_follow_the_objects_own_reads_like_kotlinc() {
    const SRC: &str = r#"interface Greeter { fun greet(): String }

interface Holder {
    val first: String?
    val greeter: Greeter
    val second: String?
    val other: Greeter
}

fun build(x: String, y: String, z: String, a: String?, b: String?): Holder {
    val rx = x.trim()
    val ry = y.trim()
    val rz = z.trim()
    val ra = a?.trim()
    val rb = b?.trim()
    return object : Holder {
        override val first: String? = ra
        override val greeter: Greeter = object : Greeter {
            override fun greet(): String = rx + ry
        }
        override val second: String? = rb
        override val other: Greeter = object : Greeter {
            override fun greet(): String = rz + rx
        }
    }
}

fun buildLeadingObject(x: String, y: String, a: String?): Holder {
    val rx = x.trim()
    val ry = y.trim()
    val ra = a?.trim()
    return object : Holder {
        override val greeter: Greeter = object : Greeter {
            override fun greet(): String = rx + ry
        }
        override val first: String? = ra
        override val second: String? = null
        override val other: Greeter get() = greeter
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("ConstructedObjectCaptures.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
