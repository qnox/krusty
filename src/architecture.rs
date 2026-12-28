#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use syn::parse::Parser;

    #[test]
    fn frontend_facade_uses_only_frontend_dependencies() {
        assert_allowed_crate_modules(
            "src/frontend.rs",
            &[
                "ast",
                // The target a request analyzes for: a closed value with no dependencies.
                "compilation_target",
                "diag",
                "diagnostic_wording",
                "features",
                "fir",
                "lexer",
                "libraries",
                "parser",
                // The native compiler plugins a compilation selected are an analysis input: signature
                // collection and body checking host them, so the facade takes the selection.
                "plugins",
                "resolve",
                // The definition a script compiles against shapes its parsed script class.
                "script_definitions",
                "source",
                // The resolved spellings of declared types (the alias each node names and its
                // type-use annotations), which the published declarations record.
                "spelling",
                "trace_compiler",
            ],
        );
    }

    #[test]
    fn parser_uses_only_syntax_layer_dependencies() {
        // `wide_stack` is cross-layer stack-growth infrastructure, not a semantic dependency: the
        // parser's expression recursion is depth-bounded like the checker's and lowering's, and
        // grows the same-thread stack per level so the bound survives any thread's stack size.
        assert_allowed_crate_modules(
            "src/parser.rs",
            &[
                "ast",
                "diag",
                "features",
                "kt_string",
                // A script's class takes its template and constructor parameters from its
                // definition, which is plain syntax: qualified names and parameter spellings.
                "script_definitions",
                "token",
                "types",
                "wide_stack",
            ],
        );
    }

    #[test]
    fn dump_printers_depend_only_on_their_data_contracts() {
        assert_allowed_crate_modules("src/ast_print.rs", &["ast", "diag"]);
        assert_allowed_crate_modules("src/ir_print.rs", &["ir"]);
    }

    #[test]
    fn dump_assembly_only_combines_existing_data_contracts() {
        assert_allowed_crate_modules(
            "src/dump.rs",
            &[
                "ast",
                "ast_print",
                "diag",
                "frontend",
                "ir",
                "ir_print",
                "name_tree",
            ],
        );
    }

    #[test]
    fn metadata_wire_decoders_are_target_neutral() {
        assert_allowed_crate_modules_in_tree("src/metadata/decode", &[]);
    }

    #[test]
    fn backend_contract_uses_only_frontend_handoff_dependencies() {
        // The streaming handoff owns one common-IR unit plus a classifier-only semantic view.
        // `CheckedIrFile` cannot expose parser arenas, source maps, resolver entry points, or the
        // frontend symbol table.
        // It also names the native plugins the frontend ran (a selection, not a plugin's state), so
        // the backend runs exactly those.
        // A backend names the target it emits for, so the handoff can refuse an analysis checked
        // under another target's rules.
        // The classifier view and the other contracts it re-exports are declared below this stage,
        // in `classifier_facts` and the common contract model.
        assert_allowed_crate_modules(
            "crates/krusty-compiler/src/backend.rs",
            &[
                "classifier_facts",
                "compilation_target",
                "diag",
                "fir",
                "ir",
                "libraries",
                "plugins",
            ],
        );
        assert_allowed_crate_modules_in_tree(
            "crates/krusty-compiler/src/backend",
            &[
                "classifier_facts",
                // A dependency declaration's contract is the common contract model.
                "contracts",
                "diag",
                "fir",
                "frontend",
                "ir",
                "libraries",
                "symbol_source",
                "types",
                // The provider-neutral value-class traversal the KLIB backends' policy runs over.
                "value_classes",
            ],
        );
        // The class tables every backend lays its objects out from read only the checked IR: no
        // provider, no frontend state, and nothing about any one target's representation, which
        // each backend answers through `Representation`.
        assert_allowed_crate_modules_in_tree(
            "crates/krusty-compiler/src/backend/class_tables",
            &["fir", "ir", "types"],
        );
        assert_allowed_crate_modules(
            "crates/krusty-compiler/src/backend/class_tables.rs",
            &["fir", "ir", "types"],
        );
    }

    #[test]
    fn compiler_driver_uses_only_frontend_and_backend_contracts() {
        assert_allowed_crate_modules(
            "crates/krusty-compiler/src/compiler.rs",
            &[
                "ast",
                "backend",
                "compilation_target",
                "diag",
                "fir",
                "fir_lower",
                "frontend",
                "ir",
                "resolve",
                "trace_compiler",
                "types",
                // The driver alone decides which of a module's files run at once.
                "worker_pool",
            ],
        );
    }

    #[test]
    fn lsp_compiler_analysis_uses_only_frontend_dependencies() {
        // `plugins` is in budget for the analysis entry point alone: an editor reads no plugin
        // switches, so it selects every native extension from the registry explicitly.
        assert_allowed_external_crate_modules_in_tree(
            "crates/krusty-lsp/src/compiler_analysis",
            &[
                "ast",
                "diag",
                "frontend",
                "java_source",
                "libraries",
                "source",
                "symbol_source",
                "types",
            ],
        );
        assert_allowed_external_crate_modules_in_file(
            Path::new("crates/krusty-lsp/src/compiler_analysis.rs"),
            &[
                "ast",
                "diag",
                "features",
                "fir",
                "frontend",
                "libraries",
                "plugins",
                "source",
                "symbol_source",
                "types",
            ],
        );
    }

    #[test]
    fn lsp_dependency_sources_use_only_materialization_dependencies() {
        assert_allowed_external_crate_modules_in_tree(
            "crates/krusty-lsp/src/dependency_sources",
            &["diag", "jvm", "libraries", "symbol_source", "types"],
        );
    }

    #[test]
    fn compiler_library_has_no_command_line_layer() {
        assert!(
            !Path::new("src/cli.rs").exists(),
            "batch command-line parsing belongs to the krusty-cli package"
        );
        let library = fs::read_to_string("src/lib.rs").expect("read compiler library root");
        assert!(
            !library.lines().any(|line| line.trim() == "pub mod cli;"),
            "the compiler library must not export batch CLI policy"
        );
    }

    #[test]
    fn compiler_cli_uses_only_public_compiler_layers() {
        // `plugins` is the compiler-plugin surface, in budget as `features` is: the CLI reads
        // kotlinc's `-Xplugin`/`-P` switches and resolves them against the extension registry.
        // `language_version` and `language_settings` are the public language and API version
        // surface, the same kind of boundary as `kotlin_version`. `native` is in budget as `jvm`
        // is: `krusty cinterop` builds a Native interop library through `native::cinterop`.
        // `worker_pool` is the process's one pool of threads. A krusty process that serves
        // requests runs them on it, so that requests and the batches inside each compilation
        // share the same fixed threads.
        // `plugin_ir_apply` owns module-IR plugin session emission driven out-of-process by
        // `krusty-cli` through `krusty-plugin-host`.
        assert_allowed_external_crate_modules_in_tree(
            "crates/krusty-cli/src",
            &[
                "compiler",
                "diag",
                "features",
                "frontend",
                "jvm",
                "kotlin_version",
                "language_settings",
                "language_version",
                "native",
                "plugin_ir_apply",
                "plugins",
                "source",
                "worker_pool",
            ],
        );
    }

    #[test]
    fn lsp_server_crate_uses_only_public_compiler_layers() {
        for path in rust_files_under("crates/krusty-lsp/src") {
            if path.ends_with("compiler_analysis.rs")
                || path
                    .components()
                    .any(|component| component.as_os_str() == "compiler_analysis")
                || path
                    .components()
                    .any(|component| component.as_os_str() == "dependency_sources")
            {
                continue;
            }
            let mut allowed = vec!["analysis", "diag", "jvm", "source", "types"];
            // `features` and the language settings built on it are the compiler's language-toggle
            // surface. They are in budget exactly where a module turns a PROJECT's own
            // configuration into compiler settings: option parsing, the project sync that reads
            // them off the model, the analysis worker that applies them, and the parity scanner,
            // which is a batch worker applying each module's own toggles.
            if path.ends_with("options.rs")
                || path.ends_with("project/sync.rs")
                || path.ends_with("worker.rs")
                || path.ends_with("parity.rs")
                || path.ends_with("jvm_analysis.rs")
            {
                allowed.extend(["features", "language_settings", "language_version"]);
            }
            // The worker validates the levels the supervisor sends against the kotlinc release it
            // targets, the same check the command line makes.
            if path.ends_with("worker.rs") {
                allowed.push("kotlin_version");
            }
            // Standalone analysis has no project model to supply a configured target. Keep JDK
            // discovery in one explicit JVM adapter; compiler_analysis itself remains target-free.
            // It is also where that analysis names the JVM as its compilation target.
            if path.ends_with("jvm_analysis.rs") {
                allowed.push("toolchain");
                allowed.push("frontend");
            }
            // The worker renders the dev-mode dump. Only the presentation layer is in budget: the
            // lowering its IR section needs lives behind `dump`, so the worker never reaches into
            // the compiler's own passes, and the supervisor process still sees nothing but the path
            // the dump was written to.
            if path.ends_with("worker.rs") {
                allowed.push("dump");
            }
            // The analysis worker and the parity scanner analyze a JVM project, and name that
            // target in their requests.
            if path.ends_with("worker.rs") || path.ends_with("parity.rs") {
                allowed.push("frontend");
            }
            assert_allowed_external_crate_modules_in_file(&path, &allowed);
        }
    }

    #[test]
    fn production_lsp_isolates_compiler_analysis_in_a_bounded_worker() {
        let main =
            fs::read_to_string("crates/krusty-lsp/src/main.rs").expect("read LSP executable");
        assert!(main.contains("AnalysisWorker::spawn"));
        assert!(
            !main.contains("compiler_analysis::"),
            "the long-lived LSP supervisor must not run compiler analysis directly"
        );
        let worker =
            fs::read_to_string("crates/krusty-lsp/src/worker.rs").expect("read LSP worker");
        assert!(worker.contains("DEFAULT_ANALYSES_PER_WORKER"));
        assert!(worker.contains("self.analyses >= self.max_analyses"));
        // Every response read is bounded; `worker/deadline.rs` owns the bounds.
        assert!(worker.contains("self.read_response(deadline::analysis("));
        assert!(!worker.contains("fn read_response(&mut self) "));
        let deadline = fs::read_to_string("crates/krusty-lsp/src/worker/deadline.rs")
            .expect("read LSP worker deadlines");
        assert!(deadline.contains("pub(super) const INTERACTIVE: Duration"));
        assert!(deadline.contains("pub(super) const INDEX_CHUNK: Duration"));
        assert!(worker.contains("MAX_SOURCE_SET_BYTES"));
    }

    #[test]
    fn jvm_target_modules_use_only_jvm_side_dependencies() {
        let allowed = [
            "ast",
            "backend",
            // The reporter every declaration check reports through; the JVM registers the checks
            // that need its physical signatures with it and brings no facts of its own to core.
            "checker_registry",
            // The JVM backend names the target it emits for.
            "compilation_target",
            "contracts",
            "diag",
            "fir",
            "frontend",
            "ir",
            "jvm",
            "klib",
            // Which reference kotlinc's class-file details to reproduce (`@Metadata.xi` bits,
            // annotation-implementation nullability) is a per-release fact, not a JVM concept.
            "kotlin_version",
            "kt_string",
            // A dependency provider filters declarations carrying `@SinceKotlin` against the
            // compilation's selected API version before publishing normalized candidates.
            "language_version",
            "libraries",
            // The role of a lifted callable (lambda, local function, or local delegated-property
            // accessor) is a source fact. JVM naming reads it; it carries no class-file spelling.
            "lifting_provenance",
            "lru",
            "metadata",
            "module_symbols",
            "name_tree",
            "names",
            "plugins",
            "runtime",
            "spelling",
            "symbol_source",
            "toolchain",
            "trace",
            "trace_compiler",
            "types",
            // Exact value-class declaration chains and target-parameterized traversal are common
            // semantics. Each backend still owns its carrier, boxing, storage, and emitted ABI.
            "value_classes",
            "wide_stack",
        ];
        // The JVM backend crate's own modules are its business; what it may use of the frontend is
        // the same budget as the class-file layer that stays in this crate.
        let provider_tests = source_path("src/jvm/jvm_libraries/tests");
        for path in jvm_backend_files() {
            // These standalone files are included by a `#[cfg(test)]` parent, so their own source
            // has no test attribute for the Rust dependency scanner to recognize.
            if path.starts_with(&provider_tests) {
                continue;
            }
            let check = if path.starts_with(source_path("crates/krusty-jvm")) {
                assert_allowed_external_crate_modules_in_file
            } else {
                assert_allowed_crate_modules_in_file
            };
            if path.ends_with("java_stub.rs") || path.starts_with(source_path("src/jvm/java_stub"))
            {
                // The Java stub unit as a whole reads the Java source model it stubs, including
                // its constant-link resolution in `java_stub/constant_links.rs`.
                let mut allowed = allowed.to_vec();
                allowed.push("java_source");
                check(&path, &allowed);
            } else if path.ends_with("crates/krusty-jvm/src/array_casts.rs")
                || path.ends_with("crates/krusty-jvm/src/read_only_collection_stubs.rs")
            {
                // Array-cast realization and read-only stub result compatibility reuse the core
                // subtype relation over checked types and the frozen classifier inventory. Their
                // oracles cannot resolve declarations or infer bindings; keep this dependency
                // local rather than duplicating subtyping or admitting semantic selection
                // throughout the JVM backend.
                let mut allowed = allowed.to_vec();
                allowed.push("assignable");
                check(&path, &allowed);
            } else if [
                "src/jvm/jvm_libraries.rs",
                "src/jvm/jvm_libraries/override_slots.rs",
                "src/jvm/jvm_libraries/synthetic_properties.rs",
            ]
            .iter()
            .any(|relative| path == source_path(relative))
            {
                // These declaration-provider modules normalize metadata signatures and inherited
                // Java properties before declarations enter the common symbol model. Their
                // narrow type-substitution and hierarchy operations are provider work; the JVM
                // emission paths remain outside the resolver dependency budget.
                let mut allowed = allowed.to_vec();
                allowed.push("symbol_resolver");
                check(&path, &allowed);
            } else {
                check(&path, &allowed);
            }
        }
    }

    #[test]
    fn method_parameter_identity_has_one_typed_boundary() {
        for path in [
            "src/ir/function_parameters.rs",
            "crates/krusty-jvm/src/method_parameters.rs",
            "src/jvm/classfile/method_parameters.rs",
        ] {
            assert!(
                source_path(path).is_file(),
                "missing ownership module {path}"
            );
        }
        let emitter = fs::read_to_string(source_path("crates/krusty-jvm/src/ir_emit.rs"))
            .expect("read JVM emitter facade");
        assert!(!emitter.contains("fn declared_method_parameters"));
        assert!(!emitter.contains("fn declared_constructor_parameters"));
        assert!(!emitter.contains("internal.render() == \"kotlin/coroutines/Continuation\""));
        let classfile =
            fs::read_to_string(source_path("src/jvm/classfile.rs")).expect("read classfile facade");
        assert!(!classfile.contains("pub fn set_method_parameters"));

        for path in jvm_backend_files() {
            let text = fs::read_to_string(&path).expect("read JVM parameter consumer");
            let mut forbidden = vec![
                "unwrap_or_else(|| format!(\"p",
                "parameter_names::legacy",
                ".param_names(",
            ];
            // The typed projection owns the JVM's positional spellings.
            if !path.ends_with("parameter_names.rs") {
                forbidden.extend(["format!(\"p{", "\"p1\"", "\"p2\""]);
            }
            for forbidden in forbidden {
                assert!(
                    !text.contains(forbidden),
                    "{} must project typed parameter identity at the JVM surface, not use `{forbidden}`",
                    path.display(),
                );
            }
        }
    }

    #[test]
    fn jvm_backend_adapter_uses_only_frontend_handoff_and_jvm_dependencies() {
        assert_allowed_external_crate_modules_in_file(
            &source_path("crates/krusty-jvm/src/backend.rs"),
            &[
                "ast",
                "backend",
                "compilation_target",
                "diag",
                "frontend",
                "ir",
                "jvm",
                "metadata",
                "module_symbols",
                "plugins",
                "trace_compiler",
                "types",
            ],
        );
    }

    #[test]
    fn representation_backends_do_not_call_the_symbol_resolver() {
        let mut paths = rust_files_under("crates/krusty-compiler/src/backend");
        let jvm_provider = source_path("src/jvm/jvm_libraries");
        paths.extend(
            jvm_backend_files()
                .into_iter()
                .filter(|path| !path.starts_with(&jvm_provider)),
        );
        paths.extend(rust_files_under("crates/krusty-compiler/src/js"));
        // These code generators live in workspace crates rather than the compiler crate, so the
        // module dependency budgets below do not catch a direct path back into resolver APIs.
        // Keep the same checked-facts boundary across every representation backend.
        paths.extend(rust_files_under("crates/krusty-native/src/codegen"));
        paths.extend(rust_files_under("crates/krusty-wasm/src/codegen"));
        for path in paths {
            if path
                .components()
                .any(|component| component.as_os_str() == "tests")
                || path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with("_tests.rs"))
            {
                continue;
            }
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            // The JVM provider is separately budgeted for shared hierarchy normalization. Permit
            // the namespace here, but still reject the resolver type and overload entrypoint.
            let provider_namespace = path == source_path("src/jvm/jvm_libraries.rs");
            let offenders =
                backend_resolver_uses_with_provider_namespace(&text, provider_namespace);
            assert!(
                offenders.is_empty(),
                "{} calls frontend selection from production backend code: {forbidden}",
                path.display(),
                forbidden = offenders.join(", "),
            );
        }
    }

    #[test]
    fn source_backend_handoff_uses_checker_builtin_implementation_facts() {
        let path = source_path("crates/krusty-compiler/src/compiler/backend_handoff.rs");
        let text = fs::read_to_string(&path).expect("read source backend handoff");
        assert!(text.contains("record_checked"));
        for forbidden in ["SymbolResolver", "symbol_resolver::", "resolve_symbol("] {
            assert!(
                !text.contains(forbidden),
                "source backend handoff must consume checked builtin facts: {forbidden}"
            );
        }

        let checker = source_path("crates/krusty-compiler/src/compiler/builtin_implementations.rs");
        let text = fs::read_to_string(&checker).expect("read checked builtin fact finalizer");
        assert!(!text.contains("symbol_source"));
        assert!(!text.contains("for_checked_external_members"));
        assert!(!text.contains("external_callable("));
        assert!(text.contains("record_checked_builtin_implementations"));
    }

    #[test]
    fn klib_support_bodies_carry_checked_builtin_implementation_facts() {
        let path = source_path("crates/krusty-compiler/src/compiler/dependency_body_emission.rs");
        let text = fs::read_to_string(&path).expect("read KLIB body handoff");
        assert!(text.contains("record_checked"));
        assert!(!text.contains("record_dependency_support"));
        assert!(text.contains("checked_dependency_facts"));
        for forbidden in [
            "with_builtin_implementation_facts(platform)",
            "symbol_resolver::",
            "klib_dependency_member_call_edge(",
        ] {
            assert!(
                !text.contains(forbidden),
                "KLIB body emission must consume facts stored before backend entry: {forbidden}"
            );
        }

        let handoff = source_path("crates/krusty-compiler/src/compiler/backend_handoff.rs");
        let text = fs::read_to_string(&handoff).expect("read checked backend handoff");
        let checked_facts = text
            .find("record_checked_klib_dependency_facts(")
            .expect("freeze KLIB body checker facts before backend emission");
        let backend_facts = text
            .find("super::builtin_implementations::record_checked")
            .expect("finish checked callable facts at the handoff");
        assert!(
            checked_facts < backend_facts,
            "KLIB body facts must be stored before checked callable completeness is enforced"
        );

        let roots = source_path(
            "crates/krusty-compiler/src/compiler/dependency_body_emission/emitted_roots.rs",
        );
        let text = fs::read_to_string(&roots).expect("read KLIB emitted roots");
        for forbidden in [
            "SymbolResolver",
            "symbol_resolver::",
            "member_declarations_in_hierarchy(",
            "klib_dependency_member_call_edge(",
        ] {
            assert!(
                !text.contains(forbidden),
                "KLIB body planning must consume facts stored at checker handoff: {forbidden}"
            );
        }

        let checked = source_path("crates/krusty-compiler/src/backend/dependency_facts.rs");
        let text = fs::read_to_string(&checked).expect("read checked KLIB dependency facts");
        assert!(text.contains("klib_type_hierarchy"));
        assert!(text.contains("crate::ir::CheckedKlibDependencyFacts"));
        assert!(!text.contains("crate::fir::CheckedKlibDependencyFacts"));
        let lowerer = source_path("crates/krusty-compiler/src/klib_lowering/callee_facts.rs");
        let text = fs::read_to_string(&lowerer).expect("read checked KLIB lowerer facts");
        assert!(text.contains("crate::ir::CheckedKlibDependencyFacts"));
        assert!(!text.contains("crate::fir::CheckedKlibDependencyFacts"));
        let checker = source_path("crates/krusty-compiler/src/compiler/checked_klib_bodies.rs");
        let text = fs::read_to_string(&checker).expect("read KLIB body hierarchy checker");
        assert!(text.contains("type_facts::freeze"));
    }

    #[test]
    fn the_checker_does_not_depend_on_klib_lowering() {
        // The stages above the checker are to become their own crate, so the dependency points
        // one way: the driver joins the checker's facts with the lowering's body queries.
        let mut files = rust_files_under("src/resolve");
        files.push(source_path("src/resolve.rs"));
        for path in files {
            let text = fs::read_to_string(&path).expect("read checker source");
            assert!(
                !text.contains("crate::klib_lowering"),
                "{} names the KLIB lowering",
                path.display()
            );
        }
    }

    #[test]
    fn shared_compiler_layers_do_not_name_the_backend_stage() {
        // Contracts that the checker, common IR and metadata share with the backends live below
        // the backend stage, so that stage can become its own crate.
        let mut files = Vec::new();
        for root in [
            "src/resolve",
            "src/ir",
            "src/metadata",
            "src/libraries",
            "src/fir",
        ] {
            files.extend(rust_files_under(root));
        }
        for root in ["src/resolve.rs", "src/ir.rs", "src/libraries.rs"] {
            files.push(source_path(root));
        }
        for path in files {
            if path
                .components()
                .any(|component| component.as_os_str() == "tests")
                || path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with("tests.rs"))
            {
                continue;
            }
            let text = fs::read_to_string(&path).expect("read shared compiler source");
            assert!(
                !text
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("//"))
                    .any(|line| line.contains("crate::backend")),
                "{} names the backend stage",
                path.display()
            );
        }
    }

    #[test]
    fn klib_reading_does_not_name_the_lowering_or_backend_stages() {
        // Readers of a KLIB sit below the checker; serializing one is a backend's work.
        let mut files = rust_files_under("src/klib");
        files.push(source_path("src/klib.rs"));
        for path in files {
            let text = fs::read_to_string(&path).expect("read KLIB container source");
            for stage in [
                "crate::backend",
                "crate::klib_lowering",
                "crate::klib_writer",
            ] {
                assert!(!text.contains(stage), "{} names {stage}", path.display());
            }
        }
    }

    #[test]
    fn the_checker_takes_the_frontend_only_check_from_the_front_end() {
        // The front end can be run alone without the compiler stage, so the checker and its tests
        // can stay behind when that stage becomes its own crate.
        let mut files = Vec::new();
        for root in ["src/frontend", "src/fir", "src/resolve"] {
            files.extend(rust_files_under(root));
        }
        for path in files {
            let text = fs::read_to_string(&path).expect("read checker source");
            for name in ["check_frontend_only", "FrontendStage", "FrontendCensus"] {
                assert!(
                    !text.contains(&format!("compiler::{name}")),
                    "{} takes {name} from the compiler stage",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn the_checker_does_not_name_the_plugin_ir_stage() {
        // Building the plugin IR drives lowering, so the checker takes only the type spelling
        // the two share.
        let mut files = rust_files_under("src/resolve");
        files.push(source_path("src/resolve.rs"));
        files.push(source_path("src/plugin_types.rs"));
        for path in files {
            let text = fs::read_to_string(&path).expect("read checker source");
            assert!(
                !text.contains("crate::plugin_ir::"),
                "{} names the plugin IR stage",
                path.display()
            );
        }
    }

    #[test]
    fn the_class_file_layer_does_not_name_the_backend_stage() {
        for path in rust_files_under("src/jvm") {
            let text = fs::read_to_string(&path).expect("read class-file layer source");
            assert!(
                !text.contains("crate::backend::"),
                "{} names the backend stage",
                path.display()
            );
        }
    }

    #[test]
    fn the_checker_and_its_tests_do_not_name_common_lowering() {
        // A test of what lowering receives belongs to the lowering stage, which is to sit in a
        // crate above the checker.
        let mut files = Vec::new();
        for root in ["src/frontend", "src/fir", "src/resolve"] {
            files.extend(rust_files_under(root));
        }
        for path in files {
            let text = fs::read_to_string(&path).expect("read checker source");
            assert!(
                !text.contains("fir_lower::"),
                "{} names common lowering",
                path.display()
            );
        }
    }

    #[test]
    fn plugin_runtime_binding_uses_provider_declarations() {
        let path =
            source_path("crates/krusty-compiler/src/compiler/backend_handoff/plugin_handoff.rs");
        let text = fs::read_to_string(&path).expect("read plugin runtime handoff");
        for forbidden in ["SymbolResolver", "symbol_resolver::", "resolve_symbol("] {
            assert!(
                !text.contains(forbidden),
                "plugin runtime declarations are provider-owned facts, not resolver candidates: {forbidden}"
            );
        }
    }

    #[test]
    fn backend_resolver_guard_keeps_scanning_after_test_modules() {
        let source = r###"
            #[cfg(test)]
            mod tests {
                use crate::resolve::SymbolResolver;
            }

            fn production() {
                crate::symbol_resolver::resolve_symbol();
            }
        "###;

        assert_eq!(
            backend_resolver_uses(source),
            ["symbol_resolver::", "resolve_symbol("],
        );
    }

    #[test]
    fn backend_resolver_guard_ignores_test_items_and_non_code_text() {
        let cases: &[(&str, &str, &[&str])] = &[
            (
                "comments and strings are not code",
                r#"// SymbolResolver symbol_resolver::resolve_symbol()
                   const MESSAGE: &str = "SymbolResolver symbol_resolver:: resolve_symbol(";"#,
                &[],
            ),
            (
                "nested test-only module and impl items are skipped",
                r#"#[cfg(test)] mod tests { use crate::resolve::SymbolResolver; }
                   impl Example { #[cfg(all(test, feature = "x"))]
                       fn test_only() { crate::resolve::SymbolResolver::resolve_symbol(); }
                   }"#,
                &[],
            ),
            (
                "not test is production",
                "#[cfg(not(test))] fn f() { crate::resolve::SymbolResolver::resolve_symbol(); }",
                &["SymbolResolver", "resolve_symbol("],
            ),
            (
                "any test with an unknown feature is not provably test-only",
                "#[cfg(any(test, feature = \"x\"))] fn f() { crate::resolve::SymbolResolver::resolve_symbol(); }",
                &["SymbolResolver", "resolve_symbol("],
            ),
            (
                "all test and a feature is test-only",
                "#[cfg(all(test, feature = \"x\"))] fn f() { crate::resolve::SymbolResolver::resolve_symbol(); }",
                &[],
            ),
            (
                "method calls are checked",
                "fn f(resolver: Resolver) { resolver.resolve_symbol(); }",
                &["resolve_symbol("],
            ),
            (
                "macro expression tokens are checked",
                "fn f() { identity!(crate::symbol_resolver::resolve_symbol()); }",
                &["symbol_resolver::", "resolve_symbol("],
            ),
            (
                "macro definition tokens are checked",
                "macro_rules! m { () => { crate::symbol_resolver::resolve_symbol() }; }",
                &["symbol_resolver::", "resolve_symbol("],
            ),
            (
                "macro literal tokens are not code",
                "fn f() { identity!(r#\"SymbolResolver symbol_resolver:: resolve_symbol(\"#); }",
                &[],
            ),
        ];

        for (case, source, expected) in cases {
            let found = backend_resolver_uses(source);
            assert_eq!(found.as_slice(), *expected, "{case}");
        }
    }

    #[test]
    fn file_backed_test_modules_follow_their_parent_cfg() {
        let parent = Path::new("/workspace/src/jvm.rs");
        let default_mod = Path::new("/workspace/src/jvm/jvm_libraries/mod.rs");
        for (declaration, expected) in [
            ("#[cfg(test)] mod jvm_libraries;", true),
            ("mod jvm_libraries;", false),
            ("#[cfg(not(test))] mod jvm_libraries;", false),
            (
                "#[cfg(any(test, feature = \"x\"))] mod jvm_libraries;",
                false,
            ),
            (
                "#[cfg(test)] mod jvm_libraries; #[cfg(not(test))] mod jvm_libraries;",
                false,
            ),
            (
                "#[cfg(not(test))] mod jvm_libraries; #[cfg(test)] mod jvm_libraries;",
                false,
            ),
        ] {
            assert_eq!(
                external_module_is_test_only(declaration, parent, "jvm_libraries", default_mod),
                expected,
                "{declaration}"
            );
        }
        assert!(external_module_is_test_only(
            "#[cfg(test)] #[path = \"jvm/contract_dsl_tests.rs\"] mod contract_dsl_tests;",
            Path::new("/workspace/src/lib.rs"),
            "contract_dsl_tests",
            Path::new("/workspace/src/jvm/contract_dsl_tests.rs")
        ));
        assert!(!external_module_is_test_only(
            "#[cfg(test)] #[path = \"other.rs\"] mod contract_dsl_tests;",
            Path::new("/workspace/src/jvm_libraries.rs"),
            "contract_dsl_tests",
            Path::new("/workspace/src/jvm_libraries/contract_dsl_tests.rs")
        ));
        assert!(is_test_only_module_source(&source_path(
            "src/jvm/jvm_libraries/tests/contract_dsl_tests.rs"
        )));
        assert!(!is_test_only_module_source(&source_path(
            "src/jvm/jvm_libraries/synthetic_properties.rs"
        )));
        // Dependency budgets share the same proven parent-module production boundary.
        assert_allowed_crate_modules_in_file(
            &source_path("src/jvm/jvm_libraries/tests/contract_dsl_tests.rs"),
            &[],
        );
    }

    #[test]
    fn explicit_test_module_paths_cross_directory_boundaries() {
        let root = std::env::temp_dir().join(format!(
            "krusty-architecture-nested-path-{}",
            std::process::id()
        ));
        let source = root.join("src");
        fs::create_dir_all(source.join("parent/tests")).expect("create nested module tree");
        let child = source.join("parent/tests/child.rs");
        fs::write(&child, "pub fn fixture() {} ").expect("write child module");
        for (declaration, expected) in [
            ("#[cfg(test)] #[path = \"parent/tests/child.rs\"] mod child;", true),
            ("#[cfg(not(test))] #[path = \"parent/tests/child.rs\"] mod child;", false),
            ("#[cfg(any(test, feature = \"extra\"))] #[path = \"parent/tests/child.rs\"] mod child;", false),
            ("#[cfg(test)] #[path = \"parent/tests/child.rs\"] mod child; #[cfg(not(test))] #[path = \"parent/tests/child.rs\"] mod child;", false),
        ] {
            fs::write(source.join("parent.rs"), declaration).expect("write parent module");
            assert_eq!(is_test_only_module_source(&child), expected, "{declaration}");
        }
        fs::remove_dir_all(root).expect("remove nested module tree");
    }

    #[test]
    fn a_test_only_declaration_with_another_path_does_not_hide_production_source() {
        let root = std::env::temp_dir().join(format!(
            "krusty-architecture-cfg-path-{}",
            std::process::id()
        ));
        let source = root.join("src");
        fs::create_dir_all(source.join("parent")).expect("create module tree");
        fs::write(
            source.join("parent.rs"),
            "#[cfg(test)] #[path = \"other.rs\"] mod child;",
        )
        .expect("write test-only parent declaration");
        fs::write(source.join("other.rs"), "").expect("write declared test module");
        let production = source.join("parent/child.rs");
        fs::write(&production, "pub fn production() {}")
            .expect("write unrelated production module source");

        assert!(!is_test_only_module_source(&production));

        let shared = root.join("shared/src");
        fs::create_dir_all(&shared).expect("create shared crate-root module tree");
        fs::write(shared.join("lib.rs"), "#[cfg(test)] mod shared;")
            .expect("write test-only library root");
        fs::write(shared.join("main.rs"), "mod shared;").expect("write production binary root");
        let shared_module = shared.join("shared.rs");
        fs::write(&shared_module, "pub fn production() {}").expect("write shared module source");
        assert!(!is_test_only_module_source(&shared_module));

        fs::remove_dir_all(root).expect("remove temporary module tree");
    }

    #[test]
    fn provider_hierarchy_namespace_does_not_admit_selection_entrypoints() {
        let hierarchy =
            "fn f() { crate::symbol_resolver::members_in_hierarchy(source, receiver, name); }";
        assert_eq!(backend_resolver_uses(hierarchy), ["symbol_resolver::"],);
        assert!(backend_resolver_uses_with_provider_namespace(hierarchy, true).is_empty());
        assert_eq!(
            backend_resolver_uses_with_provider_namespace(
                "fn f() { crate::symbol_resolver::resolve_symbol(); }",
                true
            ),
            ["resolve_symbol("],
        );
        assert_eq!(
            backend_resolver_uses_with_provider_namespace(
                "fn f() { SymbolResolver::new(source).resolve_symbol(); }",
                true
            ),
            ["SymbolResolver", "resolve_symbol("],
        );
    }

    #[test]
    fn jvm_passes_do_not_rebuild_the_checked_classifier_hierarchy() {
        for path in [
            "crates/krusty-jvm/src/backend.rs",
            "crates/krusty-jvm/src/bridges.rs",
        ] {
            let text = fs::read_to_string(source_path(path)).expect("read JVM pass");
            for forbidden in [".applied_hierarchy(", ".supertype_internal_names_from("] {
                assert!(
                    !text.contains(forbidden),
                    "{path} must consume IrFile::classifier_hierarchies, not call `{forbidden}`"
                );
            }
        }
    }

    #[test]
    fn js_facade_has_no_crate_dependencies() {
        assert_allowed_crate_modules("crates/krusty-compiler/src/js/mod.rs", &[]);
    }

    #[test]
    fn js_emitter_uses_only_ir_contract_dependencies() {
        assert_allowed_crate_modules(
            "crates/krusty-compiler/src/js/emit.rs",
            &["ir", "kt_string", "types"],
        );
    }

    #[test]
    fn js_backend_adapter_uses_only_common_backend_dependencies() {
        assert_allowed_crate_modules(
            "crates/krusty-compiler/src/js/backend.rs",
            &[
                "backend",
                "compilation_target",
                "compiler",
                "diag",
                "features",
                "frontend",
                "libraries",
                "source",
            ],
        );
    }

    /// A KLIB is the library format every non-JVM target reads, and the JVM backend already reads one
    /// for the common `expect` headers. The container reader is therefore core, and it stays core only
    /// as long as it depends on NOTHING else in the compiler: no target spelling, no symbol tables, no
    /// type engine. It hands out bytes and the packages they belong to; deciding what a declaration
    /// means is the caller's.
    #[test]
    fn klib_library_provider_is_target_neutral() {
        // The provider publishes metadata declarations through the common symbol boundary. It
        // names no target: Native and Wasm consume it alike. It opens the libraries a compilation
        // selects through the container reader, which itself depends on no compiler module, and
        // recognizes the contract DSL through the common contract model. Its tests may also
        // analyze a source set against the provisioned stdlib KLIB.
        // `language_version` is the compilation's API level. A property's `@SinceKotlin` gate is
        // that fact, the same comparison the JVM provider uses, and it names no target.
        // `plugins` is in budget for one question: whether a compiled function type's appended
        // operands are the frame a bundled plugin adds to a type it marks (Compose's
        // `@Composable`). That is a fact about the library's compiled shape, published as a
        // declaration, not a plugin's state.
        let provider = [
            "contracts",
            "fir",
            "klib",
            "language_version",
            "libraries",
            "metadata",
            "plugins",
            "symbol_source",
            "types",
        ];
        assert_allowed_crate_modules("src/klib_libraries.rs", &provider);
        let tests = source_path("src/klib_libraries/tests");
        for path in rust_files_under("src/klib_libraries") {
            if path.starts_with(&tests) || path.ends_with("tests.rs") {
                let mut budget = provider.to_vec();
                budget.extend(["compilation_target", "diag", "frontend", "toolchain"]);
                assert_allowed_crate_modules_in_file(&path, &budget);
            } else if path == source_path("src/klib_libraries/serialized_references.rs") {
                // Reference binding freezes a complete serialized signature through the shared
                // declaration-only `member_declarations_in_hierarchy` projection before
                // publication. This is core hierarchy reuse, not source overload selection;
                // ordinary provider modules still cannot depend on the resolver.
                let mut budget = provider.to_vec();
                budget.push("symbol_resolver");
                assert_allowed_crate_modules_in_file(&path, &budget);
            } else if path
                == source_path("src/klib_libraries/declaration_bodies/inheritance/most_specific.rs")
            {
                // The most specific of several inherited abstract declarations is the one whose
                // result is a subtype of every other's: the provider normalizes the serialized
                // headers and compares them by the one shared subtyping relation instead of a
                // subtype algebra of its own.
                let mut budget = provider.to_vec();
                budget.push("assignable");
                assert_allowed_crate_modules_in_file(&path, &budget);
            } else if path == source_path("src/klib_libraries/shared_trees.rs")
                || path == source_path("src/klib_libraries/shared_libraries.rs")
                || path == source_path("src/klib_libraries/shared_archive_indexes.rs")
            {
                // Decoded archive trees, signed archive fragments and the builds of whole input
                // sets stay resident in the byte-bounded cache, and the prepared-inline selections
                // in the count-bounded one the JVM classpath also uses for its per-entry facts.
                // Both are leaf containers, not layers.
                let mut budget = provider.to_vec();
                budget.extend(["lru", "weighted_lru"]);
                assert_allowed_crate_modules_in_file(&path, &budget);
            } else {
                assert_allowed_crate_modules_in_file(&path, &provider);
            }
        }
    }

    #[test]
    fn klib_body_lowering_is_target_neutral() {
        // Dependency bodies lower into common IR that Native and Wasm consume alike. The tests
        // beside the lowering may also reach the frontend to lower equivalent source.
        // A template body links its callees through the calling compilation's normalized
        // provider (`symbol_source`) and consumes the class hierarchy facts frozen by resolution.
        let allowed = [
            "assignable",
            // A library body's contract is the common contract model the provider decodes, a
            // leaf data module over `types`.
            "contracts",
            // A library body's cast plans its erasure with the rule the resolver plans a source
            // cast with.
            "erased_upper_bound",
            "fir",
            // A call of an inline function is expanded by the IR splice checked lowering shares.
            "inline_expansion",
            "ir",
            "klib_libraries",
            // The unit lowers under the reference profile its compilation was checked against.
            "kotlin_version",
            // A constant folded into a string template is rendered by Kotlin's `String` value
            // model, the one rule checked lowering folds a source template constant with.
            "kt_string",
            "libraries",
            "metadata",
            "symbol_source",
            "types",
        ];
        let mut test_allowed = allowed.to_vec();
        test_allowed.push("symbol_resolver");
        assert_allowed_crate_modules("crates/krusty-compiler/src/klib_lowering.rs", &test_allowed);
        for path in rust_files_under("crates/krusty-compiler/src/klib_lowering") {
            let test_module = path.file_name() == Some(std::ffi::OsStr::new("tests.rs"))
                || path.starts_with(source_path(
                    "crates/krusty-compiler/src/klib_lowering/tests",
                ));
            if test_module {
                assert_allowed_crate_modules_in_file(&path, &test_allowed);
            } else {
                assert_allowed_crate_modules_in_file(&path, &allowed);
            }
        }
    }

    #[test]
    fn klib_container_reader_depends_on_no_compiler_module() {
        assert_allowed_crate_modules("src/klib.rs", &[]);
    }

    /// The compilation target is a contract between the frontend request and the backend
    /// handoff, so it depends on neither.
    #[test]
    fn compilation_target_has_no_crate_dependencies() {
        assert_allowed_crate_modules("src/compilation_target.rs", &[]);
    }

    #[test]
    fn native_facade_has_no_crate_dependencies() {
        // The facade re-exports the target model, which the frontend owns.
        assert_allowed_crate_modules("crates/krusty-native/src/lib.rs", &["native_target"]);
    }

    #[test]
    fn the_native_runtime_sources_are_target_text_only() {
        // `runtime.rs` carries the runtime's C headers. It has no business knowing what a Kotlin
        // type or a compiler IR is.
        assert_allowed_crate_modules("crates/krusty-native/src/runtime.rs", &[]);
    }

    #[test]
    fn the_class_model_uses_only_ir_contract_dependencies() {
        assert_allowed_crate_modules("crates/krusty-native/src/intrinsics.rs", &["types"]);
        // `value_classes` is the traversal every backend shares; what this file adds is the KLIB
        // backends' policy.
        assert_allowed_crate_modules(
            "crates/krusty-compiler/src/backend/value_classes.rs",
            &["ir", "types", "value_classes"],
        );
    }

    #[test]
    fn the_code_generator_uses_only_ir_contract_dependencies() {
        // The facade receives the closed backend handoff. It neither retains a provider nor reaches
        // back into frontend state while emitting.
        assert_allowed_crate_modules(
            "crates/krusty-native/src/codegen/mod.rs",
            &["backend", "compilation_target", "diag"],
        );
        // `fir` names only the opaque checked property/callable ids already carried by IR. `backend`
        // supplies their frozen facts; it is not a provider or another lookup surface.
        assert_allowed_crate_modules(
            "crates/krusty-native/src/codegen/lower.rs",
            &["backend", "fir", "ir", "types"],
        );
        // `backend` supplies the shared value-class inventory a capture layout stores values by.
        assert_allowed_crate_modules(
            "crates/krusty-native/src/codegen/lower/functions.rs",
            &["backend", "ir", "types"],
        );
        assert_allowed_crate_modules(
            "crates/krusty-native/src/codegen/lower/arrays.rs",
            &["types"],
        );
        for path in rust_files_under("crates/krusty-native/src/codegen") {
            let text = fs::read_to_string(&path).expect("read native code generator source");
            for forbidden in [
                "SemanticPlatform",
                ".external_callable(",
                ".external_property(",
            ] {
                assert!(
                    !text.contains(forbidden),
                    "{} crosses the checked backend handoff through `{forbidden}`",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn the_wasm_backend_consumes_only_the_checked_handoff() {
        // The module format, the host boundary and the runtime know nothing about Kotlin's
        // frontend; only the code generator reads checked IR, and only through the backend facts.
        for path in [
            "crates/krusty-wasm/src/lib.rs",
            "crates/krusty-wasm/src/encode.rs",
            "crates/krusty-wasm/src/target.rs",
            "crates/krusty-wasm/src/host.rs",
            "crates/krusty-wasm/src/runtime.rs",
            "crates/krusty-wasm/src/objects.rs",
        ] {
            assert_allowed_crate_modules(path, &[]);
        }
        assert_allowed_crate_modules(
            "crates/krusty-wasm/src/codegen.rs",
            &["backend", "compilation_target", "diag", "types"],
        );
        assert_allowed_crate_modules(
            "crates/krusty-wasm/src/codegen/callable_registry.rs",
            &["backend", "fir", "ir"],
        );
        assert_allowed_crate_modules(
            "crates/krusty-wasm/src/codegen/lower.rs",
            &["backend", "ir", "types"],
        );
        // A class's WasmGC form is built on the shared class tables (`backend`), whose slot keys
        // name the opaque checked property and callable ids IR carries (`fir`).
        assert_allowed_crate_modules(
            "crates/krusty-wasm/src/codegen/classes.rs",
            &["backend", "fir", "ir", "types"],
        );
        // It also reads the compilation's reference profile for the release's own behaviors.
        assert_allowed_crate_modules(
            "crates/krusty-wasm/src/codegen/lower/objects.rs",
            &["backend", "fir", "ir", "kotlin_version", "types"],
        );
    }

    #[test]
    fn the_linker_knows_nothing_about_kotlin() {
        // Objects in, an executable out. A linker that imported the IR or the type system would be
        // a linker that had started making language decisions.
        assert_allowed_crate_modules("crates/krusty-native/src/linker/mod.rs", &[]);
        assert_allowed_crate_modules("crates/krusty-native/src/linker/elf.rs", &[]);
        assert_allowed_crate_modules("crates/krusty-native/src/prebuilt.rs", &[]);
    }

    #[test]
    fn jvm_spellings_of_kotlin_builtins_stay_in_one_place() {
        // `kotlin.String` reaches the backend spelled `java/lang/String`, and a top-level function
        // reaches it owned by a file facade. Both are artifacts of reading signatures out of a JVM
        // jar, and both are normalized in `intrinsics.rs`. A second file learning to recognize
        // those spellings is how a temporary bridge becomes permanent.
        for path in rust_files_under("crates/krusty-native/src") {
            if path.ends_with("intrinsics.rs") {
                continue;
            }
            let text = fs::read_to_string(&path).expect("read native source");
            for forbidden in ["java/lang", "java/util", "Kt\""] {
                assert!(
                    !text.contains(forbidden),
                    "{} spells a JVM provider detail (`{forbidden}`); normalize it in \
                     src/native/intrinsics.rs instead",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn fir_lower_facade_uses_only_common_lowering_dependencies() {
        assert_allowed_crate_modules(
            "crates/krusty-compiler/src/fir_lower/mod.rs",
            &["fir", "ir", "types"],
        );
    }

    #[test]
    fn checked_fir_lowering_uses_only_closed_semantic_handoff_dependencies() {
        for path in rust_files_under("crates/krusty-compiler/src/fir_lower") {
            if is_test_module(&path) {
                continue;
            }
            // `wide_stack` is infrastructure, not a semantic dependency: a `stacker` wrapper and
            // the shared nesting bound. Lowering recurses over the checked nesting and must be
            // able to grow the stack to reach that bound, exactly as the checker does.
            // `kt_string` is Kotlin's `String` value model: folding a constant concatenation
            // renders values as Kotlin text, as kotlinc's constant evaluation lowering does.
            let mut allowed = vec![
                "fir",
                // The IR-only expansion of an inline body at a use, which dependency-body
                // lowering shares; it reads and writes common IR only.
                "inline_expansion",
                "ir",
                "kt_string",
                // Which enclosing callable is a lambda, so a nested one takes that lambda's
                // numbering. The role is recorded at the source walk; lowering only reads it.
                "lifting_provenance",
                "names",
                "trace",
                "trace_compiler",
                "types",
                "wide_stack",
            ];
            // Class activation records each target's initialization triggers, which the reference
            // release's quirks decide (kotlinc-native and kotlinc-wasm initialize classes in their
            // own orders); it reads only those quirks.
            if path.ends_with("class_activation.rs") {
                allowed.push("kotlin_version");
            }
            assert_allowed_crate_modules_in_file(&path, &allowed);
        }
    }

    #[test]
    fn checked_fir_lowering_has_no_symbol_selection_entry_points() {
        for path in rust_files_under("crates/krusty-compiler/src/fir_lower") {
            if is_test_module(&path) {
                continue;
            }
            let text = fs::read_to_string(&path).expect("read checked FIR lowerer");
            for forbidden in [
                "ModuleSymbols",
                "SymbolResolver",
                "fn resolve_",
                ".resolve_",
                ".prop_of(",
                ".method_of_name(",
                ".fun_by_params(",
            ] {
                assert!(
                    !text.contains(forbidden),
                    "{} must consume checked FIR selections, not use '{forbidden}'",
                    path.display(),
                );
            }
        }
    }

    fn is_test_module(path: &Path) -> bool {
        // `single_source_lowering` is the lowering fixture the backend crates' unit tests share.
        path.file_name()
            .is_some_and(|name| name == "tests.rs" || name == "single_source_lowering.rs")
            || path
                .components()
                .any(|component| component.as_os_str() == "tests")
    }

    #[test]
    fn checked_fir_lowering_does_not_format_jvm_inline_debug_names() {
        for path in rust_files_under("crates/krusty-compiler/src/fir_lower") {
            let text = fs::read_to_string(&path).expect("read checked FIR lowerer");
            for forbidden in ["$iv", "_u24"] {
                assert!(
                    !text.contains(forbidden),
                    "{} must retain typed inline-local provenance; the JVM boundary owns `{forbidden}` formatting",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn checked_fir_lowering_does_not_invent_parameter_spellings() {
        for path in rust_files_under("crates/krusty-compiler/src/fir_lower") {
            let text = fs::read_to_string(&path).expect("read checked FIR lowerer");
            for forbidden in [
                "format!(\"$capture",
                "format!(\"$this$",
                "format!(\"$context_receiver_",
                "\"$this$inline\"",
                "\"<this>\".to_",
                "format!(\"p{",
            ] {
                assert!(
                    !text.contains(forbidden),
                    "{} must publish typed parameter identity/provenance; the target owns `{forbidden}` formatting",
                    path.display(),
                );
            }
        }
    }

    #[test]
    fn module_symbols_uses_only_frontend_symbol_handoff_dependencies() {
        // `names` is a dependency-free leaf of Kotlin naming conventions (accessor spellings, the
        // package-vs-nesting internal-name split). Surfacing a top-level property needs its accessor
        // names, and re-deriving them here would fork the convention rather than share it.
        assert_allowed_crate_modules(
            "src/module_symbols.rs",
            &[
                "frontend",
                "libraries",
                "names",
                "symbol_source",
                "trace_compiler",
                "types",
            ],
        );
    }

    #[test]
    fn synthetics_registry_uses_only_ir_contract_dependencies() {
        assert_allowed_crate_modules("src/synthetics.rs", &["ast", "ir", "types"]);
    }

    #[test]
    fn runtime_contract_uses_only_semantic_library_and_type_dependencies() {
        assert_allowed_crate_modules("src/runtime.rs", &["libraries", "types"]);
    }

    #[test]
    fn contract_ir_depends_only_on_ast_and_types() {
        // The shared contract IR must stay backend-agnostic: proto wire shapes live in
        // `jvm/metadata` + `metadata/builder`, call-site application in `resolve`.
        assert_allowed_crate_modules("src/contracts.rs", &["ast", "types"]);
    }

    #[test]
    fn semantic_library_contract_uses_only_symbol_source_and_type_dependencies() {
        // `spelling` is admitted on the same footing as `contracts`: a leaf data module over
        // `types` with no resolution or backend machinery behind it. A dependency's `typealias`
        // spellings have to cross this boundary — they are decoded from its metadata and consumed
        // when resolving a use site — and they are inert data, which is what this budget protects
        // against, not what it forbids.
        assert_allowed_crate_modules(
            "src/libraries.rs",
            &[
                "contracts",
                "fir",
                "kt_string",
                "name_tree",
                "spelling",
                "symbol_source",
                "types",
            ],
        );
    }

    #[test]
    fn native_plugins_use_only_plugin_and_ir_contract_dependencies() {
        assert_allowed_crate_modules_in_tree(
            "src/plugins",
            &[
                "ast",
                // Dependency-free shared source-target identity passed at plugin activation;
                // this contract does not grant access to a driver or representation backend.
                "compilation_target",
                "diag",
                "ir",
                "kt_string",
                "libraries",
                "lexer",
                "names",
                "parser",
                "plugins",
                "trace_compiler",
                "types",
            ],
        );
    }

    #[test]
    fn the_plugin_ir_reads_only_checked_fir_and_its_declarations() {
        // It encodes Pass 2's checked bodies for IR plugins through the plugin API: checked FIR,
        // the declarations' syntax and resolved index, and the platform's description of a
        // dependency. It never resolves, lowers or reaches a backend.
        let allowed = [
            "ast",
            "compiler",
            "diag",
            "fir",
            "frontend",
            "libraries",
            "plugin_types",
            "types",
        ];
        assert_allowed_crate_modules("crates/krusty-compiler/src/plugin_ir.rs", &allowed);
        assert_allowed_crate_modules_in_tree("crates/krusty-compiler/src/plugin_ir", &allowed);
    }

    #[test]
    fn the_plugin_ir_apply_bridges_plugin_ir_and_common_ir() {
        let allowed = [
            "assignable",
            "backend",
            "compiler",
            "diag",
            "fir",
            "fir_lower",
            "frontend",
            "ir",
            "kt_string",
            "libraries",
            "plugin_ir",
            "plugin_types",
            "resolve",
            "symbol_resolver",
            "symbol_source",
            "types",
        ];
        assert_allowed_crate_modules("crates/krusty-compiler/src/plugin_ir_apply.rs", &allowed);
        assert_allowed_crate_modules_in_tree(
            "crates/krusty-compiler/src/plugin_ir_apply",
            &allowed,
        );
    }

    #[test]
    fn the_analysis_round_reads_only_the_parsed_declarations() {
        // It lists a module's declarations as positions: the outline of each parsed file and the
        // offsets kotlinc measures. It resolves nothing and reaches no backend.
        let allowed = ["diag", "features", "frontend", "libraries"];
        assert_allowed_crate_modules("src/analysis_round.rs", &allowed);
    }

    #[test]
    fn the_ksp_round_reads_only_the_declaration_only_analysis() {
        // It describes a module's declaration headers to a KSP host: the parsed declarations and
        // what their annotations resolved to. It never checks a body, lowers or reaches a backend.
        // Its tests analyze sources against an empty platform.
        let allowed = [
            "ast",
            "diag",
            "features",
            "frontend",
            "fx_hash",
            "libraries",
            "types",
        ];
        assert_allowed_crate_modules("src/ksp_round.rs", &allowed);
        assert_allowed_crate_modules_in_tree("src/ksp_round", &allowed);
    }

    #[test]
    fn frontend_tools_use_only_their_declared_frontend_handoff_dependencies() {
        assert_allowed_crate_modules("src/bin/check.rs", &["diag", "frontend"]);
        assert_allowed_crate_modules(
            "src/bin/blockers.rs",
            &["conformance", "diag", "frontend", "lexer", "parser"],
        );
        assert_allowed_crate_modules(
            "crates/krusty-jvm/src/bin/bytediff.rs",
            &[
                "compiler",
                "conformance",
                "diag",
                "features",
                "frontend",
                "jvm",
                "source",
            ],
        );
        assert_allowed_crate_modules(
            "crates/krusty-jvm/src/bin/survey.rs",
            &[
                "ast",
                // The frontend census drives the PRODUCTION two-pass pipeline
                // (`compiler::check_frontend_only` over `source::SourceInput`s) rather than a
                // survey-local imitation of it, so a conformance number cannot drift from what
                // ships. Emission stays out: the census attaches no backend.
                "compiler",
                "conformance",
                "diag",
                "features",
                "frontend",
                "ir",
                "jvm",
                "lexer",
                "parser",
                "source",
                "toolchain",
                "trace_compiler",
                "types",
            ],
        );
    }

    #[test]
    fn integration_tests_use_only_public_compiler_layer_dependencies() {
        assert_allowed_external_crate_modules_in_tree(
            "tests",
            &[
                "ast",
                "backend",
                "compilation_target",
                "compiler",
                "conformance",
                "dhat",
                "diag",
                "diagnostic_wording",
                "features",
                "frontend",
                // Compiler plugins consume this public projection of the module's checked FIR.
                "plugin_ir",
                "plugin_ir_apply",
                "ir",
                "js",
                "jvm",
                "klib",
                "klib_libraries",
                // The KLIB serializer, which a KLIB backend test drives directly.
                "klib_writer",
                "kotlin_version",
                // A KSP driver reads resolved declaration headers through the public round
                // projection, before asking the compiler to check source bodies.
                "ksp_round",
                "language_settings",
                "language_version",
                "lexer",
                "native",
                "libraries",
                "metadata",
                "parser",
                "plugins",
                // A script compiles against its definition, a public compilation input like the
                // plugin selection.
                "script_definitions",
                "source",
                "symbol_resolver",
                "symbol_source",
                "toolchain",
                "trace_compiler",
                "types",
                "wasm",
            ],
        );
    }

    #[test]
    fn dependency_collector_handles_rust_paths_and_ignores_test_modules() {
        let source = r#"
            use crate::{ast, jvm::names};
            use krusty;
            use krusty::diag;

            fn f() {
                let _ = crate :: js :: SOME;
                let _ = krusty::frontend::analyze_source_standalone;
            }

            #[cfg(test)]
            mod tests {
                use crate::frontend;
            }
        "#;

        assert_eq!(
            crate_modules(source),
            BTreeSet::from([
                "ast".to_string(),
                "diag".to_string(),
                "frontend".to_string(),
                "js".to_string(),
                "jvm".to_string(),
            ])
        );
    }

    #[test]
    fn external_dependency_collector_ignores_local_test_crate_paths() {
        let source = r#"
            use crate::common;
            use super::fixtures;
            use krusty::frontend;

            fn f() {
                let _ = crate::common::compile;
                let _ = krusty::jvm::names::file_class_name;
            }
        "#;

        assert_eq!(
            external_crate_modules(source),
            BTreeSet::from(["frontend".to_string(), "jvm".to_string()])
        );
    }

    /// A file in a backend crate under `crates/` is checked for what it uses of this crate; its
    /// own crate's modules are that crate's business.
    fn assert_allowed_crate_modules(relative: &str, allowed: &[&str]) {
        if relative.starts_with("crates/") && !relative.starts_with("crates/krusty-compiler/") {
            assert_allowed_external_crate_modules_in_file(&source_path(relative), allowed);
        } else {
            assert_allowed_crate_modules_in_file(&source_path(relative), allowed);
        }
    }

    fn assert_allowed_crate_modules_in_tree(relative: &str, allowed: &[&str]) {
        for path in rust_files_under(relative) {
            assert_allowed_crate_modules_in_file(&path, allowed);
        }
    }

    fn assert_allowed_external_crate_modules_in_tree(relative: &str, allowed: &[&str]) {
        for path in rust_files_under(relative) {
            assert_allowed_external_crate_modules_in_file(&path, allowed);
        }
    }

    fn assert_allowed_crate_modules_in_file(path: &Path, allowed: &[&str]) {
        if is_test_only_module_source(path) {
            return;
        }
        let text = fs::read_to_string(path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
        // `fx_hash` is the standard hash map and set with a fixed hasher, `archive` opens a zip
        // file, and `worker_cells` is interior mutability threads can share: using any of them is
        // no more a dependency on another compiler layer than using `std::collections`, the `zip`
        // crate or `std::cell` is. `trace` is the diagnostics facility every layer reports
        // through, so a phase stopwatch from it is no layer dependency either.
        let allowed: BTreeSet<_> = allowed
            .iter()
            .copied()
            .chain(["fx_hash", "archive", "worker_cells", "trace"])
            .collect();
        let actual = crate_modules(&text);
        let offenders: Vec<_> = actual
            .iter()
            .filter(|module| !allowed.contains(module.as_str()))
            .map(String::as_str)
            .collect();
        assert!(
            offenders.is_empty(),
            "{} uses crate modules outside its dependency budget: {}",
            path.display(),
            offenders.join(", ")
        );
    }

    fn assert_allowed_external_crate_modules_in_file(path: &Path, allowed: &[&str]) {
        if is_test_only_module_source(path) {
            return;
        }
        let text = fs::read_to_string(path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
        // As in `assert_allowed_crate_modules_in_file`: `fx_hash` and `archive` are leaf modules.
        let allowed: BTreeSet<_> = allowed
            .iter()
            .copied()
            .chain(["fx_hash", "archive"])
            .collect();
        let actual = external_crate_modules(&text);
        let offenders: Vec<_> = actual
            .iter()
            .filter(|module| !allowed.contains(module.as_str()))
            .map(String::as_str)
            .collect();
        assert!(
            offenders.is_empty(),
            "{} uses external crate modules outside its dependency budget: {}",
            path.display(),
            offenders.join(", ")
        );
    }

    fn crate_modules(text: &str) -> BTreeSet<String> {
        modules_for_roots(text, &["crate", env!("CARGO_PKG_NAME")])
    }

    fn external_crate_modules(text: &str) -> BTreeSet<String> {
        modules_for_roots(text, &[env!("CARGO_PKG_NAME")])
    }

    fn backend_resolver_uses(text: &str) -> Vec<&'static str> {
        backend_resolver_uses_with_provider_namespace(text, false)
    }

    fn backend_resolver_uses_with_provider_namespace(
        text: &str,
        allow_namespace: bool,
    ) -> Vec<&'static str> {
        let file =
            syn::parse_file(text).unwrap_or_else(|err| panic!("failed to parse Rust: {err}"));
        let mut visitor = BackendResolverVisitor {
            allow_symbol_resolver_namespace: allow_namespace,
            ..BackendResolverVisitor::default()
        };
        syn::visit::visit_file(&mut visitor, &file);
        ["SymbolResolver", "symbol_resolver::", "resolve_symbol("]
            .into_iter()
            .filter(|forbidden| visitor.found.contains(forbidden))
            .collect()
    }

    #[derive(Default)]
    struct BackendResolverVisitor {
        found: BTreeSet<&'static str>,
        allow_symbol_resolver_namespace: bool,
    }

    impl BackendResolverVisitor {
        fn check_ident(&mut self, ident: &str) {
            match ident {
                "SymbolResolver" => {
                    self.found.insert("SymbolResolver");
                }
                "symbol_resolver" => {
                    if !self.allow_symbol_resolver_namespace {
                        self.found.insert("symbol_resolver::");
                    }
                }
                "resolve_symbol" => {
                    self.found.insert("resolve_symbol(");
                }
                _ => {}
            }
        }

        fn check_path(&mut self, path: &syn::Path) {
            for segment in &path.segments {
                self.check_ident(&segment.ident.to_string());
            }
        }
    }

    impl<'ast> syn::visit::Visit<'ast> for BackendResolverVisitor {
        fn visit_item(&mut self, item: &'ast syn::Item) {
            if !has_cfg_test(item_attrs(item)) {
                syn::visit::visit_item(self, item);
            }
        }

        fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
            if !has_cfg_test(impl_item_attrs(item)) {
                syn::visit::visit_impl_item(self, item);
            }
        }

        fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
            if !has_cfg_test(trait_item_attrs(item)) {
                syn::visit::visit_trait_item(self, item);
            }
        }

        fn visit_foreign_item(&mut self, item: &'ast syn::ForeignItem) {
            if !has_cfg_test(foreign_item_attrs(item)) {
                syn::visit::visit_foreign_item(self, item);
            }
        }

        fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
            let attrs = match stmt {
                syn::Stmt::Local(local) => Some(local.attrs.as_slice()),
                syn::Stmt::Macro(statement) => Some(statement.attrs.as_slice()),
                syn::Stmt::Item(_) | syn::Stmt::Expr(_, _) => None,
            };
            if !attrs.is_some_and(has_cfg_test) {
                syn::visit::visit_stmt(self, stmt);
            }
        }

        fn visit_path(&mut self, path: &'ast syn::Path) {
            self.check_path(path);
            syn::visit::visit_path(self, path);
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.check_ident(&call.method.to_string());
            syn::visit::visit_expr_method_call(self, call);
        }

        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let parser = |input: syn::parse::ParseStream| scan_macro_tokens(input, self);
            parser
                .parse2(mac.tokens.clone())
                .expect("macro token tree is scannable");
        }

        fn visit_use_tree(&mut self, tree: &'ast syn::UseTree) {
            match tree {
                syn::UseTree::Path(path) => self.check_ident(&path.ident.to_string()),
                syn::UseTree::Name(name) => self.check_ident(&name.ident.to_string()),
                syn::UseTree::Rename(rename) => {
                    self.check_ident(&rename.ident.to_string());
                    self.check_ident(&rename.rename.to_string());
                }
                syn::UseTree::Group(_) | syn::UseTree::Glob(_) => {}
            }
            syn::visit::visit_use_tree(self, tree);
        }
    }

    fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
        match item {
            syn::Item::Const(item) => &item.attrs,
            syn::Item::Enum(item) => &item.attrs,
            syn::Item::ExternCrate(item) => &item.attrs,
            syn::Item::Fn(item) => &item.attrs,
            syn::Item::ForeignMod(item) => &item.attrs,
            syn::Item::Impl(item) => &item.attrs,
            syn::Item::Macro(item) => &item.attrs,
            syn::Item::Mod(item) => &item.attrs,
            syn::Item::Static(item) => &item.attrs,
            syn::Item::Struct(item) => &item.attrs,
            syn::Item::Trait(item) => &item.attrs,
            syn::Item::TraitAlias(item) => &item.attrs,
            syn::Item::Type(item) => &item.attrs,
            syn::Item::Union(item) => &item.attrs,
            syn::Item::Use(item) => &item.attrs,
            _ => &[],
        }
    }

    /// An out-of-line module source has no attributes of its own. Prove its test-only parent
    /// declaration, including explicit paths that cross extra directories, before excluding it.
    fn is_test_only_module_source(path: &Path) -> bool {
        test_only_module_source(path, &mut BTreeSet::new())
    }

    fn test_only_module_source(path: &Path, visiting: &mut BTreeSet<PathBuf>) -> bool {
        let key = normalize_source_path(path);
        if !visiting.insert(key.clone()) {
            return false;
        }
        let result = module_source_has_only_test_parents(path, visiting);
        visiting.remove(&key);
        result
    }

    fn module_source_has_only_test_parents(path: &Path, visiting: &mut BTreeSet<PathBuf>) -> bool {
        let (module_name, containing_dir) =
            if path.file_name().and_then(|name| name.to_str()) == Some("mod.rs") {
                let Some(module_dir) = path.parent() else {
                    return false;
                };
                (
                    module_dir.file_name().and_then(|name| name.to_str()),
                    module_dir.parent(),
                )
            } else {
                (
                    path.file_stem().and_then(|name| name.to_str()),
                    path.parent(),
                )
            };
        let (Some(module_name), Some(containing_dir)) = (module_name, containing_dir) else {
            return false;
        };
        let mut parent_candidates = Vec::new();
        for directory in containing_dir.ancestors() {
            let Some(name) = directory.file_name().and_then(|name| name.to_str()) else {
                break;
            };
            if name == "src" {
                parent_candidates.push(directory.join("lib.rs"));
                parent_candidates.push(directory.join("main.rs"));
                break;
            }
            if let Some(parent) = directory.parent() {
                parent_candidates.push(parent.join(format!("{name}.rs")));
            }
            parent_candidates.push(directory.join("mod.rs"));
        }
        let mut matched_declaration = false;
        for parent in parent_candidates {
            if parent == path {
                continue;
            }
            let Ok(source) = fs::read_to_string(&parent) else {
                continue;
            };
            let Some(test_only) = external_module_test_cfg(&source, &parent, module_name, path)
            else {
                continue;
            };
            matched_declaration = true;
            if !test_only && !test_only_module_source(&parent, visiting) {
                return false;
            }
        }
        matched_declaration
    }

    fn external_module_is_test_only(
        source: &str,
        parent_file: &Path,
        name: &str,
        child_file: &Path,
    ) -> bool {
        external_module_test_cfg(source, parent_file, name, child_file).unwrap_or(false)
    }

    fn external_module_test_cfg(
        source: &str,
        parent_file: &Path,
        name: &str,
        child_file: &Path,
    ) -> Option<bool> {
        let file = syn::parse_file(source)
            .unwrap_or_else(|err| panic!("failed to parse Rust module declarations: {err}"));
        let mut matched = false;
        let mut test_only = true;
        for item in &file.items {
            let syn::Item::Mod(module) = item else {
                continue;
            };
            if module.ident == name
                && module.content.is_none()
                && module_source_matches(parent_file, module, child_file)
            {
                matched = true;
                test_only &= has_cfg_test(&module.attrs);
            }
        }
        matched.then_some(test_only)
    }

    fn module_source_matches(parent_file: &Path, module: &syn::ItemMod, child_file: &Path) -> bool {
        let parent_dir = parent_file.parent().unwrap_or(parent_file);
        let parent_filename = parent_file.file_name().and_then(|name| name.to_str());
        let parent_module_dir = if matches!(parent_filename, Some("mod.rs" | "lib.rs" | "main.rs"))
        {
            parent_dir.to_path_buf()
        } else {
            parent_dir.join(parent_file.file_stem().unwrap_or_default())
        };
        let explicit_paths: Vec<_> = module
            .attrs
            .iter()
            .filter_map(|attribute| match &attribute.meta {
                syn::Meta::NameValue(value) if value.path.is_ident("path") => {
                    let syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(path),
                        ..
                    }) = &value.value
                    else {
                        return None;
                    };
                    Some(path.value())
                }
                _ => None,
            })
            .collect();
        if module.attrs.iter().any(|attribute| {
            matches!(&attribute.meta, syn::Meta::List(list) if list.path.is_ident("cfg_attr"))
        }) {
            return false;
        }
        if let Some(explicit) = explicit_paths.first() {
            return explicit_paths.len() == 1
                && same_source_path(&parent_dir.join(explicit), child_file);
        }
        let name = module.ident.to_string();
        [
            parent_module_dir.join(format!("{name}.rs")),
            parent_module_dir.join(&name).join("mod.rs"),
        ]
        .iter()
        .any(|expected| same_source_path(expected, child_file))
    }

    fn same_source_path(left: &Path, right: &Path) -> bool {
        normalize_source_path(left) == normalize_source_path(right)
    }

    fn normalize_source_path(path: &Path) -> PathBuf {
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                component => normalized.push(component.as_os_str()),
            }
        }
        normalized
    }

    fn impl_item_attrs(item: &syn::ImplItem) -> &[syn::Attribute] {
        match item {
            syn::ImplItem::Const(item) => &item.attrs,
            syn::ImplItem::Fn(item) => &item.attrs,
            syn::ImplItem::Macro(item) => &item.attrs,
            syn::ImplItem::Type(item) => &item.attrs,
            _ => &[],
        }
    }

    fn trait_item_attrs(item: &syn::TraitItem) -> &[syn::Attribute] {
        match item {
            syn::TraitItem::Const(item) => &item.attrs,
            syn::TraitItem::Fn(item) => &item.attrs,
            syn::TraitItem::Macro(item) => &item.attrs,
            syn::TraitItem::Type(item) => &item.attrs,
            _ => &[],
        }
    }

    fn foreign_item_attrs(item: &syn::ForeignItem) -> &[syn::Attribute] {
        match item {
            syn::ForeignItem::Fn(item) => &item.attrs,
            syn::ForeignItem::Static(item) => &item.attrs,
            syn::ForeignItem::Type(item) => &item.attrs,
            syn::ForeignItem::Macro(item) => &item.attrs,
            _ => &[],
        }
    }

    fn scan_macro_tokens(
        input: syn::parse::ParseStream<'_>,
        visitor: &mut BackendResolverVisitor,
    ) -> syn::Result<()> {
        while !input.is_empty() {
            if input.peek(syn::Ident) {
                let ident: syn::Ident = input.parse()?;
                visitor.check_ident(&ident.to_string());
            } else if input.peek(syn::Lit) {
                let _: syn::Lit = input.parse()?;
            } else if input.peek(syn::token::Paren) {
                let content;
                syn::parenthesized!(content in input);
                scan_macro_tokens(&content, visitor)?;
            } else if input.peek(syn::token::Brace) {
                let content;
                syn::braced!(content in input);
                scan_macro_tokens(&content, visitor)?;
            } else if input.peek(syn::token::Bracket) {
                let content;
                syn::bracketed!(content in input);
                scan_macro_tokens(&content, visitor)?;
            } else {
                input.step(|cursor| {
                    cursor
                        .token_tree()
                        .map(|(_, next)| ((), next))
                        .ok_or_else(|| cursor.error("expected a macro token"))
                })?;
            }
        }
        Ok(())
    }

    fn modules_for_roots(text: &str, roots: &[&str]) -> BTreeSet<String> {
        let file =
            syn::parse_file(text).unwrap_or_else(|err| panic!("failed to parse Rust: {err}"));
        let mut modules = BTreeSet::new();
        let mut visitor = CrateDependencyVisitor {
            modules: &mut modules,
            roots,
        };
        syn::visit::visit_file(&mut visitor, &file);
        modules
    }

    struct CrateDependencyVisitor<'a> {
        modules: &'a mut BTreeSet<String>,
        roots: &'a [&'a str],
    }

    impl<'ast> syn::visit::Visit<'ast> for CrateDependencyVisitor<'_> {
        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            if has_cfg_test(&item.attrs) {
                return;
            }
            syn::visit::visit_item_mod(self, item);
        }

        fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
            collect_use_tree(&item.tree, &mut Vec::new(), self.modules, self.roots);
        }

        fn visit_path(&mut self, path: &'ast syn::Path) {
            collect_path_module(path, self.modules, self.roots);
            syn::visit::visit_path(self, path);
        }
    }

    /// The tracing macro is not a dependency in the sense these budgets are about.
    ///
    /// A budget says which parts of the compiler a file may KNOW about — which layer's concepts it
    /// is allowed to reason in. `trace_compiler!` carries no concepts: it is off by default, where
    /// it compiles to nothing at all, and `CLAUDE.md` names it as THE way to emit diagnostics from
    /// compiler code. Counting it would mean every file that ever traces has to widen its budget to
    /// say so, which tells a reader nothing and makes the real entries harder to see.
    const CROSS_CUTTING: &[&str] = &["trace_compiler"];

    fn collect_path_module(path: &syn::Path, modules: &mut BTreeSet<String>, roots: &[&str]) {
        let mut segments = path.segments.iter();
        if segments
            .next()
            .is_some_and(|segment| is_crate_root(segment, roots))
        {
            if let Some(module) = segments.next() {
                let module = module.ident.to_string();
                if !CROSS_CUTTING.contains(&module.as_str()) {
                    modules.insert(module);
                }
            }
        }
    }

    fn collect_use_tree(
        tree: &syn::UseTree,
        prefix: &mut Vec<String>,
        modules: &mut BTreeSet<String>,
        roots: &[&str],
    ) {
        match tree {
            syn::UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                collect_prefixed_module(prefix, modules, roots);
                collect_use_tree(&path.tree, prefix, modules, roots);
                prefix.pop();
            }
            syn::UseTree::Name(name) => collect_terminal_use(&name.ident, prefix, modules, roots),
            syn::UseTree::Rename(rename) => {
                collect_terminal_use(&rename.ident, prefix, modules, roots)
            }
            syn::UseTree::Glob(_) => collect_prefixed_module(prefix, modules, roots),
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    collect_use_tree(item, prefix, modules, roots);
                }
            }
        }
    }

    fn collect_terminal_use(
        ident: &syn::Ident,
        prefix: &[String],
        modules: &mut BTreeSet<String>,
        roots: &[&str],
    ) {
        if prefix
            .first()
            .is_some_and(|segment| is_crate_root_name(segment, roots))
        {
            if let Some(module) = prefix.get(1) {
                modules.insert(module.clone());
            } else if !is_crate_root_name(&ident.to_string(), roots) {
                modules.insert(ident.to_string());
            }
        }
    }

    fn collect_prefixed_module(prefix: &[String], modules: &mut BTreeSet<String>, roots: &[&str]) {
        if prefix
            .first()
            .is_some_and(|segment| is_crate_root_name(segment, roots))
        {
            if let Some(module) = prefix.get(1) {
                modules.insert(module.clone());
            }
        }
    }

    fn is_crate_root(segment: &syn::PathSegment, roots: &[&str]) -> bool {
        is_crate_root_name(&segment.ident.to_string(), roots)
    }

    fn is_crate_root_name(segment: &str, roots: &[&str]) -> bool {
        roots.contains(&segment)
    }

    fn has_cfg_test(attrs: &[syn::Attribute]) -> bool {
        attrs
            .iter()
            .any(|attr| attr.path().is_ident("cfg") && cfg_is_false_without_test(&attr.meta))
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum CfgValue {
        True,
        False,
        Unknown,
    }

    fn cfg_is_false_without_test(meta: &syn::Meta) -> bool {
        match meta {
            syn::Meta::List(list) if list.path.is_ident("cfg") => {
                let nested =
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
                nested.parse2(list.tokens.clone()).is_ok_and(|metas| {
                    combine_cfg_values(metas.iter().map(cfg_value), true) == CfgValue::False
                })
            }
            _ => false,
        }
    }

    fn cfg_value(meta: &syn::Meta) -> CfgValue {
        match meta {
            syn::Meta::Path(path) if path.is_ident("test") => CfgValue::False,
            syn::Meta::Path(_) | syn::Meta::NameValue(_) => CfgValue::Unknown,
            syn::Meta::List(list) => {
                let nested =
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
                let Ok(metas) = nested.parse2(list.tokens.clone()) else {
                    return CfgValue::Unknown;
                };
                match list.path.get_ident().map(ToString::to_string).as_deref() {
                    Some("all") => combine_cfg_values(metas.iter().map(cfg_value), true),
                    Some("any") => combine_cfg_values(metas.iter().map(cfg_value), false),
                    Some("not") if metas.len() == 1 => match cfg_value(&metas[0]) {
                        CfgValue::True => CfgValue::False,
                        CfgValue::False => CfgValue::True,
                        CfgValue::Unknown => CfgValue::Unknown,
                    },
                    _ => CfgValue::Unknown,
                }
            }
        }
    }

    fn combine_cfg_values(values: impl Iterator<Item = CfgValue>, all: bool) -> CfgValue {
        let values: Vec<_> = values.collect();
        if all {
            if values.contains(&CfgValue::False) {
                CfgValue::False
            } else if values.iter().all(|value| *value == CfgValue::True) {
                CfgValue::True
            } else {
                CfgValue::Unknown
            }
        } else if values.contains(&CfgValue::True) {
            CfgValue::True
        } else if values.iter().all(|value| *value == CfgValue::False) {
            CfgValue::False
        } else {
            CfgValue::Unknown
        }
    }

    /// The JVM backend's sources: the class-file layer in `src/jvm` and the IR emission in the
    /// `krusty-jvm` crate.
    fn jvm_backend_files() -> Vec<PathBuf> {
        let mut files = rust_files_under("src/jvm");
        // Its command-line tools and the tests that drive the whole pipeline are outside the budget.
        let tools = source_path("crates/krusty-jvm/src/bin");
        let pipeline_tests = source_path("crates/krusty-jvm/src/tests");
        files.extend(
            rust_files_under("crates/krusty-jvm/src")
                .into_iter()
                .filter(|path| {
                    !path.starts_with(&tools)
                        && !path.starts_with(&pipeline_tests)
                        && *path != source_path("crates/krusty-jvm/src/tests.rs")
                }),
        );
        files
    }

    fn rust_files_under(relative: &str) -> Vec<PathBuf> {
        let root = source_path(relative);
        let mut files = Vec::new();
        collect_rust_files(&root, &mut files);
        files
    }

    fn collect_rust_files(path: &Path, files: &mut Vec<PathBuf>) {
        let entries = fs::read_dir(path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
        for entry in entries {
            let path = entry
                .unwrap_or_else(|err| panic!("failed to read directory entry: {err}"))
                .path();
            if path.is_dir() {
                collect_rust_files(&path, files);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }

    fn source_path(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
    }
}
