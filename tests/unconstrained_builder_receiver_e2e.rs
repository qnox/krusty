//! A builder lambda's call owns a type variable until the call is solved. A member lookup on a
//! receiver of that bare variable fails when nothing checked so far constrains it, even if a later
//! statement does.

use super::common;

const DECLARATIONS: &str = r#"interface Controller<F> {
    fun get(): F
    fun put(value: F)
}

fun <E> generate(block: Controller<E>.() -> Unit): E = TODO()
fun <E> seeded(seed: E, block: Controller<E>.() -> Unit): E = TODO()
fun <T> measure(size: (T) -> Int, make: () -> T): Int = size(make())
fun <E> both(block: Controller<E>.(E) -> Unit): E = TODO()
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
    both {{
        it.length
        put("")
    }}
}}

fun accepted() {{
    generate {{
        put("")
        get().length
    }}
    seeded("") {{
        get().length
    }}
    val expected: String = generate {{
        get().length
    }}
    measure({{ it.length }}, {{ "four" }})
}}
"#
    );
    common::assert_errors_match_kotlinc(&[("Main.kt", &source)], &[]);
}
