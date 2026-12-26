use std::sync::Arc;

use super::*;
use crate::klib_libraries::{EmittedBody, KlibLibraries, KlibLibraryInput};
use crate::libraries::{ExternalCallableRealization, KlibDeclarationSignature};
use crate::symbol_source::SymbolNamespace;
use crate::types::type_name;

#[test]
fn a_serialized_caller_authenticates_the_external_getter_and_method_it_names() {
    let libraries = host_fixture();
    let send = host_send(&libraries);
    let send = send.klib_body_callable().unwrap();
    let bodies = libraries.declaration_bodies();
    let emitted = crate::klib_lowering::emitted_body(bodies, send.identity()).unwrap();
    let callees = &emitted.callables;
    assert_eq!(callees.len(), 2);
    let mut getter = None;
    let mut method = None;
    for identity in callees {
        assert_eq!(identity.module, "host");
        let (_, realization) = libraries.external_callable_by_dependency(identity).unwrap();
        let declaration = authenticate(
            &libraries,
            bodies,
            realization.klib_body_callable().unwrap(),
        )
        .unwrap()
        .expect("an exact external JavaScript declaration");
        match &identity.declaration {
            KlibDeclarationSignature::Accessor(signature) => {
                assert!(signature.property().matches_exact(
                    &["fixture", "host"],
                    &["browserBeacon"],
                    0x07357a468bec8974,
                    0,
                ));
                assert_eq!(signature.member_id(), 0x61759f339cb7bcb3);
                assert_eq!(signature.mask(), 0);
                assert!(getter.replace(declaration.operation).is_none());
            }
            KlibDeclarationSignature::Public(signature) => {
                assert!(signature.matches_exact(
                    &["fixture", "host"],
                    &["BrowserBeacon", "record"],
                    0x670122429bdd0261,
                    0,
                ));
                assert!(method.replace(declaration.operation).is_none());
            }
            other => panic!("unexpected serialized callee {other:?}"),
        }
    }
    assert_eq!(
        getter,
        Some(IrJsExternal {
            package: vec!["fixture".to_owned(), "host".to_owned()],
            operation: IrJsExternalOperation::GlobalGet {
                name: "browserBeacon".into()
            },
            parameters: vec![],
            result: IrJsExternalType::Reference { nullable: false },
            callbacks: vec![],
        })
    );
    assert_eq!(
        method,
        Some(IrJsExternal {
            package: vec!["fixture".to_owned(), "host".to_owned()],
            operation: IrJsExternalOperation::Method {
                name: "record".into()
            },
            parameters: vec![
                IrJsExternalType::Reference { nullable: false },
                IrJsExternalType::Kotlin(Ty::String),
            ],
            result: IrJsExternalType::Kotlin(Ty::Int),
            callbacks: vec![],
        })
    );
    assert!(authenticate(&libraries, bodies, send).unwrap().is_none());
}

/// The archive `directory`'s fixture sources compile to under the newest supported Kotlin/Wasm
/// compiler, built once and kept in the fixture cache. `files` are the sources in compile order.
fn built_host(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let release = krusty_test_support::fixture_klib::whole_program_release();
    let stdlib = crate::toolchain::kotlin_stdlib_klib_for_release(
        crate::compilation_target::CompilationTarget::WasmJs,
        crate::kotlin_version::KotlinVersion::parse(&release).expect("a Kotlin release"),
    )
    .expect("the Kotlin/Wasm JS standard library of the producing release");
    krusty_test_support::fixture_klib::cached_wasm_js_library_file(&release, &stdlib, name, files)
        .unwrap_or_else(|error| panic!("build the {name} fixture: {error}"))
}

fn external_host_path() -> std::path::PathBuf {
    built_host(
        "host",
        &[
            (
                "Producer.kt",
                include_str!("../../../tests/fixtures/klib_wasm_js_external/Producer.kt"),
            ),
            (
                "Pulse.kt",
                include_str!("../../../tests/fixtures/klib_wasm_js_external/Pulse.kt"),
            ),
        ],
    )
}

fn external_function_host_path() -> std::path::PathBuf {
    built_host(
        "host",
        &[(
            "Producer.kt",
            include_str!("../../../tests/fixtures/klib_wasm_js_external_function/Producer.kt"),
        )],
    )
}

