//! The inferred result type of an expression-bodied function whose body casts to a bare generic
//! type (`fun f(x: Collection<Int>) = x as List`) takes the classifier's arguments from the
//! operand, exactly as the same cast does inside a block body. The mismatch at the end pins the
//! inferred type itself; every program goes through kotlinc and the complete reports are compared.

use super::common;

#[test]
fn an_expression_bodied_cast_to_a_bare_type_infers_the_operands_arguments() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "typealias L<T> = List<T>\n\
             typealias NL<T> = List<T>?\n\
             typealias Fixed = List<*>\n\
             typealias MMTT<T> = MutableMap<T, T>\n\
             fun alias(x: Collection<Int>) = x as L\n\
             fun safeAlias(x: Collection<Int>) = x as? L\n\
             fun nullableAlias(x: Collection<Int>) = x as NL\n\
             fun plain(x: Collection<Int>) = x as List\n\
             fun fixed(x: Collection<Int>) = x as Fixed\n\
             fun nullableOperand(x: Collection<Int>?) = x as List\n\
             fun mutable(x: Collection<Int>) = x as MutableList\n\
             fun wrongAlias(x: Map<Any, Any>) = x as MMTT\n\
             fun use(c: Collection<Int>) {\n\
             \x20   val a: List<Int> = alias(c)\n\
             \x20   val b: List<Int>? = safeAlias(c)\n\
             \x20   val n: List<Int>? = nullableAlias(c)\n\
             \x20   val p: List<Int> = plain(c)\n\
             \x20   val f: List<*> = fixed(c)\n\
             \x20   val o: List<Int> = nullableOperand(c)\n\
             \x20   val m: MutableList<Int> = mutable(c)\n\
             \x20   val wrong: List<String> = alias(c)\n\
             }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

/// A cast to an ordinary type is that type whatever its operand is, so an operand the signature
/// stage cannot type (a lambda against a star-returning function type) does not block the result.
#[test]
fn an_expression_bodied_cast_to_an_ordinary_type_does_not_need_its_operand_typed() {
    assert_eq!(
        common::expect_box_run_with_stdlib(
            "fun invoke(f: Function1<Any?, *>) = f(\"OK\")\n\
             fun box() = invoke { it } as String\n",
            "CastOperandNotTyped",
        ),
        "OK"
    );
}
