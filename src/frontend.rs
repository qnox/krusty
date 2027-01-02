//! Frontend entry points.
//!
//! Source analysis: lexing, parsing, signature collection, and checking.

use crate::ast::File;
use crate::compilation_target::CompilationTarget;
use crate::diag::{DiagSink, Severity, Span};
use crate::features::{LangFeatures, Session};
pub use crate::fir::DeclarationId as FrontendDeclarationId;
pub use crate::lexer::{NameToken as FrontendNameToken, NameTokenKind as FrontendNameTokenKind};
pub(crate) use crate::libraries::SemanticPlatform as FrontendPlatform;
use crate::libraries::{EmptySymbolSource, SemanticPlatform};
use crate::plugins::registry::NativePlugins;
use crate::script_definitions::ScriptDefinition;

mod census;
mod declaration_outline;
mod diagnostic_recovery;
mod explicit_api;
mod external_modifier_targets;
pub(crate) mod header_mode;
mod header_validation;
mod inline_preparation;
mod library_classifiers;
mod literal_spacing;
mod local_class_names;
pub(crate) use local_class_names::{
    settle_generated_class_names, NameReadReceiver, ReferenceNameRead, ResolvedNamingFacts,
    SettledGeneratedClassNames,
};
mod context_parameter_modifiers;
mod local_function_names;
mod modifier_containing_declarations;
mod modifier_pairs;
mod modifier_targets;
mod nested_classifier_containers;
mod no_expect_for_actual;
pub(crate) mod pass_two;
mod plugin_declarations;
mod published_declarations;
mod published_overrides;
mod reserved_declaration_names;
mod type_alias_annotation_defaults;
mod underscore_type_usage;
pub use declaration_outline::{DeclarationOutline, OutlineKind, OutlineNode};
pub use published_overrides::OverriddenMember;
mod retained_syntax;
#[cfg(test)]
pub(crate) use crate::resolve::collect_signatures;
pub use crate::resolve::ClassFlags as FrontendClassFlags;
pub(crate) use crate::resolve::ClassSig as FrontendClassSig;
pub(crate) use crate::resolve::DeclaredPropertySig as FrontendDeclaredPropertySig;
pub use crate::resolve::ExtPropSig as FrontendExtPropSig;
pub(crate) use crate::resolve::Signature;
pub use crate::resolve::SymbolTable as FrontendSymbols;
pub use crate::resolve::TypeInfo as FrontendTypeInfo;
pub use crate::resolve::{
    AnonymousObjectCapture, AnonymousObjectCaptureSource, CompoundAssignmentTarget,
    SourceConstructorMatcher,
};
/// Types carried by the public source-set analysis signatures, re-exported here so process
/// adapters do not have to reach through the frontend boundary into source classification.
pub use crate::source::{SourceInput, SourceKind};
pub use crate::spelling::{
    DeclaredSpellings as FrontendDeclaredSpellings, Spelled as FrontendSpelled,
};
pub use census::{check_frontend_only, FrontendCensus, FrontendFailure, FrontendStage};
pub(crate) use diagnostic_recovery::recover_pass_two_diagnostics;

/// Analysis result for a jointly compiled source set.
///
/// Inspection-oriented entry points retain `files`/`types`. Emission-oriented analysis deliberately
/// returns those vectors empty after inline FIR preparation; Pass 2 reparses through
/// `reparse_sources` and never observes the Pass-1 arenas.
pub struct SourceSetAnalysis {
    /// The platform whose rules the source set was checked under.
    pub target: CompilationTarget,
    pub files: Vec<File>,
    pub symbols: FrontendSymbols,
    pub types: Vec<Option<FrontendTypeInfo>>,
    /// Wall time spent parsing the sources the first time, before header collection and checking.
    /// A later reparse of a file's bodies is checking work and is not included.
    pub parse_time: std::time::Duration,
    parse_errors: Vec<bool>,
    pub(crate) reparse_sources: ReparseSources,
    pub(crate) streamed: Option<StreamedPassState>,
}

impl SourceSetAnalysis {
    /// The classifier that declares the member function `declaration` and the function's index
    /// among the classifier's written functions (`ClassDecl::methods`), or `None` when
    /// `declaration` is no member function this analysis published.
    pub fn member_function_slot(
        &self,
        declaration: FrontendDeclarationId,
    ) -> Option<(FrontendDeclarationId, u32)> {
        let anchor = self
            .streamed
            .as_ref()?
            .module
            .index()
            .declaration_anchor(declaration)?;
        if anchor.kind != crate::fir::DeclarationKind::Function {
            return None;
        }
        Some((anchor.owner?, anchor.sibling))
    }

    /// The finalized Pass-1 signature of the declaration named `name`, for backend tests that
    /// check what Pass 1 published before Pass 2 runs. `None` when Pass 1 did not finalize or no
    /// declaration of that name has a signature.
    #[cfg(any(test, feature = "test-support"))]
    pub fn finalized_signature(&self, name: &str) -> Option<&crate::fir::ResolvedSignature> {
        let index = self.streamed.as_ref()?.module.index();
        (0..index.declaration_count())
            .map(|raw| crate::fir::DeclarationId::from_raw(raw as u32))
            .find_map(|declaration| {
                (index.declaration_name(declaration) == Some(name))
                    .then(|| index.signature(declaration))
                    .flatten()
            })
    }

    /// Whether the compiler generated `declaration`, as it does a data class's `copy`.
    pub fn is_compiler_generated(&self, declaration: FrontendDeclarationId) -> bool {
        self.streamed
            .as_ref()
            .and_then(|streamed| streamed.module.index().declaration_header(declaration))
            .is_some_and(|header| {
                header
                    .flags
                    .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
            })
    }
}

/// Production result after Pass 1 has been consumed.
///
/// Unlike [`SourceSetAnalysis`], this type has no slot for parsed files, AST-keyed type tables, or
/// the Pass-1 signature graph.  A successful value owns only the external semantic platform, the
/// finalized FIR module, and the source text that the driver will sequentially reparse in Pass 2.
pub struct StreamingSourceSetAnalysis {
    /// The platform whose rules the source set was checked under; only a backend for the same
    /// platform may consume it.
    pub(crate) target: CompilationTarget,
    pub(crate) symbols: crate::resolve::PassTwoSymbols,
    pub(crate) reparse_sources: ReparseSources,
    pub(crate) streamed: Option<StreamedPassState>,
}

impl StreamingSourceSetAnalysis {
    /// The compilation this analysis belongs to.
    pub fn session(&self) -> &Session {
        self.reparse_sources.session()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl StreamingSourceSetAnalysis {
    /// Select one written file-level function for an owned backend fixture. Selection happens
    /// here, while finalized declaration headers are available; emission receives only its id.
    pub fn fixture_function(
        &self,
        source: u32,
        name: &str,
    ) -> Result<crate::fir::CallableId, &'static str> {
        let index = self
            .streamed
            .as_ref()
            .ok_or("missing checked fixture module")?
            .module
            .index();
        let mut selected = None;
        for raw in 0..index.declaration_count() {
            let declaration = crate::fir::DeclarationId::from_raw(raw as u32);
            let Some(anchor) = index.declaration_anchor(declaration) else {
                continue;
            };
            if anchor.source.raw() != source
                || anchor.owner.is_some()
                || anchor.kind != crate::fir::DeclarationKind::Function
                || index.declaration_name(declaration) != Some(name)
            {
                continue;
            }
            let callable = index
                .callable_for_declaration(declaration)
                .ok_or("fixture function has no finalized callable")?
                .id;
            if selected.replace(callable).is_some() {
                return Err("ambiguous fixture function");
            }
        }
        selected.ok_or("missing fixture function")
    }
}

impl From<SourceSetAnalysis> for StreamingSourceSetAnalysis {
    fn from(analysis: SourceSetAnalysis) -> Self {
        let SourceSetAnalysis {
            target,
            files,
            symbols,
            types,
            parse_time: _,
            parse_errors,
            reparse_sources,
            streamed,
        } = analysis;
        drop(files);
        drop(types);
        drop(parse_errors);
        let symbols = symbols.into_pass_two_symbols(target);
        Self {
            target,
            symbols,
            reparse_sources,
            streamed,
        }
    }
}

/// Owned source input used only to materialize one active Pass-2 file. It is compilation
/// orchestration state, not part of [`crate::fir::FrontendModule`], and cannot retain an AST.
pub(crate) struct ReparseSource {
    kind: SourceKind,
    is_common: bool,
    fragment: Option<crate::source::SourceFragment>,
    text: Box<str>,
    /// The file name without its extension. A script class is named after it.
    file_stem: Option<Box<str>>,
    /// The definition a script compiles against; `None` for any other source.
    script_definition: Option<ScriptDefinition>,
    #[cfg(test)]
    parse_count: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    released_before_collection: bool,
}

/// The sources Pass 2 reparses, with the session they compile in. A source's own directives are
/// applied when it is reparsed, so no source holds a copy of the module's features.
pub(crate) struct ReparseSources {
    session: Session,
    sources: Vec<ReparseSource>,
}

impl ReparseSources {
    pub(crate) fn new(session: Session) -> Self {
        ReparseSources {
            session,
            sources: Vec::new(),
        }
    }

    /// The compilation these sources belong to.
    pub(crate) fn session(&self) -> &Session {
        &self.session
    }

    /// The module's features, before any source's directives.
    pub(crate) fn features(&self) -> &LangFeatures {
        self.session.features()
    }
}

impl std::ops::Deref for ReparseSources {
    type Target = [ReparseSource];