fn external_class_host_path() -> std::path::PathBuf {
    built_host(
        "host",
        &[(
            "Producer.kt",
            include_str!("../../../tests/fixtures/klib_wasm_js_external_class/Producer.kt"),
        )],
    )
}

fn host_fixture() -> KlibLibraries {
    let path = external_host_path();
    KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap()
}

fn host_send(libraries: &KlibLibraries) -> ExternalCallableRealization {
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture/host")), "send");
    let [send] = symbols.callables.functions() else {
        panic!("one checked caller");
    };
    libraries
        .external_callable(send.callable.external_identity.unwrap())
        .unwrap()
}

#[test]
fn an_external_class_supplies_only_its_bodyless_methods_external_status() {
    use crate::metadata::function_flags;

    let libraries = host_fixture();
    let bodies = libraries.declaration_bodies();
    let send = host_send(&libraries);
    let send = send.klib_body_callable().unwrap();
    let emitted = crate::klib_lowering::emitted_body(bodies, send.identity()).unwrap();
    let identity = emitted
        .callables
        .iter()
        .find(|identity| {
            matches!(&identity.declaration, KlibDeclarationSignature::Public(signature)
            if identity.module == "host" && signature.matches_exact(
                &["fixture", "host"], &["BrowserBeacon", "record"], 0x670122429bdd0261, 0,
            ))
        })
        .expect("the fixture caller references the exact external method");
    let (_, realization) = libraries.external_callable_by_dependency(identity).unwrap();
    let selected = realization.klib_body_callable().unwrap();
    let member = super::super::class_headers::authenticate(selected, bodies).unwrap();
    let mismatch = KlibBodyDeclineReason::SignatureMismatch(
        "the serialized function modifiers disagree with its selected declaration".to_owned(),
    );

    assert!(!selected.declaration_modifiers().unwrap().is_external);
    assert_ne!(member.function.base.flags & function_flags::IS_EXTERNAL, 0);
    assert_eq!(
        super::super::function_lowering::raw_function_header_with_class(
            Some(selected),
            HeaderPurpose::External,
            member.arena,
            member.function,
            member.types.clone(),
        )
        .err(),
        Some(mismatch.clone()),
    );
    external_class_method_header(selected, &member).expect("the authenticated owner is external");

    let mut legacy = (*member.function).clone();
    legacy.base.flags &= !function_flags::IS_EXTERNAL;
    external_class_method_header(
        selected,
        &super::super::class_headers::ClassMemberHeader {
            function: &legacy,
            types: member.types.clone(),
            formals: member.formals.clone(),
            ..member
        },
    )
    .expect("older producers leave the external bit on the owner alone");

    let mut malformed = (*member.function).clone();
    malformed.base.flags ^= function_flags::IS_INLINE;
    assert_eq!(
        external_class_method_header(
            selected,
            &super::super::class_headers::ClassMemberHeader {
                function: &malformed,
                ..member
            }
        )
        .err(),
        Some(mismatch),
    );
}

