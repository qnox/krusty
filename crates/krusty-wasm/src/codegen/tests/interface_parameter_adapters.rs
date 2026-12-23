use super::*;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

/// Inherited overrides taking a reference parameter (`T : Number`, `T : Comparable<T>`, `T`)
/// implement interface members that declare `Int`: the interface thunk boxes the scalar for the
/// implementation instead of declining the class.
const SCALAR_MEMBER_REFERENCE_IMPLEMENTATION: &str = "\
interface IIntParam { fun bar(x: Int): String }\n\
open class BaseNumParam<T : Number> {\n\
\x20   open fun bar(x: T): String = \"num:$x\"\n\
}\n\
class ChildParamNum : BaseNumParam<Int>(), IIntParam\n\
open class BaseCompParam<T : Comparable<T>> {\n\
\x20   open fun baz(x: T): String = \"comp:$x\"\n\
}\n\
interface IIntCompParam { fun baz(x: Int): String }\n\
class ChildParamComp : BaseCompParam<Int>(), IIntCompParam\n\
open class BaseAnyParam<T> {\n\
\x20   open fun qux(x: T): String = \"any:$x\"\n\
}\n\
interface IIntAnyParam { fun qux(x: Int): String }\n\
class ChildParamAny : BaseAnyParam<Int>(), IIntAnyParam\n\
fun box(): String {\n\
\x20   val p1: IIntParam = ChildParamNum()\n\
\x20   val p2: IIntCompParam = ChildParamComp()\n\
\x20   val p3: IIntAnyParam = ChildParamAny()\n\
\x20   return if (p1.bar(1) == \"num:1\" && p2.baz(2) == \"comp:2\" && p3.qux(3) == \"any:3\") \"OK\" else \"FAIL\"\n\
}\n";

#[test]
fn an_interface_thunk_boxes_a_scalar_parameter_for_a_reference_implementation() {
    for target in WasmTarget::ALL {
        let path = krusty::toolchain::kotlin_stdlib_klib_or_reason(
            krusty::backend::Backend::compilation_target(&WasmBackend::new(target)),
        )
        .unwrap_or_else(|reason| panic!("the exact target stdlib must be provisioned: {reason}"));
        let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            path,
            KlibStdlibSemantics::Wasm,
        )])
        .unwrap();
        let (artifacts, diagnostics) = compile_program_with_provider(
            target,
            Entry::Box,
            &[SCALAR_MEMBER_REFERENCE_IMPLEMENTATION],
            Box::new(libraries),
        );
        assert_eq!(diagnostics, Vec::<String>::new(), "{target:?}");
        assert_eq!(artifacts.len(), 2, "{target:?}");
    }
}