    fn deref(&self) -> &[ReparseSource] {
        &self.sources
    }
}

impl ReparseSource {
    pub(crate) fn visit_declaration_units(
        &self,
        module_features: &LangFeatures,
        diags: &mut DiagSink,
        mut visit: impl FnMut(File, &mut DiagSink),
    ) {
        assert_ne!(
            self.kind,
            SourceKind::Java,
            "production declaration-unit streaming accepts Kotlin sources only"
        );
        #[cfg(test)]
        self.parse_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.kind == SourceKind::KotlinScript {
            // A script is one declaration: its script class.
            let features = module_features.for_source(&self.text);
            let definition = self
                .script_definition
                .as_ref()
                .expect("a script source keeps its script definition");
            let mut file = parse_script(
                &self.text,
                self.file_stem.as_deref(),
                definition,
                &features,
                diags,
            );
            file.is_common = self.is_common;
            file.fragment = self.fragment;
            record_local_class_name_provenance(&mut file);
            visit(file, diags);
            return;
        }
        let tokens = crate::lexer::lex(&self.text, diags);
        let mut local_name_counters = LocalNameCounters::default();
        crate::parser::visit_declaration_units_with_features(
            &self.text,
            &tokens,
            diags,
            &module_features.for_source(&self.text),
            |mut file, diags| {
                file.is_common = self.is_common;
                file.fragment = self.fragment;
                record_local_class_name_provenance_with_counters(
                    &mut file,
                    &mut local_name_counters,
                );
                visit(file, diags);
            },
        );
    }

    /// The file's whole text.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn is_common(&self) -> bool {
        self.is_common
    }

    pub(crate) fn is_java(&self) -> bool {
        self.kind == SourceKind::Java
    }

    pub(crate) fn source_line_count(&self) -> u32 {
        crate::diag::line_breaks::line_count(&self.text)
    }

    /// Run the ordinary checker during Pass 2 when Pass 1 published only a partial semantic index.
    /// Invalid modules never enter FIR/lowering, but Kotlin still requires diagnostics from every
    /// independently checkable body. This is still the second source parse and the transient file
    /// drops before the next source. Stable declaration inventory binds each fresh parser unit; no
    /// Pass-1 parser coordinate or signature graph survives. Java bodies remain owned by javac.
    pub(crate) fn visit_diagnostic_units(
        &self,
        module_features: &LangFeatures,
        diags: &mut DiagSink,
        visit: impl FnMut(File, &mut DiagSink),
    ) {
        match self.kind {
            // Invalid stable signatures cannot enter checked FIR, but ordinary Kotlin declarations
            // still recover diagnostics through the same bounded Pass-2 parser used by successful
            // modules. Keeping the whole reparsed file alive here would make error recovery a hidden
            // non-streaming architecture.
            SourceKind::Kotlin | SourceKind::KotlinScript => {
                self.visit_declaration_units(module_features, diags, visit)
            }
            SourceKind::Java => {}
        }
    }

    #[cfg(test)]
    fn parse_count(&self) -> usize {
        self.parse_count.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(test)]
    fn released_before_collection(&self) -> bool {
        self.released_before_collection
    }
}

/// Connected stable-identity product of Pass 1. It is kept beside the legacy AST result only while
/// callers migrate; none of its fields can retain syntax or a temporary signature graph.
pub(crate) struct StreamedPassState {
    pub module: crate::fir::FrontendModule,
    pub diagnostic_recovery: bool,
}

fn diagnostic_streamed_state(
    mut index: crate::fir::ResolvedModuleIndex,
    sources: crate::fir::SourceMap,
) -> StreamedPassState {
    index.release_source_coordinates();
    assert!(
        !index.retains_source_coordinates(),
        "diagnostic Pass 2 must not retain Pass-1 source coordinates"
    );
    StreamedPassState {
        module: crate::fir::FrontendModule::new(
            index,
            crate::fir::InlineBodyStore::default(),
            crate::fir::DefaultArgumentStore::default(),
            sources,
        ),
        diagnostic_recovery: true,
    }
}

#[cfg(any(test, feature = "test-support"))]
impl StreamedPassState {
    /// Same-parse adapter for focused FIR unit tests. Production discovers bodies only inside the
    /// bounded Pass-2 callback; tests that intentionally retain a whole AST can enumerate that live
    /// syntax without recreating the removed cross-pass body queue.
    pub(crate) fn ordinary_body_work(
        &self,
        file: &File,
        source: crate::fir::SourceFileId,
    ) -> Vec<crate::fir::BodyWorkItem> {
        let mut cursor = crate::fir::ActiveSourceCursor::new(source, self.module.index());
        let active = cursor
            .bind_next(file, source, self.module.index())
            .expect("test AST must bind to the stable declaration stream");
        assert!(cursor.is_finished(), "test AST must consume every header");
        active
            .ordinary_body_work(file, source, self.module.index())
            .expect("test AST bodies must bind to stable declarations")
    }
}

/// Publish expect-owned default presence on surviving actual headers and return the stable
/// provider→target work. Matched expect syntax remains in the active Pass-1 parser stream only
/// until those defaults become checked FIR; compact-header exclusion keeps it out of signatures.
struct ActualizedHeaders {
    actualized_declarations: Vec<crate::fir::ActualizedDeclarationPair>,
    /// Top-level `expect` declarations an `actual` replaced. Their subtrees are excluded.
    matched: crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    /// Top-level `expect` classifiers an `actual typealias` actualized, each with that alias's
    /// declaration. A common source types them as their own classifiers, so their subtrees stay in
    /// the inventory.
    aliased: crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::DeclarationId>,
    /// Refined-fragment expect roots whose lexical declarations survive in the signature inventory.
    /// A common source sees the expect signature, and a source that sees the actual binds that
    /// declaration instead.
    common_expects: crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::DeclarationId>,
    /// Retained expect declarations, each with the source of its replacing declaration.
    replaced_expects: Vec<crate::source::ReplacedExpect>,
    alias_callables:
        crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::source::ActualizedAliasCallable>,
    /// The `actual` declarations that actualized something.
    targets: crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    /// Each `actual`, members included, and the source of the `expect` it stands for.
    expect_sources: Vec<crate::source::ExpectStandIn>,
    /// Expect-owned defaults, as stable provider→target work.
    defaults: Vec<crate::fir::DefaultArgumentProvider>,
    /// What matching found wrong between an `expect` and the implementation written for it.
    mismatches: crate::fir::ExpectActualMismatches,
}

fn actualize_headers_and_collect_inherited_defaults(
    headers: &mut crate::fir::StreamedHeaderModule,
    actualization: crate::fir::Actualization,
    fragmented: bool,
) -> ActualizedHeaders {
    let crate::fir::Actualization {
        pairs,
        alias_callables,
        mismatches,
        incompatible_classifiers,
        lexical_classifiers,
    } = actualization;
    let matched = pairs
        .iter()
        .chain(&incompatible_classifiers)
        .filter_map(|pair| {
            headers
                .declarations
                .anchor(pair.expect)
                .is_some_and(|anchor| anchor.owner.is_none())
                .then_some(pair.expect)
        })
        .collect();
    // The declarations that actualized something, which is the authority on whether an `actual`
    // found its `expect`: this matcher compares resolved type SHAPES and follows an
    // `actual typealias`, so it pairs `expect val S.tag: S` with `actual val String.tag: String`
    // where a name-and-arity key cannot.
    // Only a refined fragment hierarchy analyzes common sources as their own module.
    let aliased = pairs
        .iter()
        .filter(|_| fragmented)
        .filter(|pair| {
            headers
                .declarations
                .anchor(pair.expect)
                .is_some_and(|anchor| anchor.owner.is_none())
        })
        .filter(|pair| headers.type_alias_identity(pair.actual).is_some())
        .map(|pair| (pair.expect, pair.actual))
        .collect::<crate::fx_hash::HashMap<_, _>>();
    let common_expects = pairs
        .iter()
        .filter(|_| fragmented)
        .filter(|pair| {
            headers
                .declarations
                .anchor(pair.expect)
                .is_some_and(|anchor| anchor.owner.is_none())
                && headers.stub(pair.expect).is_some_and(|stub| {
                    matches!(
                        stub.kind,
                        crate::fir::DeclarationKind::Function
                            | crate::fir::DeclarationKind::Property
                    ) || lexical_classifiers.contains(&pair.expect)
                })
        })
        .filter(|pair| !aliased.contains_key(&pair.expect))
        .map(|pair| (pair.expect, pair.actual))
        .collect::<crate::fx_hash::HashMap<_, _>>();
    let belongs_to_retained_expect = |expect| {
        std::iter::successors(Some(expect), |&declaration| {
            headers.declarations.anchor(declaration)?.owner
        })
        .any(|declaration| {
            common_expects.contains_key(&declaration) || aliased.contains_key(&declaration)
        })
    };
    let replaced_expects = pairs
        .iter()
        .filter(|pair| belongs_to_retained_expect(pair.expect))
        .filter_map(
            |&crate::fir::ActualizedDeclarationPair { expect, actual }| {
                Some(crate::source::ReplacedExpect {
                    expect,
                    actual,
                    actual_source: headers.declarations.anchor(actual)?.source.raw(),
                })
            },
        )
        .collect();
    let actualized_targets = pairs.iter().map(|pair| pair.actual).collect();
    let expect_sources = pairs
        .iter()
        .filter(|pair| {
            !aliased.contains_key(&pair.expect) && !belongs_to_retained_expect(pair.expect)
        })
        .filter_map(|pair| {
            let anchor = headers.declarations.anchor(pair.expect)?;
            Some(crate::source::ExpectStandIn {
                actual: pair.actual,
                expect_source: anchor.source.raw(),
            })
        })
        .collect();
    let mut work = Vec::new();
    for &pair in &pairs {
        let Some(source_declaration) = headers.syntax.declaration(pair.expect) else {
            continue;
        };
        let source_parameters = match source_declaration.kind {
            crate::fir::HeaderDeclarationKind::Callable { parameters, .. }
            | crate::fir::HeaderDeclarationKind::Constructor { parameters, .. } => parameters,
            _ => continue,
        };
        let Some(target_declaration) = headers.syntax.declaration(pair.actual) else {
            continue;
        };
        let target_parameters = match target_declaration.kind {
            crate::fir::HeaderDeclarationKind::Callable { parameters, .. }
            | crate::fir::HeaderDeclarationKind::Constructor { parameters, .. } => parameters,
            _ => continue,
        };
        let expect_defaults = headers
            .syntax
            .parameters(source_parameters)
            .iter()
            .map(|parameter| parameter.flags.has_default())
            .collect::<Vec<_>>();
        let actual_defaults = headers
            .syntax
            .parameters(target_parameters)
            .iter()
            .map(|parameter| parameter.flags.has_default())
            .collect::<Vec<_>>();
        if expect_defaults.len() != actual_defaults.len()
            || !expect_defaults.iter().any(|default| *default)
        {
            continue;
        }
        let merged = expect_defaults
            .iter()
            .zip(&actual_defaults)
            .map(|(expect_default, actual_default)| *expect_default || *actual_default)
            .collect::<Vec<_>>();
        headers
            .syntax
            .set_parameter_defaults(target_parameters, &merged);

        if actual_defaults.iter().any(|default| *default) {
            work.push(crate::fir::DefaultArgumentProvider {
                target: pair.actual,
                provider: pair.actual,
                relation: crate::fir::DefaultArgumentRelation::SameDeclaration,
                parameters: actual_defaults.clone().into_boxed_slice(),
            });
        }
        let inherited = expect_defaults
            .iter()
            .zip(&actual_defaults)
            .map(|(expect_default, actual_default)| *expect_default && !*actual_default)
            .collect::<Vec<_>>();
        if inherited.iter().any(|default| *default) {
            work.push(crate::fir::DefaultArgumentProvider {
                target: pair.actual,
                provider: pair.expect,
                relation: crate::fir::DefaultArgumentRelation::ActualizedDeclaration,
                parameters: inherited.into_boxed_slice(),
            });
        }
    }
    // Keep matched expect syntax in the active Pass-1 parser stream. Compact-header exclusion is
    // already authoritative for signature collection, while inherited defaults still need their
    // provider declaration long enough to become checked target-owned FIR. Removing the parser
    // declaration here forced later code to recover it by `(file, TextRange)`.
    ActualizedHeaders {
        actualized_declarations: pairs,
        matched,
        aliased,
        common_expects,
        replaced_expects,
        alias_callables,
        targets: actualized_targets,
        expect_sources,
        defaults: work,
        mismatches,
    }
}