#[test]
fn a_serialized_caller_authenticates_each_global_function_it_calls() {
    let path = external_function_host_path();
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let mut operations = Vec::new();
    for caller in [
        "sum",
        "greeting",
        "flipped",
        "recorded",
        "narrow",
        "counted",
        "ran",
        "mapped",
        "described",
        "absent",
        "chars",
        "longs",
        "unsigned",
        "wide",
    ] {
        let symbols =
            libraries.symbols(SymbolNamespace::Package(type_name("fixture/host")), caller);
        let [symbol] = symbols.callables.functions() else {
            panic!("one checked caller `{caller}`");
        };
        let realization = libraries
            .external_callable(symbol.callable.external_identity.unwrap())
            .unwrap();
        let emitted = crate::klib_lowering::emitted_body(
            bodies,
            realization.klib_body_callable().unwrap().identity(),
        )
        .unwrap();
        for identity in &emitted.callables {
            let (_, realization) = libraries.external_callable_by_dependency(identity).unwrap();
            if let Some(declaration) = authenticate(
                &libraries,
                bodies,
                realization.klib_body_callable().unwrap(),
            )
            .unwrap()
            {
                operations.push((declaration.operation, declaration.name));
            }
        }
    }
    let function = |name: &str, parameters: Vec<IrJsExternalType>, result: IrJsExternalType| {
        (
            IrJsExternal {
                package: vec!["fixture".to_owned(), "host".to_owned()],
                operation: IrJsExternalOperation::GlobalCall { name: name.into() },
                parameters,
                result,
                callbacks: vec![],
            },
            name.to_string(),
        )
    };
    let callback = |parameters: Vec<IrJsExternalType>, result: IrJsExternalType| {
        IrJsExternalCallback { parameters, result }
    };
    let int = IrJsExternalType::Kotlin(Ty::Int);
    let string = IrJsExternalType::Kotlin(Ty::String);
    let reference = IrJsExternalType::Reference { nullable: false };
    let mut expected = vec![
        function("hostSum", vec![int, int], int),
        function("hostGreet", vec![string], string),
        function(
            "hostRenamedFlip",
            vec![IrJsExternalType::Kotlin(Ty::Boolean)],
            IrJsExternalType::Kotlin(Ty::Boolean),
        ),
        function(
            "hostRecord",
            vec![string],
            IrJsExternalType::Kotlin(Ty::Unit),
        ),
        function("hostNarrow", vec![], IrJsExternalType::Kotlin(Ty::Byte)),
        (
            IrJsExternal {
                package: vec!["fixture".to_owned(), "host".to_owned()],
                operation: IrJsExternalOperation::Method {
                    name: "total".into(),
                },
                parameters: vec![reference],
                result: int,
                callbacks: vec![],
            },
            "total".to_string(),
        ),
        function("hostCounter", vec![int], reference),
        function(
            "hostRun",
            vec![IrJsExternalType::Function {
                nullable: false,
                callback: 0,
            }],
            IrJsExternalType::Kotlin(Ty::Unit),
        ),
        function(
            "hostMap",
            vec![
                int,
                IrJsExternalType::Function {
                    nullable: false,
                    callback: 0,
                },
            ],
            int,
        ),
        function(
            "hostDescribe",
            vec![
                IrJsExternalType::Kotlin(Ty::Boolean),
                string,
                IrJsExternalType::Function {
                    nullable: false,
                    callback: 0,
                },
            ],
            string,
        ),
        function(
            "hostMaybe",
            vec![IrJsExternalType::Function {
                nullable: true,
                callback: 0,
            }],
            IrJsExternalType::Kotlin(Ty::Unit),
        ),
        function(
            "hostChar",
            vec![IrJsExternalType::Kotlin(Ty::Char)],
            IrJsExternalType::Kotlin(Ty::Char),
        ),
        function(
            "hostLong",
            vec![IrJsExternalType::Kotlin(Ty::Long)],
            IrJsExternalType::Kotlin(Ty::Long),
        ),
        function(
            "hostUnsigned",
            vec![
                IrJsExternalType::Kotlin(Ty::UByte),
                IrJsExternalType::Kotlin(Ty::UShort),
                IrJsExternalType::Kotlin(Ty::UInt),
                IrJsExternalType::Kotlin(Ty::ULong),
            ],
            IrJsExternalType::Kotlin(Ty::UInt),
        ),
        function(
            "hostWide",
            vec![IrJsExternalType::Function {
                nullable: false,
                callback: 0,
            }],
            IrJsExternalType::Kotlin(Ty::ULong),
        ),
    ];
    let unit = IrJsExternalType::Kotlin(Ty::Unit);
    let mut set_callbacks = |name: &str, callbacks: Vec<IrJsExternalCallback>| {
        let (external, _) = expected
            .iter_mut()
            .find(|(_, declared)| declared == name)
            .expect("an expected function");
        external.callbacks = callbacks;
    };
    set_callbacks("hostRun", vec![callback(vec![], unit)]);
    set_callbacks("hostMap", vec![callback(vec![int], int)]);
    set_callbacks(
        "hostDescribe",
        vec![callback(
            vec![IrJsExternalType::Kotlin(Ty::Boolean), string],
            string,
        )],
    );
    set_callbacks("hostMaybe", vec![callback(vec![], unit)]);
    set_callbacks(
        "hostWide",
        vec![callback(
            vec![
                IrJsExternalType::Kotlin(Ty::Char),
                IrJsExternalType::Kotlin(Ty::Long),
                IrJsExternalType::Kotlin(Ty::UInt),
                IrJsExternalType::Kotlin(Ty::ULong),
            ],
            IrJsExternalType::Kotlin(Ty::Long),
        )],
    );
    // `recorded` calls `hostRecord` twice.
    operations.dedup();
    // The renamed declaration keeps its Kotlin name.
    expected[2].1 = "renamedFlip".to_string();
    assert_eq!(operations, expected);
}

