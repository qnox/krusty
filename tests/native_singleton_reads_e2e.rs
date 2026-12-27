//! An object's instance is read from its slot, and only an absent instance asks the object's
//! getter. Behaviour is checked against the JVM first, then on Native; the emitted object shows
//! where a read goes.

use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};

use krusty::backend::Backend as _;
use krusty::diag::DiagSink;
use krusty::source::SourceInput;
use krusty_native::{CraneliftBackend, Entry, NativeTarget};

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

fn expect_ok_everywhere(source: &str, stem: &str) {
    expect_box_ok_with_stdlib(source, stem);
    expect_native_box(source, stem, "OK");
}

/// Compile one source far enough to inspect the relocatable object.
fn native_object(source: &str, stem: &str) -> Option<Vec<u8>> {
    let target = NativeTarget::host()?;
    krusty::toolchain::stdlib_jar().expect("the native tests require the stdlib jar");
    krusty::toolchain::jdk_modules()?;
    let classpath = std::sync::Arc::new(krusty::toolchain::stdlib_and_jdk_classpath());
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(classpath)
            .expect("JVM provider initialization"),
    );
    let inputs = [SourceInput::kotlin(source).with_file_stem(stem)];
    let features = krusty::features::LangFeatures::from_environment();
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target).with_entry(Entry::Box);
    let platform = krusty::frontend::PlatformProvider::new(backend.compilation_target(), platform);
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        platform,
        &krusty::features::Session::new(features.clone(), stem),
        &mut diags,
    );
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &[stem.to_string()], &backend, &mut diags);
    let messages = diags
        .diags
        .into_iter()
        .map(|diagnostic| diagnostic.msg)
        .collect::<Vec<_>>();
    assert_eq!(messages, Vec::<String>::new(), "{stem}");
    let mut objects = artifacts
        .into_iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes)
        .collect::<Vec<_>>();
    assert_eq!(objects.len(), 1, "{stem}: expected one emitted object");
    objects.pop()
}

fn is_slot(name: &str) -> bool {
    name.ends_with("__slot")
}

/// How many times code other than an object's own getter refers to an instance slot.
fn slot_reads_outside_getters(object: &[u8]) -> usize {
    let file = object::File::parse(object).expect("the native object parses");
    let getters: Vec<_> = file
        .symbols()
        .filter(|symbol| {
            symbol
                .name()
                .is_ok_and(|name| name.starts_with("kt_singleton_") && name.ends_with("_get"))
        })
        .filter_map(|symbol| {
            let section = symbol.section_index()?;
            Some((section, symbol.address()..symbol.address() + symbol.size()))
        })
        .collect();
    let mut count = 0;
    for section in file.sections() {
        for (offset, relocation) in section.relocations() {
            if getters
                .iter()
                .any(|(owner, range)| *owner == section.index() && range.contains(&offset))
            {
                continue;
            }
            let RelocationTarget::Symbol(index) = relocation.target() else {
                continue;
            };
            let named = file
                .symbol_by_index(index)
                .and_then(|symbol| symbol.name())
                .is_ok_and(is_slot);
            if named {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn a_read_of_an_object_checks_its_slot_before_calling_the_getter() {
    let Some(object) = native_object(
        "object Counter { var n = 41 }\n\
         fun value(): Int = Counter.n + 1\n\
         fun box() = if (value() == 42) \"OK\" else \"fail\"\n",
        "SingletonSlotRead",
    ) else {
        return;
    };
    assert!(slot_reads_outside_getters(&object) >= 1);
}

#[test]
fn an_object_is_constructed_once_when_first_read_and_keeps_its_state() {
    expect_ok_everywhere(
        "var constructed = 0\n\
         object Counter {\n\
         \x20   var n = 0\n\
         \x20   init { constructed++ }\n\
         }\n\
         fun box(): String {\n\
         \x20   if (constructed != 0) return \"fail: constructed early $constructed\"\n\
         \x20   for (i in 0 until 5) Counter.n += i\n\
         \x20   if (constructed != 1) return \"fail: constructed $constructed\"\n\
         \x20   return if (Counter.n == 10 && Counter === Counter) \"OK\" else \"fail: ${Counter.n}\"\n\
         }\n",
        "SingletonConstructedOnce",
    );
}

#[test]
fn an_object_whose_initialization_failed_fails_again_on_every_read() {
    expect_ok_everywhere(
        "object Broken { val value: Int = error(\"boom\") }\n\
         fun box(): String {\n\
         \x20   var failures = 0\n\
         \x20   repeat(3) {\n\
         \x20       try { Broken.value } catch (e: Throwable) { failures++ }\n\
         \x20   }\n\
         \x20   return if (failures == 3) \"OK\" else \"fail: $failures\"\n\
         }\n",
        "SingletonFailedInitialization",
    );
}