/// Reject every top-level expect subtree for which compact actualization found no platform root.
/// This is a source-set semantic check, not a consequence of whether a particular expect spelling
/// happens to have an executable body. Reporting it before exclusion also prevents body checking
/// or a backend from accidentally treating a body-less expect function as an abstract declaration.
///
/// `silent` suppresses the DIAGNOSTIC only, never the source rejection: once any `expect`
/// declaration carries a body the reference compiler never reaches actualization, so it says
/// nothing about a missing `actual` anywhere in the compilation — but the sources still must not
/// reach a backend that would read a body-less header as abstract.
struct UnmatchedExpectRoots<'a> {
    headers: &'a crate::fir::StreamedHeaderModule,
    matched: &'a crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    incompatible: &'a crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    symbols: &'a FrontendSymbols,
    session: &'a Session,
    sources: &'a [SourceInput<'a>],
    target: CompilationTarget,
    silent: bool,
}

fn report_unmatched_expect_roots(
    context: UnmatchedExpectRoots<'_>,
    rejected_sources: &mut [bool],
    diags: &mut DiagSink,
) {
    let UnmatchedExpectRoots {
        headers,
        matched,
        incompatible,
        symbols,
        session,
        sources,
        target,
        silent,
    } = context;
    let mut unmatched = headers
        .stubs
        .iter()
        .filter(|stub| {
            stub.flags.has(crate::fir::DeclarationFlags::EXPECT)
            && headers
                .declarations
                .anchor(stub.id)
                .is_some_and(|anchor| anchor.owner.is_none())
            && !matched.contains(&stub.id)
            // An implementation WAS written for this header and its input shapes disagree. The
            // reference compiler reports that on the implementation and says nothing here; naming
            // the header as unactualized as well reports one mismatch twice, from the side that
            // did not get it wrong.
            && !incompatible.contains(&stub.id)
            && !symbols.is_source_optional_expectation(stub.id)
        })
        .collect::<Vec<_>>();
    // The reference compiler reports a missing `actual` while actualizing IR, which matches every
    // top-level expect classifier of the module before it links any callable. So its ledger names
    // each unactualized classifier, in source order, before any unactualized function or property.
    unmatched.sort_by_key(|stub| stub.kind != crate::fir::DeclarationKind::Classifier);
    for stub in unmatched {
        let source = stub.source.raw() as usize;
        if let Some(rejected) = rejected_sources.get_mut(source) {
            *rejected = true;
        }
        if silent {
            continue;
        }
        diags.set_file(stub.source.raw());
        let name = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
            .unwrap_or("<anonymous>");
        // The reference compiler points at the `expect` KEYWORD, not at the declaration it
        // precedes. The header module recorded that keyword beside the flag that makes this stub an
        // expect at all, so there is nothing to search for and nothing to substitute: a stub
        // flagged `EXPECT` without one is a broken header product, and saying so is the only honest
        // answer — relocating the message to the declaration hides which position is wrong.
        let Some(&range) = headers.expect_keywords.get(&stub.id) else {
            diags.error(
                stub.range,
                format!(
                    "internal error: expect declaration {name} reached actualization with no \
                     recorded `expect` keyword"
                ),
            );
            continue;
        };
        let compilation_module = session.module_name();
        let declaration_module = sources
            .get(source)
            .and_then(|input| input.fragment)
            .and_then(crate::source::SourceFragment::name)
            .unwrap_or(compilation_module);
        let package = headers.sources.get(stub.source).map(|file| file.package);
        diags.error_named_kind(
            range,
            crate::diag::DiagnosticKind::Actualization,
            crate::diag::names::NO_ACTUAL_FOR_EXPECT,
            crate::diagnostic_wording::no_actual_for_expect(
                session.reference(),
                name,
                package,
                declaration_module,
                compilation_module,
                target,
            ),
        );
    }
}

fn signature_default_work(
    headers: &crate::fir::StreamedHeaderModule,
    inherited: &[crate::fir::DefaultArgumentProvider],
) -> Vec<crate::fir::DefaultArgumentProvider> {
    let inherited_declarations = inherited
        .iter()
        .flat_map(|work| [work.provider, work.target])
        .collect::<crate::fx_hash::HashSet<_>>();
    let mut work = headers
        .stubs
        .iter()
        .filter(|stub| !inherited_declarations.contains(&stub.id))
        .filter_map(|stub| {
            let parameters = match headers.syntax.declaration(stub.id)?.kind {
                crate::fir::HeaderDeclarationKind::Callable { parameters, .. }
                | crate::fir::HeaderDeclarationKind::Constructor { parameters, .. } => parameters,
                _ => return None,
            };
            let defaults = headers
                .syntax
                .parameters(parameters)
                .iter()
                .map(|parameter| parameter.flags.has_default())
                .collect::<Vec<_>>();
            defaults
                .iter()
                .any(|default| *default)
                .then(|| crate::fir::DefaultArgumentProvider {
                    target: stub.id,
                    provider: stub.id,
                    relation: crate::fir::DefaultArgumentRelation::SameDeclaration,
                    parameters: defaults.into_boxed_slice(),
                })
        })
        .collect::<Vec<_>>();
    work.extend_from_slice(inherited);
    work.sort_by(|left, right| {
        (
            left.provider,
            left.target,
            left.relation,
            left.parameters.as_ref(),
        )
            .cmp(&(
                right.provider,
                right.target,
                right.relation,
                right.parameters.as_ref(),
            ))
    });
    work.dedup();
    work
}

/// Extend the Pass-1 default store using the resolved inherited-default provider for each module
/// override. `override_plans` has already chosen each overriding callable's canonical default
/// provider; this records Pass-1 default work only when one survived.
fn inherit_override_default_work(
    headers: &mut crate::fir::StreamedHeaderModule,
    index: &crate::fir::ResolvedModuleIndex,
    work: &mut Vec<crate::fir::DefaultArgumentProvider>,
) {
    let mut providers = crate::fx_hash::HashMap::<_, Vec<_>>::default();
    for item in work.iter().cloned() {
        providers.entry(item.target).or_default().push(item);
    }
    let function_targets = headers
        .stubs
        .iter()
        .filter(|stub| stub.kind == crate::fir::DeclarationKind::Function)
        .map(|stub| stub.id)
        .collect::<Vec<_>>();
    let mut additions = Vec::new();
    for target in function_targets {
        if providers.contains_key(&target) {
            continue;
        }
        let Some(callable) = index.callable_for_declaration(target) else {
            continue;
        };
        let Some(crate::fir::ResolvedFunctionOverrideTarget::Module(provider_callable)) =
            index.callable_default_provider(callable.id)
        else {
            continue;
        };
        let Some(provider_declaration) = index
            .callable(provider_callable)
            .map(|resolved| resolved.declaration)
        else {
            continue;
        };
        let Some(inherited) = providers.get(&provider_declaration) else {
            continue;
        };
        let Some(crate::fir::HeaderDeclarationKind::Callable { parameters, .. }) = headers
            .syntax
            .declaration(target)
            .map(|declaration| declaration.kind)
        else {
            continue;
        };
        let arity = headers.syntax.parameters(parameters).len();
        if inherited
            .iter()
            .any(|provider| provider.parameters.len() != arity)
        {
            continue;
        }
        let mut defaults = vec![false; arity];
        for provider in inherited {
            for (slot, supplied) in defaults.iter_mut().zip(provider.parameters.iter()) {
                *slot |= *supplied;
            }
        }
        if !defaults.iter().any(|default| *default) {
            continue;
        }
        headers.syntax.set_parameter_defaults(parameters, &defaults);
        additions.extend(
            inherited
                .iter()
                .map(|provider| crate::fir::DefaultArgumentProvider {
                    target,
                    provider: provider.provider,
                    relation: crate::fir::DefaultArgumentRelation::InheritedOverride,
                    parameters: provider.parameters.clone(),
                }),
        );
    }
    work.extend(additions);
    work.sort_by(|left, right| {
        (
            left.provider,
            left.target,
            left.relation,
            left.parameters.as_ref(),
        )
            .cmp(&(
                right.provider,
                right.target,
                right.relation,
                right.parameters.as_ref(),
            ))
    });
    work.dedup();
}