#[test]
fn a_serialized_caller_authenticates_each_file_private_external_it_calls() {
    let path = external_function_host_path();
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let mut declarations = Vec::new();
    for caller in ["privateSum", "privateTick"] {
        let symbols =
            libraries.symbols(SymbolNamespace::Package(type_name("fixture/host")), caller);
        let [symbol] = symbols.callables.functions() else {
            panic!("one checked caller `{caller}`");
        };
        let realization = libraries
            .external_callable(symbol.callable.external_identity.unwrap())
            .unwrap();
        let emitted = crate::klib_lowering::emitted_body(
            bodies,
            realization.klib_body_callable().unwrap().identity(),
        )
        .unwrap();
        for identity in &emitted.callables {
            assert!(matches!(
                identity.declaration,
                KlibDeclarationSignature::FileLocal { .. }
            ));
            assert!(libraries
                .external_callable_by_dependency(identity)
                .is_none());
            let declaration = authenticate_file_private_global(&libraries, bodies, identity)
                .unwrap()
                .expect("an exact file-private external declaration");
            declarations.push((declaration.operation, declaration.name));
        }
    }
    let int = IrJsExternalType::Kotlin(Ty::Int);
    assert_eq!(
        declarations,
        vec![
            (
                IrJsExternal {
                    package: vec!["fixture".to_owned(), "host".to_owned()],
                    operation: IrJsExternalOperation::GlobalCall {
                        name: "hostPrivateAdd".into()
                    },
                    parameters: vec![int, int],
                    result: int,
                    callbacks: vec![],
                },
                "hostPrivateAdd".to_string(),
            ),
            (
                IrJsExternal {
                    package: vec!["fixture".to_owned(), "host".to_owned()],
                    operation: IrJsExternalOperation::GlobalCall {
                        name: "hostPrivateTick".into()
                    },
                    parameters: vec![
                        IrJsExternalType::Function {
                            nullable: false,
                            callback: 0
                        },
                        int
                    ],
                    result: IrJsExternalType::Kotlin(Ty::Unit),
                    callbacks: vec![IrJsExternalCallback {
                        parameters: vec![],
                        result: IrJsExternalType::Kotlin(Ty::Unit),
                    }],
                },
                "hostPrivateTick".to_string(),
            ),
        ]
    );
}

#[test]
fn a_serialized_caller_authenticates_nullable_scalar_operands_and_results() {
    let path = external_function_host_path();
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let mut declarations = Vec::new();
    for caller in ["nullableScalars", "nullableCallback"] {
        let symbols =
            libraries.symbols(SymbolNamespace::Package(type_name("fixture/host")), caller);
        let [symbol] = symbols.callables.functions() else {
            panic!("one checked caller `{caller}`");
        };
        let realization = libraries
            .external_callable(symbol.callable.external_identity.unwrap())
            .unwrap();
        let emitted = crate::klib_lowering::emitted_body(
            bodies,
            realization.klib_body_callable().unwrap().identity(),
        )
        .unwrap();
        for identity in &emitted.callables {
            let (_, realization) = libraries.external_callable_by_dependency(identity).unwrap();
            if let Some(declaration) = authenticate(
                &libraries,
                bodies,
                realization.klib_body_callable().unwrap(),
            )
            .unwrap()
            {
                declarations.push((declaration.name, declaration.operation));
            }
        }
    }
    let nullable = |ty: Ty| IrJsExternalType::Kotlin(Ty::nullable(ty));
    let function = |name: &str, parameters: Vec<IrJsExternalType>, result: IrJsExternalType| {
        (
            name.to_string(),
            IrJsExternal {
                package: vec!["fixture".to_owned(), "host".to_owned()],
                operation: IrJsExternalOperation::GlobalCall { name: name.into() },
                parameters,
                result,
                callbacks: vec![],
            },
        )
    };
    let mut expected = vec![
        function("hostMaybeInt", vec![nullable(Ty::Int)], nullable(Ty::Int)),
        function(
            "hostMaybeBoolean",
            vec![nullable(Ty::Boolean)],
            nullable(Ty::Boolean),
        ),
        function(
            "hostMaybeLong",
            vec![nullable(Ty::Long)],
            nullable(Ty::Long),
        ),
        function(
            "hostMaybeChar",
            vec![nullable(Ty::Char)],
            nullable(Ty::Char),
        ),
        function(
            "hostMaybeUnsigned",
            vec![nullable(Ty::UInt)],
            nullable(Ty::UInt),
        ),
        function(
            "hostNullableCallback",
            vec![IrJsExternalType::Function {
                nullable: false,
                callback: 0,
            }],
            IrJsExternalType::Kotlin(Ty::Int),
        ),
    ];
    expected
        .iter_mut()
        .find(|(name, _)| name == "hostNullableCallback")
        .expect("the nullable callback")
        .1
        .callbacks = vec![IrJsExternalCallback {
        parameters: vec![nullable(Ty::Int), nullable(Ty::Boolean)],
        result: nullable(Ty::Long),
    }];
    // The closure lists a caller's callees in its own order; compare by declaration name.
    // and once however often the callers call it.
    declarations.sort_by(|left, right| left.0.cmp(&right.0));
    declarations.dedup();
    expected.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(declarations, expected);
}

