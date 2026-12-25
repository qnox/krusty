//! Standalone conditionals under a declared expectation complete at that declared type while
//! preserving their branch-joined type for assignment smart-cast flow.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    let sources = [("Test.kt", source)];
    let classes = common::classes_against_kotlinc_module(&sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    let reference = common::kotlinc_box_files_result(&sources, "TestKt");
    assert_eq!(reference, "OK", "kotlinc runs the fixture");
    let krusty = common::compile_and_run_files_with_stdlib(&sources).expect("krusty runs fixture");
    assert_eq!(krusty, reference);
}

#[test]
fn declared_conditional_result_types_match_kotlinc() {
    assert_matches_kotlinc(
        "interface I\n\
         interface I2 : I {\n\
         \x20   fun func(): String\n\
         }\n\
         class A : I2 {\n\
         \x20   override fun func(): String = \"OK\"\n\
         }\n\
         class B : I2 {\n\
         \x20   override fun func(): String = \"B\"\n\
         }\n\
         class MyThrowable : Throwable(\"\")\n\
         fun <T : I2> materialize(): T = A() as T\n\
         var b = true\n\
         var b2 = true\n\
         var propI: I = object : I {}\n\
         class Holder {\n\
         \x20   var p: I = object : I {}\n\
         }\n\
         fun takeI(x: I) {}\n\
         fun myRun(x: () -> String): String = x()\n\
         \n\
         fun tryAssignSmartCast(): String {\n\
         \x20   val i: I\n\
         \x20   i = try {\n\
         \x20       materialize()\n\
         \x20   } catch (e: MyThrowable) {\n\
         \x20       B()\n\
         \x20   }\n\
         \x20   return i.func()\n\
         }\n\
         \n\
         fun whenAssignSmartCast(): String {\n\
         \x20   val i: I\n\
         \x20   i = when (b) {\n\
         \x20       true -> materialize()\n\
         \x20       else -> B()\n\
         \x20   }\n\
         \x20   return i.func()\n\
         }\n\
         \n\
         fun capturedWhenAssign(): String {\n\
         \x20   var i: I = object : I {}\n\
         \x20   return myRun {\n\
         \x20       i = when (b) {\n\
         \x20           true -> materialize()\n\
         \x20           else -> B()\n\
         \x20       }\n\
         \x20       i.func()\n\
         \x20   }\n\
         }\n\
         \n\
         fun capturedTryAssign(): String {\n\
         \x20   var i: I = object : I {}\n\
         \x20   return myRun {\n\
         \x20       i = try {\n\
         \x20           materialize()\n\
         \x20       } catch (e: MyThrowable) {\n\
         \x20           B()\n\
         \x20       }\n\
         \x20       i.func()\n\
         \x20   }\n\
         }\n\
         \n\
         fun valWhenDecl(): I {\n\
         \x20   val x: I = when (b) {\n\
         \x20       true -> A()\n\
         \x20       else -> B()\n\
         \x20   }\n\
         \x20   return x\n\
         }\n\
         \n\
         fun retWhenDecl(): I = when (b) {\n\
         \x20   true -> A()\n\
         \x20   else -> B()\n\
         }\n\
         \n\
         fun sameTypeIfAssignSmartCast(): String {\n\
         \x20   val x: I\n\
         \x20   x = if (b) A() else A()\n\
         \x20   return x.func()\n\
         }\n\
         \n\
         fun propWrites(h: Holder) {\n\
         \x20   propI = when (b) {\n\
         \x20       true -> A()\n\
         \x20       else -> B()\n\
         \x20   }\n\
         \x20   h.p = when (b) {\n\
         \x20       true -> A()\n\
         \x20       else -> B()\n\
         \x20   }\n\
         }\n\
         \n\
         fun numbers(): Number {\n\
         \x20   val x: Number = if (b) 1 else 2\n\
         \x20   return x\n\
         }\n\
         \n\
         fun nullableInt(): Int? {\n\
         \x20   val x: Int? = if (b) 1 else 2\n\
         \x20   return x\n\
         }\n\
         \n\
         fun elvisAssign(a: A?): I {\n\
         \x20   val x: I\n\
         \x20   x = a ?: B()\n\
         \x20   return x\n\
         }\n\
         \n\
         fun elvisNothingAssign(a: A?): String {\n\
         \x20   val x: I\n\
         \x20   x = a ?: return \"null\"\n\
         \x20   return x.func()\n\
         }\n\
         \n\
         fun callArg(): String {\n\
         \x20   takeI(when (b) {\n\
         \x20       true -> A()\n\
         \x20       else -> B()\n\
         \x20   })\n\
         \x20   return \"OK\"\n\
         }\n\
         \n\
         fun nestedIf(): I {\n\
         \x20   val x: I = if (b) {\n\
         \x20       if (b2) A() else B()\n\
         \x20   } else {\n\
         \x20       B()\n\
         \x20   }\n\
         \x20   return x\n\
         }\n\
         \n\
         @JvmInline\n\
         value class Inlined(val x: Int) : I\n\
         \n\
         fun vcIf(): I = if (b) Inlined(0) else Inlined(1)\n\
         \n\
         fun anyExpected(): Any {\n\
         \x20   val x: Any = when (b) {\n\
         \x20       true -> A()\n\
         \x20       else -> B()\n\
         \x20   }\n\
         \x20   return x\n\
         }\n\
         \n\
         fun box(): String {\n\
         \x20   val h = Holder()\n\
         \x20   propWrites(h)\n\
         \x20   val r1 = tryAssignSmartCast()\n\
         \x20   val r2 = whenAssignSmartCast()\n\
         \x20   val r3 = capturedWhenAssign()\n\
         \x20   val r4 = capturedTryAssign()\n\
         \x20   val r5 = sameTypeIfAssignSmartCast()\n\
         \x20   val r7 = elvisNothingAssign(A())\n\
         \x20   if (r1 != \"OK\" || r2 != \"OK\" || r3 != \"OK\" || r4 != \"OK\" ||\n\
         \x20       r5 != \"OK\" || elvisAssign(A()) !is A || r7 != \"OK\" ||\n\
         \x20       valWhenDecl() !is A || retWhenDecl() !is A ||\n\
         \x20       numbers() != 1 || nullableInt() != 1 || callArg() != \"OK\" ||\n\
         \x20       nestedIf() !is A || anyExpected() !is A || propI !is A || h.p !is A || vcIf() !is Inlined) {\n\
         \x20       return \"FAIL\"\n\
         \x20   }\n\
         \x20   return \"OK\"\n\
         }\n",
    );
}