fn has_signature_defaults(file: &File) -> bool {
    file.decl_arena.iter().any(|declaration| match declaration {
        crate::ast::Decl::Fun(function) => function
            .params
            .iter()
            .any(|parameter| parameter.default.is_some()),
        crate::ast::Decl::Property(_) => false,
        crate::ast::Decl::Class(class) => {
            class
                .props
                .iter()
                .any(|parameter| parameter.default.is_some())
                || class.methods.iter().any(|method| {
                    method
                        .params
                        .iter()
                        .any(|parameter| parameter.default.is_some())
                })
                || class.secondary_ctors.iter().any(|constructor| {
                    constructor
                        .params
                        .iter()
                        .any(|parameter| parameter.default.is_some())
                })
        }
    })
}

/// Lex and parse one source string with an explicit feature set.
pub fn parse_source(src: &str, features: &LangFeatures, diags: &mut DiagSink) -> File {
    let tokens = crate::lexer::lex(src, diags);
    crate::parser::parse_with_features(src, &tokens, diags, features)
}

fn parse_source_kind(
    source: &SourceInput<'_>,
    script_definition: Option<&ScriptDefinition>,
    features: &LangFeatures,
    diags: &mut DiagSink,
) -> (File, Vec<literal_spacing::SpacingError>) {
    if source.kind == SourceKind::Java {
        return (File::default(), Vec::new());
    }
    let tokens = crate::lexer::lex(source.text, diags);
    let file = match source.kind {
        SourceKind::Kotlin => {
            crate::parser::parse_with_features(source.text, &tokens, diags, features)
        }
        SourceKind::KotlinScript => parse_script_tokens(
            source.text,
            &tokens,
            source.file_stem,
            script_definition.expect("a script source has its script definition"),
            features,
            diags,
        ),
        SourceKind::Java => unreachable!(),
    };
    let spacing = literal_spacing::collect(source.text, &tokens, features.reference().release());
    (file, spacing)
}

/// Parse a Kotlin script as its script class. kotlinc names that class after the file, so a script
/// without a file name cannot be compiled.
pub(crate) fn parse_script(
    src: &str,
    file_stem: Option<&str>,
    definition: &ScriptDefinition,
    features: &LangFeatures,
    diags: &mut DiagSink,
) -> File {
    let tokens = crate::lexer::lex(src, diags);
    parse_script_tokens(src, &tokens, file_stem, definition, features, diags)
}

fn parse_script_tokens(
    src: &str,
    tokens: &[crate::lexer::Token],
    file_stem: Option<&str>,
    definition: &ScriptDefinition,
    features: &LangFeatures,
    diags: &mut DiagSink,
) -> File {
    let Some(file_stem) = file_stem else {
        diags.internal_error(
            Span::new(0, 0),
            "internal error: a Kotlin script needs its file name",
        );
        return File::default();
    };
    crate::parser::parse_script_with_features(src, tokens, diags, features, file_stem, definition)
}

/// Tokenize only source names and the separators needed to interpret their declaration/reference
/// context. Process adapters use this frontend entry point rather than depending on lexer internals.
pub fn lex_name_tokens(src: &str, diags: &mut DiagSink) -> Vec<FrontendNameToken> {
    crate::lexer::lex_name_tokens(src, diags)
}

/// Lex and parse one source string after reading language-feature directives from the source.
pub fn parse_source_with_detected_features(src: &str, diags: &mut DiagSink) -> File {
    let features = LangFeatures::from_source(src);
    let mut file = parse_source(src, &features, diags);
    record_local_class_name_provenance(&mut file);
    file
}