#[test]
fn a_serialized_callback_authenticates_its_reference_components() {
    let path = external_function_host_path();
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let emitted = fixture_body(&libraries, "referenceCallback");
    let mut declarations = Vec::new();
    for identity in &emitted.callables {
        let (_, realization) = libraries.external_callable_by_dependency(identity).unwrap();
        if let Some(declaration) = authenticate(
            &libraries,
            bodies,
            realization.klib_body_callable().unwrap(),
        )
        .unwrap()
        {
            declarations.push((declaration.name, declaration.operation));
        }
    }
    assert_eq!(
        declarations,
        vec![(
            "hostReferences".to_string(),
            IrJsExternal {
                package: vec!["fixture".to_owned(), "host".to_owned()],
                operation: IrJsExternalOperation::GlobalCall {
                    name: "hostReferences".into()
                },
                parameters: vec![IrJsExternalType::Function {
                    nullable: false,
                    callback: 0
                }],
                result: IrJsExternalType::Kotlin(Ty::Int),
                callbacks: vec![IrJsExternalCallback {
                    parameters: vec![
                        IrJsExternalType::Reference { nullable: false },
                        IrJsExternalType::Reference { nullable: true },
                    ],
                    result: IrJsExternalType::Reference { nullable: true },
                }],
            },
        )]
    );
}

#[test]
fn a_serialized_callback_authenticates_its_function_components() {
    let path = external_function_host_path();
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let emitted = fixture_body(&libraries, "composed");
    let mut declarations = Vec::new();
    for identity in &emitted.callables {
        let (_, realization) = libraries.external_callable_by_dependency(identity).unwrap();
        if let Some(declaration) = authenticate(
            &libraries,
            bodies,
            realization.klib_body_callable().unwrap(),
        )
        .unwrap()
        {
            declarations.push((declaration.name, declaration.operation));
        }
    }
    let int = IrJsExternalType::Kotlin(Ty::Int);
    let function = |callback| IrJsExternalType::Function {
        nullable: false,
        callback,
    };
    assert_eq!(
        declarations,
        vec![(
            "hostCompose".to_string(),
            IrJsExternal {
                package: vec!["fixture".to_owned(), "host".to_owned()],
                operation: IrJsExternalOperation::GlobalCall {
                    name: "hostCompose".into()
                },
                parameters: vec![function(1)],
                result: int,
                // The inner `(Int) -> Int` is numbered before the function type that has it as
                // its parameter and its result.
                callbacks: vec![
                    IrJsExternalCallback {
                        parameters: vec![int],
                        result: int,
                    },
                    IrJsExternalCallback {
                        parameters: vec![function(0)],
                        result: function(0),
                    },
                ],
            },
        )]
    );
}

#[test]
fn an_external_returning_a_function_authenticates_its_function_result() {
    let path = external_function_host_path();
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let emitted = fixture_body(&libraries, "functionResult");
    let mut declarations = Vec::new();
    for identity in &emitted.callables {
        let (_, realization) = libraries.external_callable_by_dependency(identity).unwrap();
        if let Some(declaration) = authenticate(
            &libraries,
            bodies,
            realization.klib_body_callable().unwrap(),
        )
        .unwrap()
        {
            declarations.push((declaration.name, declaration.operation));
        }
    }
    assert_eq!(
        declarations,
        vec![(
            "hostFunctionResult".to_string(),
            IrJsExternal {
                operation: IrJsExternalOperation::GlobalCall {
                    name: "hostFunctionResult".into()
                },
                package: vec!["fixture".to_owned(), "host".to_owned()],
                parameters: vec![],
                result: IrJsExternalType::Function {
                    nullable: false,
                    callback: 0
                },
                callbacks: vec![IrJsExternalCallback {
                    parameters: vec![],
                    result: IrJsExternalType::Kotlin(Ty::Int),
                }],
            },
        )]
    );
}

