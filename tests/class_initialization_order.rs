//! PLATFORM-SPECIFIC: each platform's order of class initialization.
//!
//! Kotlin initializes a class's `companion { }` statics and companion object with the class. When
//! that happens relative to the class's supertypes and its constructor arguments is the JVM's
//! order by the language rule, which kotlinc-native and kotlinc-wasm do not follow yet
//! (`Quirk::NativeClassInitializesAlone`, `Quirk::WasmClassInitializesInItsConstructor`); krusty
//! reproduces each platform's kotlinc by default:
//!
//! * The JVM initializes a class before evaluating the arguments of `new`, a superclass and its
//!   companion object before the subclass, and each superinterface with statics and a
//!   non-abstract member (JLS 12.4.2).
//! * Kotlin/Wasm initializes a class on entry to its constructor, after the arguments. A supertype
//!   with statics initializes before the class, with its companion object; a supertype with only a
//!   companion object initializes when its own constructor runs.
//! * Kotlin/Native 2.4 initializes each class alone, on entry to its constructor. Kotlin/Native
//!   2.5 with `CompanionBlocks` initializes the hierarchy in JVM order after evaluating the
//!   constructor arguments.
//!
//! `program.kt` records the trace of every first use, and each platform's test appends the trace
//! its own kotlinc produces. Shared programs that pin the JVM order name the behavior keys they
//! fix. `tests/kotlinc_defects_e2e.rs` also checks both compatibility settings.

/// The trace kotlinc 2.4.21 produces on the JVM.
pub const JVM: &str = "construct a subclass=BD; \
    construct the subclass of a class with a companion object=WH; \
    read the subclass of a class with a companion object=wh; \
    read the subclass of a class with statics and a companion object=SPTU; then construct it=; \
    read a class whose grandparent has statics=13; then construct it=; \
    construct with an argument=G2; construct a subclass, both with companion objects=EY; \
    construct with an argument and a companion object=K4; \
    construct a class with superinterfaces=IC; \
    read the abstract superinterface=Q";

pub fn wasm_trace() -> &'static str {
    use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

    ReleaseRecords::new(&[
        (KotlinVersion::V2_4_21, WASM_2_4),
        (KotlinVersion::V2_5_0, WASM_2_5),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has a Wasm initialization trace")
}

/// The trace kotlinc-wasm 2.5.0 produces, on wasm-js and wasm-wasi alike.
const WASM_2_5: &str = "construct a subclass=BD; \
    construct the subclass of a class with a companion object=WH; \
    read the subclass of a class with a companion object=wh; \
    read the subclass of a class with statics and a companion object=SPTU; \
    then construct it=; \
    read a class whose grandparent has statics=13; \
    then construct it=; \
    construct with an argument=2G; \
    construct a subclass, both with companion objects=EY; \
    construct with an argument and a companion object=4K; \
    construct a class with superinterfaces=IC; \
    read the abstract superinterface=Q";

/// The trace kotlinc-wasm 2.4.21 produces, on wasm-js and wasm-wasi alike.
const WASM_2_4: &str = "construct a subclass=BD; \
    construct the subclass of a class with a companion object=HW; \
    read the subclass of a class with a companion object=h; \
    read the subclass of a class with statics and a companion object=SPTU; then construct it=; \
    read a class whose grandparent has statics=13; then construct it=; \
    construct with an argument=2G; construct a subclass, both with companion objects=EY; \
    construct with an argument and a companion object=4K; \
    construct a class with superinterfaces=IC; \
    read the abstract superinterface=Q";

/// The trace kotlinc-native 2.4.21 produces.
const NATIVE_2_4: &str = "construct a subclass=DB; \
    construct the subclass of a class with a companion object=HW; \
    read the subclass of a class with a companion object=h; \
    read the subclass of a class with statics and a companion object=TU; then construct it=SP; \
    read a class whose grandparent has statics=3; then construct it=1; \
    construct with an argument=2G; construct a subclass, both with companion objects=YE; \
    construct with an argument and a companion object=4K; \
    construct a class with superinterfaces=C; \
    read the abstract superinterface=Q";

/// The trace kotlinc-native 2.5.0 produces with the fixture's companion blocks enabled.
const NATIVE_2_5: &str = "construct a subclass=BD; \
    construct the subclass of a class with a companion object=WH; \
    read the subclass of a class with a companion object=wh; \
    read the subclass of a class with statics and a companion object=SPTU; \
    then construct it=; \
    read a class whose grandparent has statics=13; \
    then construct it=; \
    construct with an argument=2G; \
    construct a subclass, both with companion objects=EY; \
    construct with an argument and a companion object=4K; \
    construct a class with superinterfaces=IC; \
    read the abstract superinterface=Q";

pub fn native_trace() -> &'static str {
    use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

    ReleaseRecords::new(&[
        (KotlinVersion::V2_4_21, NATIVE_2_4),
        (KotlinVersion::V2_5_0, NATIVE_2_5),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has a Native initialization trace")
}

/// The program, answering `OK` when its trace is `expected`.
pub fn program(expected: &str) -> String {
    format!(
        "{}\n// FILE: Expected.kt\nconst val EXPECTED = \"{expected}\"\n",
        include_str!("class_initialization_order/program.kt").trim_end()
    )
}