/// Analyze a source set with project-wide and per-source language features.
pub fn analyze_source_set_in(
    sources: &[SourceInput<'_>],
    platform: impl Into<PlatformProvider>,
    session: &Session,
    diags: &mut DiagSink,
) -> SourceSetAnalysis {
    analyze_source_set_impl(
        sources,
        AnalysisScope {
            checked_count: sources.len(),
            inferred_count: sources.len(),
            trim_support_bodies: false,
            retain_inspection_analysis: true,
        },
        platform.into(),
        session,
        |_, _| {},
        diags,
    )
}

/// What a source set is analyzed against: the compilation target whose rules apply, the semantic
/// platform that supplies library declarations, and the native compiler plugins the compilation runs.
///
/// The target is required: a caller names it when it builds the request, and the backend that
/// consumes the analysis must be for the same target (see [`crate::compiler::emit_analyzed`]).
///
/// The platform is either fully constructed or a terminal initialization diagnostic. The failed
/// state does not implement symbol lookup and therefore cannot leak dependency corruption as
/// ordinary absence before the frontend reports it.
///
/// No native plugin runs unless the driver selects one with [`PlatformProvider::with_native_plugins`]
/// (the CLI from kotlinc's `-Xplugin`/`-P` switches): kotlinc synthesizes nothing for a plugin it was
/// not given, so a `@Serializable` class gets no serializer without the serialization plugin.
pub struct PlatformProvider {
    target: CompilationTarget,
    platform: Result<Box<dyn SemanticPlatform>, crate::libraries::PlatformInitializationError>,
    native_plugins: NativePlugins,
}

impl PlatformProvider {
    /// Analyze for `target` against the library declarations of `libraries`.
    pub fn new(target: CompilationTarget, libraries: impl Into<PlatformLibraries>) -> Self {
        Self {
            target,
            platform: libraries.into().0,
            native_plugins: NativePlugins::none(),
        }
    }

    /// Analyze for the JVM against the library declarations of `libraries`.
    pub fn jvm(libraries: impl Into<PlatformLibraries>) -> Self {
        Self::new(CompilationTarget::Jvm, libraries)
    }

    /// The platform whose rules this analysis checks the source set under.
    pub fn target(&self) -> CompilationTarget {
        self.target
    }

    /// Run `native_plugins` in this analysis and in the emission that consumes it.
    pub fn with_native_plugins(self, native_plugins: NativePlugins) -> Self {
        Self {
            native_plugins: native_plugins.with_compilation_target(self.target),
            ..self
        }
    }
}

/// The library declarations an analysis resolves against, or why they could not be initialized.
pub struct PlatformLibraries(
    Result<Box<dyn SemanticPlatform>, crate::libraries::PlatformInitializationError>,
);

impl From<Box<dyn SemanticPlatform>> for PlatformLibraries {
    fn from(platform: Box<dyn SemanticPlatform>) -> Self {
        Self(Ok(platform))
    }
}

impl<T> From<Box<T>> for PlatformLibraries
where
    T: SemanticPlatform + 'static,
{
    fn from(platform: Box<T>) -> Self {
        Self::from(platform as Box<dyn SemanticPlatform>)
    }
}

impl<T> From<Result<T, crate::libraries::PlatformInitializationError>> for PlatformLibraries
where
    T: SemanticPlatform + 'static,
{
    fn from(platform: Result<T, crate::libraries::PlatformInitializationError>) -> Self {
        Self(platform.map(|platform| Box::new(platform) as Box<dyn SemanticPlatform>))
    }
}

/// Analyze a source set with checked, inferred, and declaration-only file prefixes.
pub fn analyze_source_set_prefix_in(
    sources: &[SourceInput<'_>],
    checked_count: usize,
    inferred_count: usize,
    platform: impl Into<PlatformProvider>,
    session: &Session,
    diags: &mut DiagSink,
) -> SourceSetAnalysis {
    analyze_source_set_impl(
        sources,
        AnalysisScope {
            checked_count,
            inferred_count,
            trim_support_bodies: false,
            retain_inspection_analysis: true,
        },
        platform.into(),
        session,
        |_, _| {},
        diags,
    )
}

/// Analyze an LSP source set and release support-file bodies after their final use.
pub fn analyze_source_set_prefix_in_trimmed(
    sources: &[SourceInput<'_>],
    checked_count: usize,
    inferred_count: usize,
    platform: impl Into<PlatformProvider>,
    session: &Session,
    diags: &mut DiagSink,
) -> SourceSetAnalysis {
    analyze_source_set_impl(
        sources,
        AnalysisScope {
            checked_count,
            inferred_count,
            trim_support_bodies: true,
            retain_inspection_analysis: true,
        },
        platform.into(),
        session,
        |_, _| {},
        diags,
    )
}

pub fn analyze_source_set_in_and_prepare<F, P>(
    sources: &[SourceInput<'_>],
    platform: P,
    session: &Session,
    prepare_symbols: F,
    diags: &mut DiagSink,
) -> SourceSetAnalysis
where
    F: FnOnce(&[File], &mut FrontendSymbols),
    P: Into<PlatformProvider>,
{
    analyze_source_set_prefix_in_and_prepare(
        sources,
        sources.len(),
        sources.len(),
        platform.into(),
        session,
        prepare_symbols,
        diags,
    )
}

#[cfg(test)]
/// Run the production source-set pipeline while retaining its parser-coordinate inspection views
/// for tests that need to seed source symbols before checking. Production emission deliberately
/// uses the non-retaining entry point above.
pub(crate) fn analyze_source_set_in_and_prepare_retained<F, P>(
    sources: &[SourceInput<'_>],
    platform: P,
    session: &Session,
    prepare_symbols: F,
    diags: &mut DiagSink,
) -> SourceSetAnalysis
where
    F: FnOnce(&[File], &mut FrontendSymbols),
    P: Into<PlatformProvider>,
{
    analyze_source_set_impl(
        sources,
        AnalysisScope {
            checked_count: sources.len(),
            inferred_count: sources.len(),
            trim_support_bodies: false,
            retain_inspection_analysis: true,
        },
        platform.into(),
        session,
        prepare_symbols,
        diags,
    )
}

/// Analyze a source set for the production two-pass pipeline without allowing a target to mutate
/// frontend semantic state. Target layout is realized only after checked common IR exists; file
/// containers, physical names, and descriptors therefore cannot influence Pass-1 signature
/// solving or Pass-2 body checking. `session` holds the compilation's settings.
pub fn analyze_source_set_streaming(
    sources: &[SourceInput<'_>],
    platform: impl Into<PlatformProvider>,
    session: &Session,
    diags: &mut DiagSink,
) -> StreamingSourceSetAnalysis {
    analyze_source_set_impl(
        sources,
        AnalysisScope {
            checked_count: sources.len(),
            inferred_count: sources.len(),
            trim_support_bodies: false,
            retain_inspection_analysis: false,
        },
        platform.into(),
        session,
        |_, _| {},
        diags,
    )
    .into()
}

fn analyze_source_set_prefix_in_and_prepare<F>(
    sources: &[SourceInput<'_>],
    checked_count: usize,
    inferred_count: usize,
    platform: PlatformProvider,
    session: &Session,
    prepare_symbols: F,
    diags: &mut DiagSink,
) -> SourceSetAnalysis
where
    F: FnOnce(&[File], &mut FrontendSymbols),
{
    analyze_source_set_impl(
        sources,
        AnalysisScope {
            checked_count,
            inferred_count,
            trim_support_bodies: false,
            retain_inspection_analysis: false,
        },
        platform,
        session,
        prepare_symbols,
        diags,
    )
}

/// Which sources of a set one analysis checks, and what it keeps of them.
#[derive(Clone, Copy)]
struct AnalysisScope {
    /// Sources before this index have their bodies checked.
    checked_count: usize,
    /// Sources before this index are analyzed; the rest are dependency support.
    inferred_count: usize,
    /// Drop the bodies of inferred sources that are not checked.
    trim_support_bodies: bool,
    /// Keep the analysis an inspection reads (types, retained files).
    retain_inspection_analysis: bool,
}

fn analyze_source_set_impl<F>(
    sources: &[SourceInput<'_>],
    scope: AnalysisScope,
    platform: PlatformProvider,
    session: &Session,
    prepare_symbols: F,
    diags: &mut DiagSink,
) -> SourceSetAnalysis
where
    F: FnOnce(&[File], &mut FrontendSymbols),
{
    let project_features = session.features();
    let AnalysisScope {
        checked_count,
        inferred_count,
        trim_support_bodies,
        retain_inspection_analysis,
    } = scope;
    let diagnostics_start = diags.diags.len();
    let mut files = Vec::with_capacity(sources.len());
    let mut parse_errors = Vec::with_capacity(sources.len());
    let mut parse_time = std::time::Duration::ZERO;
    // Syntax errors are the files header inventory refuses. Later checks already skip them;
    // capture discovery must see the same set, or it checks a class with no collected signature.
    let mut syntax_errors = Vec::with_capacity(sources.len());
    // Set when any file writes an `expect` declaration with an implementation. The reference
    // compiler stops before actualization once one exists, so the unmatched-expect report below is
    // skipped for the WHOLE compilation rather than per file.
    let mut expect_bodies_rejected = false;
    let mut reparse_sources = ReparseSources::new(session.clone());
    reparse_sources.sources.reserve_exact(sources.len());
    let mut pass1_builder = crate::fir::HeaderInventoryBuilder::default();
    let mut signature_constraints = crate::fir::SignatureConstraintExtractor::default();
    let mut source_contracts = Vec::new();
    let mut local_class_contexts = Vec::with_capacity(sources.len());
    // Decide this before parsing the first file. A per-source language directive in a later file
    // applies to the jointly compiled source set; discovering it incrementally would let an earlier
    // expect/default body be released before actualization has harvested it.
    let multiplatform = project_features.has("MultiPlatformProjects")
        || sources.iter().any(|source| {
            project_features
                .for_source(source.text)
                .has("MultiPlatformProjects")
        });
    for (index, source) in sources.iter().enumerate() {
        diags.set_file(index as u32);
        let features = project_features.for_source(source.text);
        if features.has(crate::features::HEADER_MODE) {
            diags.enter_header_mode(index as u32);
        }
        // Only a script has a definition, and resolving it asks the classpath for its template.
        let script_definition = (source.kind == SourceKind::KotlinScript).then(|| {
            source
                .script_definition
                .cloned()
                .unwrap_or_else(|| ScriptDefinition::standard_for(features.reference()))
                .on_classpath(|template| {
                    platform
                        .platform
                        .as_ref()
                        .is_ok_and(|platform| platform.classifier(template).is_some())
                })
        });
        reparse_sources.sources.push(ReparseSource {
            kind: source.kind,
            is_common: source.is_common,
            fragment: source.fragment,
            text: source.text.into(),
            file_stem: source.file_stem.map(Into::into),
            script_definition: script_definition.clone(),
            #[cfg(test)]
            parse_count: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            released_before_collection: false,
        });
        let diagnostics_before = diags.diags.len();
        let parse_started = std::time::Instant::now();
        let (mut file, spacing) =
            parse_source_kind(source, script_definition.as_ref(), &features, diags);
        parse_time += parse_started.elapsed();
        let parser_error = source.kind != SourceKind::Java
            && diags.diags[diagnostics_before..]
                .iter()
                .any(|diagnostic| diagnostic.severity == Severity::Error);
        file.is_common = source.is_common;
        file.fragment = source.fragment;
        if source.kind != SourceKind::Java {
            record_local_class_name_provenance(&mut file);
        }
        if matches!(source.kind, SourceKind::Kotlin | SourceKind::KotlinScript) {
            external_modifier_targets::check(&file, &features, diags);
        }
        if source.kind == SourceKind::Kotlin {
            header_validation::validate(&file, diags);
            reserved_declaration_names::check(&file, diags);
            underscore_type_usage::check(&file, diags);
            modifier_containing_declarations::check(&file, &features, diags);
            context_parameter_modifiers::check(&file, diags);
            nested_classifier_containers::check(&file, &features, diags);
            explicit_api::check(&file, &features, diags);
            // `expect`/`actual` outside a multiplatform project is an ERROR, not a no-op. Accepting
            // it emitted an artifact that could not link: a call to an unmatched `expect fun` was
            // written as an `invokestatic` of a method the facade does not declare, so the program
            // failed at its first call rather than at compile time. Reported once per modifier, at
            // the modifier, in the reference compiler's own words.
            if !multiplatform {
                // The wording does not vary with which modifier was written — an `actual` reports
                // the same sentence, naming both — and a member `actual` is reported too, at its
                // own column. Both measured against the reference compiler rather than assumed.
                for (_, span) in &file.multiplatform_modifiers {
                    diags.error(
                        *span,
                        "'expect' and 'actual' declarations can be used only in multiplatform \
                         projects. Learn more about Kotlin Multiplatform: \
                         https://kotl.in/multiplatform-setup",
                    );
                }
            }
            // An `expect` declaration that carries an implementation is an error on its own, with
            // or without the feature — the reference compiler reports both sentences for a file
            // that has neither, in this order. Once any such body exists it stops before
            // actualization, so a body error suppresses the unmatched-expect report for the whole
            // compilation, not just for this file (measured with two files: a body error in one
            // silenced a clean unmatched `expect` in the other).
            expect_bodies_rejected |= header_validation::validate_expect_bodies(&file, diags);
        }
        let parse_error = source.kind != SourceKind::Java
            && diags.diags[diagnostics_before..]
                .iter()
                .any(|diagnostic| diagnostic.severity == Severity::Error);
        parse_errors.push(parse_error);
        syntax_errors.push(parser_error);
        header_validation::validate_after_parsing(&file, &features, parser_error, diags);
        // Spacing diagnostics leave a complete syntax tree. Continue checking it so the same
        // source can also report its independent frontend diagnostics.
        for error in spacing {
            diags.error_named(error.span, error.name, error.message);
        }
        for &(span, message) in &file.recovered_syntax_errors {
            diags.syntax_error(span, message);
        }
        diags.sort_source_order_from(diagnostics_before);
        let extracted = pass1_builder.add_source(
            index,
            source,
            (index < inferred_count && !parser_error && source.kind != SourceKind::Java)
                .then_some(&file),
        );
        if let Some((source, stubs, stable_by_transient)) = extracted {
            source_contracts.extend(crate::resolve::extract_source_contract_candidates(
                &file, source, &stubs,
            ));
            signature_constraints.extract_file(&file, source, &stubs, |span| {
                pass1_builder.source_origin(source, span)
            });
            // Compact signature extraction has consumed every ordinary expression dependency for
            // this source. Production keeps the parser body arenas only for bounded Pass-1 work
            // that has not moved to its own store yet: inline checking, const evaluation, and MPP
            // actualization matching. Inspection entry points retain their parser-keyed view for
            // editor queries while consuming declaration identities from the finalized index.
            let needs_bounded_pass_one_syntax = multiplatform
                || has_signature_defaults(&file)
                || retained_syntax::has_declaration_annotation_arguments(&file)
                // File annotation policies are resolved once, after every header is collected.
                || !file.file_annotations.is_empty()
                || !file.type_annotation_arguments.is_empty()
                || stubs.iter().any(|stub| {
                    stub.flags.has(crate::fir::DeclarationFlags::INLINE)
                        || stub.flags.has(crate::fir::DeclarationFlags::CONST)
                });
            local_class_contexts.push(crate::resolve::pass_one_local_class_context(
                &file,
                &stubs,
                &stable_by_transient,
            ));
            if !retain_inspection_analysis && index < inferred_count && !multiplatform {
                if needs_bounded_pass_one_syntax {
                    retained_syntax::compact(&mut file);
                } else {
                    file.release_body_arenas();
                }
                #[cfg(test)]
                {
                    reparse_sources
                        .sources
                        .last_mut()
                        .expect("the active source owns reparse state")
                        .released_before_collection = true;
                }
            }
        } else {
            // A declaration-only support source intentionally contributes no compact header
            // inventory. Its transient local classifiers are body-owned and likewise publish no
            // Pass-1 context; later phases must not fabricate stable identities for declarations
            // excluded at this boundary.
            local_class_contexts.push(crate::resolve::PassOneLocalClassContext::default());
        }
        files.push(file);
    }

    // Which `actual` declarations actualize nothing is a question about the SOURCE SET, so it is
    // answered here, while every file's syntax is still live and before Pass-1 compaction. The
    // diagnostic itself names the declaration as the reference compiler's renderer does, so it is
    // reported once resolution has published the types it renders.
    assert!(checked_count <= inferred_count && inferred_count <= files.len());
    let mut pass1_headers = pass1_builder.finish();
    // Answered here, while every file's syntax is still live and the compact inventory that
    // interned it is already built: each `actual` is paired with its stable identity at the moment
    // its syntax is copied, so identity and coordinate travel together from this point on.
    let unmatched_actuals = if multiplatform {
        no_expect_for_actual::collect(&files, &pass1_headers)
    } else {
        Vec::new()
    };
    // Read in the same breath and for the same reason: a classifier that implements none of its
    // expectation's members lists what it owes, and those are `expect` declarations whose syntax
    // is live only here.
    let (expected_members, inferred_returns) = if multiplatform {
        no_expect_for_actual::expected_members(&files, &pass1_headers)
    } else {
        Default::default()
    };
    let expect_members = if multiplatform {
        no_expect_for_actual::expect_members(&files, &pass1_headers)
    } else {
        crate::fx_hash::HashMap::default()
    };
    let expect_classifiers = if multiplatform {
        no_expect_for_actual::expect_classifiers(&files, &pass1_headers)
    } else {
        crate::fx_hash::HashMap::default()
    };
    let source_classifiers = pass1_headers.source_classifiers();
    let platform_sources = sources
        .iter()
        .enumerate()
        .filter(|(_, source)| source.kind == SourceKind::Java)
        .map(
            |(source, input)| crate::libraries::PlatformSourceHeaderInput {
                source,
                text: input.text,
                file_stem: input.file_stem,
            },
        )
        .collect::<Vec<_>>();
    let PlatformProvider {
        target,
        platform,
        native_plugins,
    } = platform;
    let platform = match platform {
        Ok(platform) => platform,
        Err(error) => {
            diags.set_file(0);
            diags.error(Span::new(0, 0), error.message);
            diags.collapse_duplicates_from(diagnostics_start);
            let types = files.iter().map(|_| None).collect();
            return SourceSetAnalysis {
                target,
                files: if retain_inspection_analysis {
                    files
                } else {
                    Vec::new()
                },
                symbols: FrontendSymbols::default(),
                types,
                parse_time,
                parse_errors,
                reparse_sources,
                streamed: None,
            };
        }
    };
    if let Err(error) = platform.validate_initialization() {
        diags.set_file(0);
        diags.error(Span::new(0, 0), error.message);
        diags.collapse_duplicates_from(diagnostics_start);
        let types = files.iter().map(|_| None).collect();
        return SourceSetAnalysis {
            target,
            files: if retain_inspection_analysis {
                files
            } else {
                Vec::new()
            },
            symbols: FrontendSymbols::default(),
            types,
            parse_time,
            parse_errors,
            reparse_sources,
            streamed: None,
        };
    }
    if let Err(error) =
        platform.install_source_module_headers(&platform_sources, &source_classifiers)
    {
        diags.set_file(error.source as u32);
        diags.error(Span::new(0, 0), error.message);
    }
    let mut aliased_annotation_defaults = Vec::new();
    let (
        actualized_declarations,
        mut signature_default_work_items,
        matched_expect_declarations,
        actualized_targets,
        (actual_expect_sources, aliased_expects, replaced_expects, alias_callables),
        mismatches,
    ) = if multiplatform {
        let bindings =
            crate::resolve::actualization_type_bindings(&pass1_headers, platform.as_ref());
        let actualization = crate::fir::actualization(&pass1_headers, &bindings);
        let incompatible_classifier_pairs = actualization.incompatible_classifiers.clone();
        aliased_annotation_defaults =
            type_alias_annotation_defaults::collect(&actualization.pairs, &pass1_headers, &files);
        let ActualizedHeaders {
            actualized_declarations,
            matched,
            aliased,
            common_expects,
            replaced_expects,
            alias_callables,
            targets: actualized_targets,
            expect_sources,
            defaults,
            mismatches,
        } = actualize_headers_and_collect_inherited_defaults(
            &mut pass1_headers,
            actualization,
            sources.iter().any(|source| source.fragment.is_some()),
        );
        // Reported here, while every file's syntax is still live: the diagnostic points at the
        // declaration's NAME, and the compact inventory anchors only its whole range.
        no_expect_for_actual::report_unmarked_implementations(
            &mismatches.unmarked,
            &files,
            &pass1_headers,
            diags,
        );
        no_expect_for_actual::report_ambiguous_actuals(
            &mismatches.ambiguous_expects,
            &files,
            &pass1_headers,
            session.reference(),
            target,
            &no_expect_for_actual::ModuleNames {
                sources,
                compilation: session.module_name(),
            },
            diags,
        );
        no_expect_for_actual::report_incompatible_classifiers(
            &incompatible_classifier_pairs,
            &pass1_headers,
            session,
            target,
            &no_expect_for_actual::ModuleNames {
                sources,
                compilation: session.module_name(),
            },
            diags,
        );
        no_expect_for_actual::report_mismatched_callables(
            &mismatches.incompatible_actuals,
            &pass1_headers,
            session,
            target,
            &no_expect_for_actual::ModuleNames {
                sources,
                compilation: session.module_name(),
            },
            diags,
        );
        no_expect_for_actual::report_weak_incompatibilities(
            &mismatches.weak_incompatibilities,
            &files,
            &pass1_headers,
            session,
            target,
            &no_expect_for_actual::ModuleNames {
                sources,
                compilation: session.module_name(),
            },
            diags,
        );
        no_expect_for_actual::report_ir_unactualized_members(
            &mismatches.unactualized_members,
            &files,
            &pass1_headers,
            session,
            target,
            &no_expect_for_actual::ModuleNames {
                sources,
                compilation: session.module_name(),
            },
            diags,
        );
        pass1_headers.exclude_declaration_subtrees(
            &matched
                .iter()
                .filter(|expect| {
                    !aliased.contains_key(expect) && !common_expects.contains_key(expect)
                })
                .copied()
                .collect(),
        );
        // Explicit expect→actual default mappings remain valid after exclusion because their
        // provider anchors and bounded syntax live through the rest of Pass 1. Enumerate ordinary
        // self-owned defaults only after exclusion so a removed expect constructor cannot schedule
        // an orphan target with no surviving signature or callable.
        let signature_default_work_items = signature_default_work(&pass1_headers, &defaults);
        // Actualization publishes stable expect-default providers before syntax is compacted. Once
        // that source-set operation is complete, retain only Pass-1 signature/inline fragments.
        if !retain_inspection_analysis {
            for (file, _source) in files
                .iter_mut()
                .zip(&mut reparse_sources.sources)
                .take(inferred_count)
            {
                retained_syntax::compact(file);
                #[cfg(test)]
                {
                    _source.released_before_collection = true;
                }
            }
        }
        (
            actualized_declarations,
            signature_default_work_items,
            matched,
            actualized_targets,
            (
                expect_sources,
                aliased
                    .into_values()
                    .filter_map(|alias| pass1_headers.type_alias_identity(alias))
                    .collect::<Vec<_>>(),
                replaced_expects,
                alias_callables,
            ),
            mismatches,
        )
    } else {
        (
            Vec::new(),
            signature_default_work(&pass1_headers, &[]),
            crate::fx_hash::HashSet::default(),
            crate::fx_hash::HashSet::default(),
            (Vec::new(), Vec::new(), Vec::new(), Default::default()),
            Default::default(),
        )
    };
    let platform = if inferred_count < files.len() {
        let mut dependency_diags = DiagSink::new();
        let mut dependency_symbols = crate::resolve::collect_signatures_with_cp_and_plugins(
            &files[inferred_count..],
            platform,
            native_plugins.clone(),
            session,
            target,
            &mut dependency_diags,
        );
        dependency_symbols.offset_source_files(inferred_count as u32);
        let platform = std::mem::replace(
            &mut dependency_symbols.libraries,
            Box::new(EmptySymbolSource),
        );
        Box::new(crate::resolve::DependencyPlatform::new(
            platform,
            dependency_symbols,
        )) as Box<dyn SemanticPlatform>
    } else {
        platform
    };
    let inferred_end = inferred_count.min(files.len());
    if trim_support_bodies {
        for file in &mut files[inferred_end..] {
            file.release_body_arenas();
        }
    }
    let mut symbols = crate::resolve::collect_signatures_with_cp_headers_and_local_contexts(
        &files[..inferred_end],
        crate::resolve::PassOneHeaders {
            headers: &pass1_headers,
            local_contexts: &local_class_contexts[..inferred_end],
            replaced_expects: &replaced_expects,
        },
        platform,
        native_plugins,
        session,
        target,
        diags,
    );
    symbols
        .source_fragments
        .publish_actualized_declarations(actualized_declarations);
    symbols.record_type_parameter_annotations(&files[..inferred_end]);
    symbols
        .source_fragments
        .publish_expect_sources(actual_expect_sources, aliased_expects);
    // The reference compiler stops at syntax errors, and the declarations of a file that did not
    // parse have no inventory to be paired by, so nothing is said about what they implement.
    let actualization_unanswerable =
        expect_bodies_rejected || syntax_errors.iter().any(|&error| error);
    if multiplatform {
        report_unmatched_expect_roots(
            UnmatchedExpectRoots {
                headers: &pass1_headers,
                matched: &matched_expect_declarations,
                incompatible: &mismatches.incompatible,
                symbols: &symbols,
                session,
                sources,
                target,
                silent: actualization_unanswerable,
            },
            &mut parse_errors,
            diags,
        );
    }
    symbols
        .source_fragments
        .publish_actualized_alias_callables(alias_callables);
    prepare_symbols(&files, &mut symbols);
    plugin_declarations::install_streamed_plugin_declarations(&mut pass1_headers, &mut symbols);
    let bound_imports =
        crate::resolve::check_module_import_paths(&files[..inferred_end], &symbols, diags);
    let inline_capture_selection = pass1_headers.inline_body_ranges(files.len());
    let has_inline_capture_roots = inline_capture_selection
        .roots
        .iter()
        .take(inferred_end)
        .any(|roots| !roots.is_empty());
    // Only retained inline bodies need their captures before signature finalization. Every other
    // capture is discovered once the signatures it reads are final: a local typed by a call to an
    // inferred-return function is still pending here.
    if has_inline_capture_roots {
        crate::resolve::discover_inline_anonymous_object_captures(
            &files[..inferred_end],
            &syntax_errors[..inferred_end],
            &inline_capture_selection.roots[..inferred_end],
            &inline_capture_selection.bodies[..inferred_end],
            &mut symbols,
        );
        crate::resolve::install_streamed_anonymous_capture_declarations(
            &files[..inferred_end],
            &mut pass1_headers,
            &mut symbols,
        );
    }
    let streamed_index = crate::resolve::finalized_streamed_signature_index(
        &pass1_headers,
        &mut symbols,
        signature_constraints,
        source_contracts,
        diags,
    );
    symbols.record_only_input_type_parameters(&streamed_index.index);
    let mut recovery_streamed = None;
    let pending_streamed = if streamed_index.failures.is_empty() {
        let mut index = streamed_index.index;
        if index.has_generated_classifier_purpose(
            crate::fir::GeneratedClassifierPurpose::SerializationSerializer,
        ) {
            match crate::resolve::resolve_serialization_generated_member_statuses(
                &*symbols.libraries,
            ) {
                Some(statuses) => index.publish_serialization_generated_member_statuses(statuses),
                None => diags.error(
                    Span::new(0, 0),
                    "serialization runtime is missing a generated serializer override declaration",
                ),
            }
        }
        // Finalized signatures and their stable declaration ancestry form one Pass-1 product.
        // Publish the inventory before deriving declaration-owned metadata such as enum-entry
        // override edges; those entries deliberately have no ordinary classifier header.
        pass1_headers.publish_declaration_inventory(&mut index);
        index.publish_actualized_away_declarations(&matched_expect_declarations);
        for (source, file) in files[..inferred_end].iter().enumerate() {
            if file.is_common {
                index.publish_common_source(crate::fir::SourceFileId::from_raw(source as u32));
            }
        }
        index.publish_source_fragments(symbols.source_fragments.clone());
        crate::resolve::project_finalized_signatures(&index, &mut symbols);
        // A `const val` initializer is a stable declaration dependency. Check each such bounded
        // fragment now, while Pass 1 still owns its AST and exact operator selections can be
        // consumed; retain only the folded payload before the signature graph and arenas die.
        // Declaration annotations fold next and read these payloads: a classifier annotation's
        // argument may name a top-level constant.
        crate::resolve::publish_checked_compile_time_constants(
            &files[..inferred_end],
            &sources[..inferred_end],
            &mut symbols,
        );
        crate::resolve::publish_checked_declaration_annotations(
            &files[..inferred_end],
            target,
            &mut index,
            &mut symbols,
            diags,
        );
        crate::resolve::finalize_streamed_top_level_conflicts(
            &pass1_headers,
            &mut index,
            &mut symbols,
            diags,
        );
        // An `actual` that actualizes nothing is named by the reference compiler's declaration
        // renderer over its RESOLVED signature, so it is reported only once finalization has
        // published one: an inferred return (`actual fun f() = 1`) is `<not determined>` before
        // this point. The declarations themselves were selected while every file's syntax was
        // still live.
        if !actualization_unanswerable {
            let counterparts = no_expect_for_actual::Counterparts {
                incompatible_members: &mismatches.incompatible_members,
                rejected: &mismatches.incompatible_actuals,
                written: &expected_members,
                inferred_returns: &inferred_returns,
                expect_members: &expect_members,
                expect_classifiers: &expect_classifiers,
                weak_incompatibilities: &mismatches.weak_incompatibilities,
                inherited_weak_incompatibilities: &mismatches.inherited_weak_incompatibilities,
                inherited_incompatible_members: &mismatches.inherited_incompatible_members,
                expect_headers: &mismatches.expect_classifier_headers,
            };
            no_expect_for_actual::report(
                &unmatched_actuals,
                &actualized_targets,
                &counterparts,
                &symbols,
                &pass1_headers,
                diags,
            );
            no_expect_for_actual::report_unactualized_members(
                &mismatches.unactualized_members,
                &unmatched_actuals,
                &counterparts,
                &symbols,
                &pass1_headers,
                diags,
            );
        }
        crate::resolve::publish_checked_type_use_annotations(
            &files[..inferred_end],
            &mut index,
            &mut symbols,
            diags,
        );
        crate::resolve::publish_stable_declaration_metadata(&mut index, &symbols);
        crate::resolve::check_import_deprecations(
            &files[..inferred_end],
            &bound_imports,
            &symbols,
            &index,
            diags,
        );
        crate::resolve::check_finalized_top_level_type_alias_bounds(
            &files[..inferred_end],
            &index,
            &symbols,
            diags,
        );
        crate::resolve::publish_named_class_constructors(
            &files[..inferred_end],
            &mut index,
            &symbols,
            diags,
        );
        index.publish_return_value_checker_mode(project_features.return_value_checker_mode());
        crate::resolve::publish_override_plans(&mut index, &mut symbols);
        crate::resolve::operator_override_relations::publish_module(&mut index, &symbols);
        crate::resolve::equality_bounds::publish_inherited(
            &files[..inferred_end],
            &mut index,
            &symbols,
        );
        crate::resolve::function_type_parameters::publish_function_type_parameters(
            &mut index, &symbols,
        );
        inherit_override_default_work(
            &mut pass1_headers,
            &index,
            &mut signature_default_work_items,
        );
        // Defaults are signature-owned executable fragments. Check and detach them before the
        // compact header environment is consumed; no provider root or source locator crosses
        // this boundary.
        let default_arguments = inline_preparation::defaults(
            inline_preparation::DefaultPreparationInputs {
                files: &files[..inferred_end],
                local_contexts: &local_class_contexts[..inferred_end],
                skip: &parse_errors,
                checked_count,
            },
            inline_preparation::DefaultPreparationState {
                headers: &mut pass1_headers,
                index: &mut index,
                symbols: &mut symbols,
                diags,
            },
            std::mem::take(&mut signature_default_work_items),
        );
        match default_arguments {
            Some(default_arguments) => {
                crate::fir::publish_checked_annotation_defaults(&mut index, &default_arguments);
                if !diags.has_errors() {
                    type_alias_annotation_defaults::check(
                        &aliased_annotation_defaults,
                        &index,
                        symbols.libraries.as_ref(),
                        diags,
                    );
                }
                let (index, sources, body_work) = pass1_headers.finish(index);
                let bodies = body_work.partition_by_inline(&index);
                let module = crate::fir::FrontendModule::new(
                    index,
                    crate::fir::InlineBodyStore::default(),
                    crate::fir::DefaultArgumentStore::default(),
                    sources,
                );
                Some((module, bodies, default_arguments))
            }
            None => {
                let (index, sources, _) = pass1_headers.finish(index);
                recovery_streamed = Some(diagnostic_streamed_state(index, sources));
                None
            }
        }
    } else {
        crate::trace_compiler!(
            "fir",
            "Pass 1 signature finalization failed for declarations {:?}",
            streamed_index.failures,
        );
        // Each failed declaration is named when no source error explains the failure, so a
        // refusal that recorded no finding is still located.
        for declaration in &streamed_index.failures {
            if let Some((source, range, kind)) = pass1_headers.declaration_location(*declaration) {
                diags.record_unexplained_failure(
                    source.raw(),
                    range,
                    format!(
                        "the signature of this {} could not be determined and no finding \
                         explains it",
                        kind.description()
                    ),
                );
            }
        }
        // Keep only successfully finalized declarations for diagnostic recovery. Failed
        // signatures are absent—not represented by `Pending` or `Error`—and the complete lazy
        // graph/header syntax is consumed here before the second source pass begins.
        let mut index = streamed_index.index;
        pass1_headers.publish_declaration_inventory(&mut index);
        index.publish_actualized_away_declarations(&matched_expect_declarations);
        index.publish_source_fragments(symbols.source_fragments.clone());
        // The declarations that DID finalize are still the module's facts. Project them into the
        // source symbol environment consumed beside the partial stable index; otherwise one
        // genuine signature error would make every use of an unrelated inferred declaration look
        // unresolved in an editor's steady state. Failed declarations remain absent.
        crate::resolve::project_finalized_signatures(&index, &mut symbols);
        // A `const val` whose own signature finalized still folds for the declarations that read
        // it (an annotation argument), exactly as when no other declaration failed.
        crate::resolve::publish_checked_compile_time_constants(
            &files[..inferred_end],
            &sources[..inferred_end],
            &mut symbols,
        );
        // Declarations that finalized stay candidates, so their declaration annotations are
        // published here too. A `DeprecationLevel.HIDDEN` fact is what removes that overload
        // from candidate collection. File annotation policies also apply during recovery.
        crate::resolve::publish_checked_declaration_annotations(
            &files[..inferred_end],
            target,
            &mut index,
            &mut symbols,
            diags,
        );
        crate::resolve::publish_compile_time_constants(&mut index, &symbols);
        // Pass 2 checks each finalized declaration type against the spelling it was written with.
        crate::resolve::publish_declared_spellings(&mut index, &symbols);
        crate::resolve::check_finalized_top_level_type_alias_bounds(
            &files[..inferred_end],
            &index,
            &symbols,
            diags,
        );
        let (index, sources, _) = pass1_headers.finish(index);
        recovery_streamed = Some(diagnostic_streamed_state(index, sources));
        None
    };
    if !retain_inspection_analysis {
        // Typed classifier annotations are the final consumers of declaration-only legacy `File`
        // views. Once folded, retain a parser fragment only when it still owns executable syntax
        // that Pass 1 must turn into checked FIR (inline/default/const work).
        for file in files.iter_mut().take(inferred_end) {
            if file.expr_arena.is_empty() && file.stmt_arena.is_empty() {
                *file = File::default();
            }
        }
    }
    if trim_support_bodies {
        for file in &mut files[checked_count.min(inferred_end)..inferred_end] {
            file.release_body_arenas();
        }
    }
    let (types, streamed) = if retain_inspection_analysis {
        let retained_anonymous_captures = crate::resolve::discover_anonymous_object_captures(
            &files[..inferred_end],
            &syntax_errors[..inferred_end],
            &mut symbols,
        );
        // Successful finalization and diagnostic recovery both publish the same stable declaration
        // inventory. Recovery merely lacks signatures for declarations that failed to finalize;
        // it must not reopen the parser-keyed checker and silently switch identity models.
        let index = pending_streamed
            .as_ref()
            .map(|(module, _, _)| module.index())
            .or_else(|| {
                recovery_streamed
                    .as_ref()
                    .map(|streamed| streamed.module.index())
            })
            .expect("retained analysis must publish a stable declaration index");
        let mut types = check_source_set_skipping_with_index(
            &files,
            &mut symbols,
            index,
            &retained_anonymous_captures,
            &parse_errors,
            checked_count,
            diags,
        );
        let streamed = pending_streamed.and_then(|(module, bodies, default_arguments)| {
            inline_preparation::from_checked_analysis(
                module,
                bodies,
                default_arguments,
                &files,
                &mut types,
                &mut symbols,
            )
        });
        (types, streamed)
    } else {
        // Inline preparation consumes the bounded syntax retained from the initial parse. It moves
        // checked inline FIR into `InlineBodyStore` and releases every remaining parser body arena;
        // there is no separate inline-source parse between the two source passes.
        let streamed = pending_streamed.and_then(|(module, bodies, default_arguments)| {
            inline_preparation::streaming(
                module,
                bodies,
                default_arguments,
                inline_preparation::StreamingPreparationInputs {
                    files: &mut files,
                    local_contexts: &local_class_contexts,
                    skip: &parse_errors,
                    checked_count,
                },
                &mut symbols,
                diags,
            )
        });
        (Vec::new(), streamed)
    };
    let streamed = streamed.or(recovery_streamed);
    if let Err(error) = symbols.libraries.validate_initialization() {
        diags.diags.truncate(diagnostics_start);
        diags.set_file(0);
        diags.error(Span::new(0, 0), error.message);
    }
    diags.collapse_duplicates_from(diagnostics_start);
    let analysis = SourceSetAnalysis {
        target,
        files: if retain_inspection_analysis {
            local_class_names::restore_retained_classifier_source_names(files)
        } else {
            Vec::new()
        },
        symbols,
        types,
        parse_time,
        parse_errors,
        reparse_sources,
        streamed,
    };
    if let Some(streamed) = &analysis.streamed {
        assert!(
            streamed.module.index().declaration_count() >= streamed.module.index().len(),
            "resolved signatures must be owned by the stable declaration index",
        );
        assert!(
            streamed.module.sources().len() <= sources.len(),
            "the stable source map cannot grow beyond the input source set",
        );
    }
    analysis
}

fn check_source_set_skipping_with_index(
    files: &[File],
    symbols: &mut FrontendSymbols,
    index: &crate::fir::ResolvedModuleIndex,
    anonymous_captures: &[crate::fx_hash::HashMap<
        crate::ast::DeclId,
        Vec<crate::resolve::AnonymousObjectCapture>,
    >],
    skip: &[bool],
    checked_count: usize,
    diags: &mut DiagSink,
) -> Vec<Option<FrontendTypeInfo>> {
    let source_declarations = std::sync::Arc::new(
        crate::resolve::inspection_source_declaration_keys(files, index),
    );
    files
        .iter()
        .enumerate()
        .map(|(source, _)| {
            if source >= checked_count || skip.get(source).copied().unwrap_or(false) {
                return None;
            }
            diags.set_file(source as u32);
            Some(
                crate::resolve::check_preinferred_file_in_source_set_with_index(
                    files,
                    source as u32,
                    symbols,
                    index,
                    source_declarations.clone(),
                    anonymous_captures.get(source),
                    diags,
                ),
            )
        })
        .collect()
}

/// Analyze a source set using only per-source feature directives.
pub fn analyze_source_set(
    sources: &[&str],
    platform: PlatformProvider,
    diags: &mut DiagSink,
) -> SourceSetAnalysis {
    let inputs = sources
        .iter()
        .map(|source| SourceInput::kotlin(source))
        .collect::<Vec<_>>();
    analyze_source_set_in(
        &inputs,
        platform,
        &crate::features::Session::default(),
        diags,
    )
}

/// Parse a single source and run signature collection plus checking against `platform`.
pub fn analyze_source(
    src: &str,
    platform: PlatformProvider,
    diags: &mut DiagSink,
) -> (File, Option<FrontendSymbols>, Option<FrontendTypeInfo>) {
    let mut analysis = analyze_source_set(&[src], platform, diags);
    let file = analysis.files.pop().unwrap_or_default();
    let parsed = !analysis.parse_errors.pop().unwrap_or(true);
    let signatures_finalized = analysis
        .streamed
        .as_ref()
        .is_some_and(|streamed| !streamed.diagnostic_recovery);
    let info = (parsed && signatures_finalized)
        .then(|| analysis.types.pop().flatten())
        .flatten();
    (file, parsed.then_some(analysis.symbols), info)
}

/// Parse and check a source for the JVM with no external libraries.
pub fn analyze_source_standalone(
    src: &str,
    diags: &mut DiagSink,
) -> (File, Option<FrontendSymbols>, Option<FrontendTypeInfo>) {
    analyze_source(
        src,
        PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        diags,
    )
}

/// Record local-class source ownership and ordering without choosing a target spelling.
pub fn record_local_class_name_provenance(file: &mut crate::ast::File) {
    let mut counters = LocalNameCounters::default();
    record_local_class_name_provenance_with_counters(file, &mut counters);
}

/// The naming sequences of one source file, carried across its declaration units: kotlinc's
/// local-class names and its lifted local-callable names each number one sequence per file.
#[derive(Default)]
struct LocalNameCounters {
    classes: crate::fx_hash::HashMap<Vec<String>, u32>,
    lifted: local_function_names::LiftingCounters,
}

fn record_local_class_name_provenance_with_counters(
    file: &mut crate::ast::File,
    counters: &mut LocalNameCounters,
) {
    let lifted = local_function_names::record(file, &mut counters.lifted);
    file.expression_lifting_sites.extend(lifted.expressions);
    file.local_function_lifting_sites
        .extend(lifted.local_functions);
    file.local_delegates.extend(lifted.local_delegates);
    let invented = local_class_names::invent(file, &mut counters.classes);
    file.local_class_name_provenance.extend(invented.classes);
    file.anonymous_object_enclosing_functions
        .extend(invented.anonymous_enclosing_functions);
    file.suspend_continuation_ordinals
        .extend(invented.continuations);
    file.callable_reference_provenance.extend(
        invented
            .references
            .into_iter()
            .map(|(expression, provenance)| (expression.0, provenance)),
    );
    file.generated_class_sequence_starts
        .extend(invented.sequence_starts);
}

#[cfg(test)]
mod tests;
