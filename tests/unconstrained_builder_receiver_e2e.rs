//! A builder lambda's call owns a type variable until the call is solved. A member lookup on a
//! receiver of that bare variable fails when nothing checked so far constrains it, even if a later
//! statement does.

use super::common;

const DECLARATIONS: &str = r#"interface Controller<F> {
    fun get(): F
    fun put(value: F)
}

class Box(val n: Int) {
    fun m() = 1
    fun self() = this
}

fun <E> generate(block: Controller<E>.() -> Unit): E = TODO()
fun <E> seeded(seed: E, block: Controller<E>.() -> Unit): E = TODO()
fun <T> measure(size: (T) -> Int, make: () -> T): Int = size(make())
fun <E> both(block: Controller<E>.(E) -> Unit): E = TODO()
fun <E> two(first: Controller<E>.() -> Unit, second: Controller<E>.() -> Unit): E = TODO()
"#;

#[test]
fn a_member_of_a_still_unconstrained_builder_variable_is_unresolved_like_kotlinc() {
    let source = format!(
        r#"{DECLARATIONS}
fun rejected() {{
    generate {{
        get().length
        put("")
    }}
    generate {{
        get().m()
        put(Box(1))
    }}
    generate {{
        val x = get().m()
        put(Box(1))
    }}
    generate {{
        val x = get()
        x.m()
        put(Box(1))
    }}
    generate {{
        get().self().n
        put(Box(1))
    }}
    generate {{
        get()?.m()
        put(Box(1))
    }}
    generate {{
        get()?.n
        put(Box(1))
    }}
    both {{
        it.length
        put("")
    }}
    both {{
        it.m()
        put(Box(1))
    }}
    two({{ get().length }}, {{ put("") }})
}}

fun accepted() {{
    generate {{
        put("")
        get().length
    }}
    generate {{
        put(Box(1))
        get().m()
    }}
    seeded("") {{
        get().length
    }}
    seeded(Box(1)) {{
        get().m()
    }}
    val expected: String = generate {{
        get().length
    }}
    val boxExpected: Box = generate {{
        get().m()
    }}
    measure({{ it.length }}, {{ "four" }})
    measure({{ it.m() }}, {{ Box(1) }})
    two({{ put("") }}, {{ get().length }})
    two({{ put(Box(1)) }}, {{ get().m() }})
}}
"#
    );
    common::assert_errors_match_kotlinc(&[("Main.kt", &source)], &[]);
}
