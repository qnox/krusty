//! Generic JVM `Signature` attributes for parameters and `var` fields of boxed generic value
//! classes unbox inner value classes in invariant argument positions until wrapped again or
//! reopened below a contravariant argument, matching `kotlinc`.

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn boxed_generic_value_class_signatures_match_kotlinc() {
    assert_module_matches_kotlinc(&[(
        "Main.kt",
        "@JvmInline value class IcLong<T : Long>(val l: T)\n\
         @JvmInline value class IcAny<T>(val a: T)\n\
         @JvmInline value class IcStr<T : String>(val s: T)\n\
         @JvmInline value class IcOverIc<T : IcLong<Long>>(val o: T)\n\
         @JvmInline value class IcBox<T>(val b: Box<T>)\n\
         @JvmInline value class IcOut<out T>(val a: T)\n\
         @JvmInline value class IcIn<in T>(val a: Any?)\n\
         class Box<T>(val x: T)\n\
         class Cov<out T>(val x: T)\n\
         class Contra<in T>\n\
         \n\
         fun fOverIc(o: IcOverIc<IcLong<Long>>?): IcOverIc<IcLong<Long>>? = o\n\
         fun fAnyOfIc(o: IcAny<IcLong<Long>>?): IcAny<IcLong<Long>>? = o\n\
         fun fAnyOfNullableIc(o: IcAny<IcLong<Long>?>?): IcAny<IcLong<Long>?>? = o\n\
         fun fAnyOfNullableStr(o: IcAny<IcStr<String>?>?): IcAny<IcStr<String>?>? = o\n\
         fun fAnyOfBox(o: IcAny<Box<IcLong<Long>>>?): IcAny<Box<IcLong<Long>>>? = o\n\
         fun fAnyOfList(o: IcAny<List<IcLong<Long>>>?): IcAny<List<IcLong<Long>>>? = o\n\
         fun fAnyOfCov(o: IcAny<Cov<IcLong<Long>>>?): IcAny<Cov<IcLong<Long>>>? = o\n\
         fun fAnyOfContra(o: IcAny<Contra<IcLong<Long>>>?): IcAny<Contra<IcLong<Long>>>? = o\n\
         fun fAnyOfArray(o: IcAny<Array<IcLong<Long>>>?): IcAny<Array<IcLong<Long>>>? = o\n\
         fun fAnyOfNullableOverIc(o: IcAny<IcOverIc<IcLong<Long>>?>?): IcAny<IcOverIc<IcLong<Long>>?>? = o\n\
         fun fAnyOfIcBox(o: IcAny<IcBox<IcLong<Long>>>?): IcAny<IcBox<IcLong<Long>>>? = o\n\
         fun fAnyOfUInt(o: IcAny<UInt>?): IcAny<UInt>? = o\n\
         fun fAnyOfNullableUInt(o: IcAny<UInt?>?): IcAny<UInt?>? = o\n\
         fun fAnyOfResult(o: IcAny<Result<Int>>?): IcAny<Result<Int>>? = o\n\
         fun fAnyOfNullableResult(o: IcAny<Result<Int>?>?): IcAny<Result<Int>?>? = o\n\
         fun fAnyOfFn(o: IcAny<() -> IcLong<Long>>?): IcAny<() -> IcLong<Long>>? = o\n\
         fun fAnyOfSuspendFn(o: IcAny<suspend () -> IcLong<Long>>?): IcAny<suspend () -> IcLong<Long>>? = o\n\
         fun fOut(o: IcOut<IcLong<Long>>?): IcOut<IcLong<Long>>? = o\n\
         fun fOutBox(o: IcOut<Box<IcLong<Long>>>?): IcOut<Box<IcLong<Long>>>? = o\n\
         fun fIn(o: IcIn<IcLong<Long>>?): IcIn<IcLong<Long>>? = o\n\
         fun fResult(r: Result<IcLong<Long>>?): Result<IcLong<Long>>? = r\n\
         fun fBoxOfOverIc(b: Box<IcOverIc<IcLong<Long>>>): Box<IcOverIc<IcLong<Long>>> = b\n\
         fun fListOfOverIc(l: List<IcOverIc<IcLong<Long>>?>): List<IcOverIc<IcLong<Long>>?> = l\n\
         fun <U : IcLong<Long>> fTypeParam(o: IcOverIc<U>?): IcOverIc<U>? = o\n\
         suspend fun fSuspendOverIc(o: IcOverIc<IcLong<Long>>?): IcOverIc<IcLong<Long>>? = o\n\
         \n\
         val topVal: IcOverIc<IcLong<Long>>? = null\n\
         var topVar: IcOverIc<IcLong<Long>>? = null\n\
         \n\
         class Holder(\n\
         \x20   val valOverIc: IcOverIc<IcLong<Long>>?,\n\
         \x20   var varOverIc: IcOverIc<IcLong<Long>>?,\n\
         \x20   var varAny: IcAny<IcLong<Long>>?,\n\
         ) {\n\
         \x20   fun member(p: IcOverIc<IcLong<Long>>?): IcOverIc<IcLong<Long>>? = p\n\
         }\n",
    )]);
}
