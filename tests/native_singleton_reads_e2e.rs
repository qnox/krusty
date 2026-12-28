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
        include_str!("box_regressions/SingletonConstructedOnce.kt"),
        "SingletonConstructedOnce",
    );
}

#[test]
fn an_object_whose_initialization_failed_fails_again_on_every_read() {
    expect_ok_everywhere(
        include_str!("box_regressions/SingletonFailedInitializationRepeats.kt"),
        "SingletonFailedInitializationRepeats",
    );
}

/// A failed object or companion initializer fails every read the way kotlinc-native's does: the
/// same exception type and message on the first and the second read. The JVM answers the second
/// read differently, so the reference is kotlinc-native, not the JVM.
#[test]
fn a_failed_object_and_companion_initializer_fail_as_they_do_on_kotlinc_native() {
    let source = "object Broken { val value: Int = error(\"object boom\") }\n\
        class Owner { companion object { val value: Int = error(\"companion boom\") } }\n\
        fun failure(read: () -> Int): String =\n\
        \x20   try { \"read ${read()}\" } catch (e: Throwable) { \"${e::class.simpleName}:${e.message}\" }\n\
        fun box(): String = listOf(\n\
        \x20   failure { Broken.value }, failure { Broken.value },\n\
        \x20   failure { Owner.value }, failure { Owner.value },\n\
        ).joinToString(\"|\")\n";
    let Some(expected) = super::common::kotlin_native_box(source) else {
        return;
    };
    expect_native_box(
        source,
        "SingletonFailedInitializationAsKotlincNative",
        &expected,
    );
}