#[test]
fn the_private_external_callback_joins_to_the_exact_producer_slot() {
    let libraries = host_fixture();
    let bodies = libraries.declaration_bodies();
    let emitted = fixture_body(&libraries, "sendPulse");
    let identity = crate::libraries::KlibDependencyCallable {
        module: "host".to_owned(),
        declaration: KlibDeclarationSignature::FileLocal { file: 1, slot: 2 },
    };
    assert!(emitted.callables.contains(&identity));
    assert!(libraries
        .external_callable_by_dependency(&identity)
        .is_none());
    let declaration = authenticate_file_private_global(&libraries, bodies, &identity)
        .unwrap()
        .expect("an exact file-private JavaScript declaration");
    assert_eq!(
        declaration.operation,
        IrJsExternal {
            package: vec!["fixture".to_owned(), "host".to_owned()],
            operation: IrJsExternalOperation::GlobalCall {
                name: "registerPulse".into(),
            },
            parameters: vec![
                IrJsExternalType::Function {
                    nullable: false,
                    callback: 0
                },
                IrJsExternalType::Kotlin(Ty::Int),
            ],
            result: IrJsExternalType::Kotlin(Ty::Int),
            callbacks: vec![IrJsExternalCallback {
                parameters: vec![],
                result: IrJsExternalType::Kotlin(Ty::Unit),
            }],
        }
    );

    let wrong_module = crate::libraries::KlibDependencyCallable {
        module: "other".to_owned(),
        ..identity
    };
    assert!(
        authenticate_file_private_global(&libraries, bodies, &wrong_module)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_callback_taking_a_kotlin_argument_authenticates_as_a_function_operand() {
    let libraries = host_fixture();
    let emitted = fixture_body(&libraries, "sendPulseWithArgument");
    let [identity] = emitted.callables.as_slice() else {
        panic!("one serialized external call");
    };
    let declaration =
        authenticate_file_private_global(&libraries, libraries.declaration_bodies(), identity)
            .unwrap()
            .expect("an exact file-private JavaScript declaration");
    assert_eq!(
        declaration.operation.parameters,
        vec![IrJsExternalType::Function {
            nullable: false,
            callback: 0
        }],
    );
}

fn fixture_body(libraries: &KlibLibraries, name: &str) -> Arc<EmittedBody> {
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture/host")), name);
    let [caller] = symbols.callables.functions() else {
        panic!("one checked caller");
    };
    let caller = libraries
        .external_callable(caller.callable.external_identity.unwrap())
        .unwrap();
    let caller = caller.klib_body_callable().unwrap();
    crate::klib_lowering::emitted_body(libraries.declaration_bodies(), caller.identity()).unwrap()
}

fn external_class_fixture() -> KlibLibraries {
    let path = external_class_host_path();
    // `JsAny` is the Wasm stdlib's external class, so the fixture's `JsAny?` result resolves.
    let stdlib =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::WasmJs)
            .expect("the exact Wasm/JS stdlib must be provisioned");
    KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(stdlib, crate::klib_libraries::KlibStdlibSemantics::Wasm),
        KlibLibraryInput::dependency(path),
    ])
    .unwrap()
}

