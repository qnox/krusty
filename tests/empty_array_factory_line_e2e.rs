//! An empty array factory call (`arrayOf()`, `intArrayOf()`) is a bare `anewarray`/`newarray` with
//! no element stores, and kotlinc gives it no line of its own: the line is entered at the store of
//! the value into its local, on the declaration's line.

use super::common;

#[test]
fn an_empty_array_factory_enters_its_line_at_the_store() {
    let classes = common::classes_against_kotlinc_module(&[(
        "Empty.kt",
        "package empty\n\
         \n\
         fun declared(): Array<String> {\n\
         \x20   val x: Array<String> =\n\
         \x20       arrayOf()\n\
         \x20   return x\n\
         }\n\
         \n\
         fun primitive(): IntArray {\n\
         \x20   val y =\n\
         \x20       intArrayOf()\n\
         \x20   return y\n\
         }\n\
         \n\
         fun inline(): String {\n\
         \x20   val z = arrayOf<String>()\n\
         \x20   return if (z.size == 0) \"OK\" else \"no\"\n\
         }\n",
    )]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