fn class_member_identities(
    libraries: &KlibLibraries,
) -> Vec<(String, crate::libraries::KlibDependencyCallable)> {
    use crate::metadata::klib_ir::tree::KlibIrMember;
    let (arena, class) = libraries
        .declaration_bodies()
        .module_local_class_where("host", |_| true)
        .expect("the fixture's one class private to its file");
    assert_eq!(class.name, "Counter");
    class
        .members
        .iter()
        .filter_map(|member| match member {
            KlibIrMember::Function(id) => Some(arena.function(*id)),
            _ => None,
        })
        .filter_map(|function| match function.base.symbol.signature {
            KlibIrSignature::FileLocal { file, slot } => Some((
                if function.constructor {
                    "<init>".to_owned()
                } else {
                    function.name.clone()
                },
                crate::libraries::KlibDependencyCallable {
                    module: "host".to_owned(),
                    declaration: KlibDeclarationSignature::FileLocal { file, slot },
                },
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn the_constructor_and_methods_of_a_file_private_external_class_authenticate_as_host_operations() {
    let libraries = external_class_fixture();
    let bodies = libraries.declaration_bodies();
    let members = class_member_identities(&libraries);
    let mut declarations = Vec::new();
    for (name, identity) in &members {
        let declaration = authenticate_file_private_class_member(&libraries, bodies, identity)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"))
            .expect("an exact file-private external class member");
        declarations.push((name.clone(), declaration.operation));
    }
    declarations.sort_by(|left, right| left.0.cmp(&right.0));
    let int = IrJsExternalType::Kotlin(Ty::Int);
    let instance = IrJsExternalType::Reference { nullable: false };
    assert_eq!(
        declarations,
        vec![
            (
                "<init>".to_string(),
                IrJsExternal {
                    package: vec!["fixture".to_owned(), "host".to_owned()],
                    operation: IrJsExternalOperation::Construct {
                        name: "Counter".into()
                    },
                    parameters: vec![int],
                    result: instance,
                    callbacks: vec![],
                },
            ),
            (
                "add".to_string(),
                IrJsExternal {
                    package: vec!["fixture".to_owned(), "host".to_owned()],
                    operation: IrJsExternalOperation::Method { name: "add".into() },
                    parameters: vec![instance, int],
                    result: int,
                    callbacks: vec![],
                },
            ),
            (
                "peek".to_string(),
                IrJsExternal {
                    package: vec!["fixture".to_owned(), "host".to_owned()],
                    operation: IrJsExternalOperation::Method {
                        name: "peek".into()
                    },
                    parameters: vec![instance],
                    result: IrJsExternalType::Reference { nullable: true },
                    callbacks: vec![],
                },
            ),
        ]
    );
    let (_, identity) = &members[0];
    let wrong_module = crate::libraries::KlibDependencyCallable {
        module: "other".to_owned(),
        ..identity.clone()
    };
    assert!(
        authenticate_file_private_class_member(&libraries, bodies, &wrong_module)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_constructor_initializer_reaches_the_file_private_external_class_it_constructs() {
    let libraries = external_class_fixture();
    let bodies = libraries.declaration_bodies();
    let members = class_member_identities(&libraries);
    let hold = fixture_body(&libraries, "hold");
    let reached = hold
        .callables
        .iter()
        .flat_map(|callee| {
            bodies
                .constructor_initializer_callables(callee, crate::klib_lowering::EMITTED_CALL_FORMS)
        })
        .collect::<Vec<_>>();
    let constructor = members
        .iter()
        .find(|(name, _)| name == "<init>")
        .map(|(_, identity)| identity)
        .expect("the external class's constructor");
    assert_eq!(
        reached
            .iter()
            .filter(|callee| *callee == constructor)
            .count(),
        2,
        "both property initializers of Holder construct the external class: {reached:?}"
    );
}

#[test]
fn a_class_initialization_reaches_the_file_private_external_class_it_constructs() {
    let libraries = external_class_fixture();
    let bodies = libraries.declaration_bodies();
    let members = class_member_identities(&libraries);
    let constructor = members
        .iter()
        .find(|(name, _)| name == "<init>")
        .map(|(_, identity)| identity.clone())
        .expect("the external class's constructor");
    let hold = fixture_body(&libraries, "hold");
    let holder = hold
        .callables
        .iter()
        .find(|callee| {
            bodies
                .constructor_initializer_callables(callee, crate::klib_lowering::EMITTED_CALL_FORMS)
                .contains(&constructor)
        })
        .expect("the constructor of the class whose initializers construct the external class");
    let KlibDeclarationSignature::Public(signature) = &holder.declaration else {
        panic!("a public constructor");
    };
    let (arena, class) = bodies
        .module_class_declaring(
            &holder.module,
            &crate::metadata::klib_ir::KlibIrSignature::Public(signature.clone()),
        )
        .expect("the class the constructor belongs to");
    let reached = bodies
        .emitted_roots_reach(
            &holder.module,
            arena,
            arena.class_initializer_roots(class),
            crate::klib_lowering::EMITTED_CALL_FORMS,
        )
        .callables;
    assert!(
        reached.contains(&constructor),
        "the initialization of Holder constructs the external class: {reached:?}"
    );
}
