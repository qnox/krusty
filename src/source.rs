use std::path::{Component, Path, PathBuf};

mod formatting;

pub use formatting::{format_kotlin, FormattingOptions};

/// The path a spelling names, as kotlinc reads it: `.` and `..` folded lexically, never through a
/// symlink, and still relative when it was written relative.
pub fn folded_path(file: &str) -> PathBuf {
    let mut folded = PathBuf::new();
    for component in Path::new(file).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match folded.components().next_back() {
                Some(Component::Normal(_)) => {
                    folded.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => folded.push(Component::ParentDir),
            },
            other => folded.push(other),
        }
    }
    if folded.as_os_str().is_empty() {
        folded.push(Component::CurDir);
    }
    folded
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceKind {
    Kotlin,
    KotlinScript,
    Java,
}

impl SourceKind {
    pub fn is_batch_compilable(self) -> bool {
        matches!(self, Self::Kotlin | Self::KotlinScript | Self::Java)
    }

    pub fn wire_code(self) -> u8 {
        match self {
            Self::Kotlin => 0,
            Self::KotlinScript => 1,
            Self::Java => 2,
        }
    }

    pub fn from_wire_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Kotlin),
            1 => Some(Self::KotlinScript),
            2 => Some(Self::Java),
            _ => None,
        }
    }
}

/// One fragment of a refined multiplatform hierarchy compiled as its platform leaf: the fragment a
/// source belongs to and the fragments whose declarations it references (its own and each one it
/// refines, directly or transitively). kotlinc analyzes every fragment as its own module, so a
/// common source never sees a declaration of the fragments that refine it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceFragment {
    member: u64,
    visible: u64,
    name: Option<&'static str>,
    without_library_provider: bool,
}

impl SourceFragment {
    /// The most fragments one compilation distinguishes.
    pub const MAX: usize = u64::BITS as usize;

    /// Fragment `index` (below [`Self::MAX`]) seeing itself and the fragments `refined`.
    pub fn new(index: usize, refined: impl IntoIterator<Item = usize>) -> Self {
        let bit = |index: usize| {
            assert!(
                index < Self::MAX,
                "fragment {index} is beyond the fragment limit"
            );
            1u64 << index
        };
        Self {
            member: bit(index),
            visible: refined
                .into_iter()
                .fold(bit(index), |visible, refined| visible | bit(refined)),
            name: None,
            without_library_provider: false,
        }
    }

    /// Give a separately analyzed fragment no dependency or built-ins declaration provider.
    pub fn without_library_provider(mut self) -> Self {
        self.without_library_provider = true;
        self
    }

    pub(crate) fn libraries(
        self,
        platform: &dyn crate::libraries::SemanticPlatform,
    ) -> &dyn crate::libraries::SemanticPlatform {
        if self.without_library_provider {
            &EMPTY_FRAGMENT_LIBRARIES
        } else {
            platform
        }
    }

    /// The module name a diagnostic uses for a declaration written in this fragment.
    pub fn with_name(mut self, name: &str) -> Self {
        self.name = Some(crate::types::intern(name));
        self
    }

    /// The declared fragment name, when the caller supplied one.
    pub fn name(self) -> Option<&'static str> {
        self.name
    }

    /// Whether a source in `from` sees a declaration of a source in `declared_in`. A source outside
    /// every fragment is seen by, and sees, every source.
    pub fn sees(from: Option<Self>, declared_in: Option<Self>) -> bool {
        match (from, declared_in) {
            (Some(from), Some(declared_in)) => from.visible & declared_in.member != 0,
            _ => true,
        }
    }
}

/// A metadata source session may have no library provider, including no language built-ins.
struct EmptyFragmentLibraries;

static EMPTY_FRAGMENT_LIBRARIES: EmptyFragmentLibraries = EmptyFragmentLibraries;

impl crate::symbol_source::SymbolSource for EmptyFragmentLibraries {
    fn symbols(
        &self,
        _: crate::symbol_source::SymbolNamespace,
        _: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        std::sync::Arc::new(crate::libraries::ResolvedSymbols::default())
    }
}

impl crate::libraries::SemanticPlatform for EmptyFragmentLibraries {}

/// A top-level `expect` function or property that a common source binds by its own signature, and
/// the source of the `actual` that replaces it everywhere that `actual` is seen.
#[derive(Clone, Copy)]
pub(crate) struct ReplacedExpect {
    pub(crate) expect: crate::fir::DeclarationId,
    pub(crate) actual: crate::fir::DeclarationId,
    pub(crate) actual_source: u32,
}

/// The dependency callable an actual typealias supplies for one expect member.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ActualizedAliasCallable {
    pub(crate) external: crate::fir::ExternalCallableId,
    pub(crate) receiver: crate::types::Ty,
}

/// A top-level `actual` that stands for an `expect` declared in another source.
pub(crate) struct ExpectStandIn {
    pub(crate) actual: crate::fir::DeclarationId,
    /// The source declaring the `expect`.
    pub(crate) expect_source: u32,
}

/// Each source file's [`SourceFragment`], by source index, and the `expect` each top-level
/// `actual` stands for: a source that sees the `expect` sees the `actual` that replaces it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SourceFragments {
    fragments: Vec<Option<SourceFragment>>,
    compiled_leaf_source: Option<u32>,
    /// Each `actual` and the sources of every `expect` it actualizes: a refined hierarchy can
    /// declare the same `expect` in several fragments (`ExpectRefinement`).
    expect_sources: crate::fx_hash::HashMap<crate::fir::DeclarationId, Vec<u32>>,
    alias_sources: crate::fx_hash::HashMap<crate::types::TypeName, u32>,
    actualized_alias_callables:
        crate::fx_hash::HashMap<crate::fir::DeclarationId, ActualizedAliasCallable>,
    /// The identities an `expect` classifier shares with the `actual typealias` actualizing it.
    aliased_expects: crate::fx_hash::HashSet<crate::types::TypeName>,
    /// Complete checked declaration pairs, including declarations inside actualized classifiers.
    actualized_declarations:
        crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::DeclarationId>,
    /// The actual's source where a retained top-level expect is shadowed during source resolution.
    replaced_expects: crate::fx_hash::HashMap<crate::fir::DeclarationId, u32>,
}

impl SourceFragments {
    pub fn new(fragments: impl IntoIterator<Item = Option<SourceFragment>>) -> Self {
        let fragments: Vec<_> = fragments.into_iter().collect();
        let members = fragments
            .iter()
            .flatten()
            .fold(0, |members, fragment| members | fragment.member);
        let compiled_leaf_source = fragments
            .iter()
            .position(|fragment| {
                fragment.is_some_and(|fragment| fragment.visible & members == members)
            })
            .map(|index| u32::try_from(index).expect("too many source files"));
        Self {
            fragments,
            compiled_leaf_source,
            expect_sources: Default::default(),
            alias_sources: Default::default(),
            actualized_alias_callables: Default::default(),
            aliased_expects: Default::default(),
            actualized_declarations: Default::default(),
            replaced_expects: Default::default(),
        }
    }

    pub(crate) fn publish_actualized_alias_callables(
        &mut self,
        callables: crate::fx_hash::HashMap<crate::fir::DeclarationId, ActualizedAliasCallable>,
    ) {
        self.actualized_alias_callables = callables;
    }

    pub(crate) fn actualized_alias_callable(
        &self,
        id: crate::fir::DeclarationId,
    ) -> Option<ActualizedAliasCallable> {
        self.actualized_alias_callables.get(&id).copied()
    }

    pub(crate) fn has_library_provider(&self, source: u32) -> bool {
        self.fragments
            .get(source as usize)
            .copied()
            .flatten()
            .is_none_or(|fragment| !fragment.without_library_provider)
    }

    pub(crate) fn libraries<'a>(
        &self,
        source: u32,
        platform: &'a dyn crate::libraries::SemanticPlatform,
    ) -> &'a dyn crate::libraries::SemanticPlatform {
        if self.has_library_provider(source) {
            platform
        } else {
            &EMPTY_FRAGMENT_LIBRARIES
        }
    }

    /// Record the top-level `expect` functions and properties a common source binds by its own
    /// signature. Published before signature collection, which tells an `expect` and the `actual`
    /// replacing it from two conflicting declarations.
    pub(crate) fn publish_replaced_expects(
        &mut self,
        replaced_expects: impl IntoIterator<Item = ReplacedExpect>,
    ) {
        for ReplacedExpect {
            expect,
            actual,
            actual_source,
        } in replaced_expects
        {
            self.actualized_declarations.insert(expect, actual);
            self.replaced_expects.insert(expect, actual_source);
        }
    }

    /// Record the source of the `expect` each `actual` declaration actualizes. An
    /// `actual typealias` stands for no `expect`: a common source types the `expect` classifier
    /// as its own, and only the platform fragments see the alias.
    pub(crate) fn publish_expect_sources(
        &mut self,
        expect_sources: impl IntoIterator<Item = ExpectStandIn>,
        aliased_expects: impl IntoIterator<Item = crate::types::TypeName>,
    ) {
        self.aliased_expects.extend(aliased_expects);
        if self.fragments.iter().any(Option::is_some) {
            for ExpectStandIn {
                actual,
                expect_source,
            } in expect_sources
            {
                let sources = self.expect_sources.entry(actual).or_default();
                if !sources.contains(&expect_source) {
                    sources.push(expect_source);
                }
            }
        }
    }

    /// Record the source declaring each top-level `typealias` identity.
    pub(crate) fn publish_alias_sources(
        &mut self,
        alias_sources: impl IntoIterator<Item = (crate::types::TypeName, u32)>,
    ) {
        if self.fragments.iter().any(Option::is_some) {
            self.alias_sources.extend(alias_sources);
        }
    }

    /// Whether source `from` sees `identity`, an `expect` classifier, as the `actual typealias`
    /// actualizing it: a platform source does, and types the classifier as the alias's target.
    /// A common source types it as its own classifier.
    /// Whether an `actual typealias` actualizes the `expect` classifier `identity`.
    pub(crate) fn is_aliased_expect(&self, identity: crate::types::TypeName) -> bool {
        self.aliased_expects.contains(&identity)
    }

    pub(crate) fn actualizes_expect(
        &self,
        from: Option<u32>,
        identity: crate::types::TypeName,
    ) -> bool {
        !self.aliased_expects.is_empty()
            && self.aliased_expects.contains(&identity)
            && self.sees_alias(from, identity)
    }

    /// Whether `declaration` is a top-level `expect` that an `actual` replaces wherever the
    /// `actual` is seen: the two are one declaration, not two overloads.
    pub(crate) fn is_replaced_expect(&self, declaration: crate::fir::DeclarationId) -> bool {
        self.replaced_expects.contains_key(&declaration)
    }

    /// Select the visible expect declaration closest to the use site in the fragment hierarchy.
    pub(crate) fn visible_expect<T>(
        &self,
        from: Option<u32>,
        candidates: impl IntoIterator<Item = (crate::fir::DeclarationId, u32, T)>,
    ) -> Option<T> {
        let mut selected = None;
        for (declaration, source, candidate) in candidates {
            if self.sees(from, Some(source), Some(declaration))
                && selected
                    .as_ref()
                    .is_none_or(|(previous, _)| self.sees(Some(source), Some(*previous), None))
            {
                selected = Some((source, candidate));
            }
        }
        selected.map(|(_, candidate)| candidate)
    }

    /// The `actual` replacing the `expect` `declaration` a common source bound, when it is one.
    pub(crate) fn replacing_actual(
        &self,
        declaration: crate::fir::DeclarationId,
    ) -> Option<crate::fir::DeclarationId> {
        self.is_replaced_expect(declaration)
            .then(|| self.actualized_declaration(declaration))
            .flatten()
    }

    pub(crate) fn publish_actualized_declarations(
        &mut self,
        pairs: impl IntoIterator<Item = crate::fir::ActualizedDeclarationPair>,
    ) {
        self.actualized_declarations
            .extend(pairs.into_iter().map(|pair| (pair.expect, pair.actual)));
    }

    /// The platform declarations paired by actualization, including source type aliases.
    pub(crate) fn actual_declarations(
        &self,
    ) -> impl Iterator<Item = crate::fir::DeclarationId> + '_ {
        self.actualized_declarations.values().copied()
    }

    /// Resolve a checked expect identity to its paired platform declaration.
    pub(crate) fn actualized_declaration(
        &self,
        expect: crate::fir::DeclarationId,
    ) -> Option<crate::fir::DeclarationId> {
        self.actualized_declarations.get(&expect).copied()
    }

    /// A source of the compiled leaf sees every fragment of this compilation. Source-level
    /// checking keeps its own fragment; generated declarations can use the leaf's actual surface.
    pub(crate) fn compiled_leaf_source(&self) -> Option<u32> {
        self.compiled_leaf_source
    }

    /// Whether a reference in source `from` sees the `typealias` `identity`.
    pub(crate) fn sees_alias(&self, from: Option<u32>, identity: crate::types::TypeName) -> bool {
        self.sees(from, self.alias_sources.get(&identity).copied(), None)
    }

    pub(crate) fn has_fragment(&self, source: u32) -> bool {
        self.fragments
            .get(source as usize)
            .is_some_and(Option::is_some)
    }

    /// Whether a reference in source `from` sees `declaration` of source `declared_in`. A
    /// reference outside every file, or a declaration outside every source, is unrestricted; an
    /// `actual` is seen where the `expect` it actualizes is.
    pub(crate) fn sees(
        &self,
        from: Option<u32>,
        declared_in: Option<u32>,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> bool {
        if let Some(&actual_source) =
            declaration.and_then(|declaration| self.replaced_expects.get(&declaration))
        {
            let fragment =
                |source: Option<u32>| self.fragments.get(source? as usize).copied().flatten();
            if from.is_none() || SourceFragment::sees(fragment(from), fragment(Some(actual_source)))
            {
                return false;
            }
        }
        let fragment =
            |source: Option<u32>| self.fragments.get(source? as usize).copied().flatten();
        match declaration.and_then(|declaration| self.expect_sources.get(&declaration)) {
            // An `actual` is seen wherever any of the `expect`s it actualizes is.
            Some(expect_sources) => expect_sources
                .iter()
                .any(|&source| SourceFragment::sees(fragment(from), fragment(Some(source)))),
            None => SourceFragment::sees(fragment(from), fragment(declared_in)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SourceInput<'a> {
    pub kind: SourceKind,
    pub text: &'a str,
    /// This file belongs to a common source set folded into a platform compilation through
    /// multiplatform `dependsOn`. Optional expectations without a target actual are visible only
    /// in such files.
    pub is_common: bool,
    /// The refined multiplatform fragment this file belongs to, when the caller compiles a fragment
    /// hierarchy as its platform leaf. A file without one sees, and is seen by, every file.
    pub fragment: Option<SourceFragment>,
    /// Source-file stem when the caller has one. Declaration identities whose language-defined
    /// generated name is file-scoped must be assigned before signature collection, so the frontend
    /// cannot recover this later from an emitted facade name.
    pub file_stem: Option<&'a str>,
    /// The script definition a script compiles against: kotlinc's standard one when `None`.
    pub script_definition: Option<&'a crate::script_definitions::ScriptDefinition>,
}

impl<'a> SourceInput<'a> {
    pub fn new(kind: SourceKind, text: &'a str) -> Self {
        Self {
            kind,
            text,
            is_common: false,
            fragment: None,
            file_stem: None,
            script_definition: None,
        }
    }

    pub fn common(mut self) -> Self {
        self.is_common = true;
        self
    }

    pub fn with_fragment(mut self, fragment: SourceFragment) -> Self {
        self.fragment = Some(fragment);
        self
    }

    pub fn with_file_stem(mut self, file_stem: &'a str) -> Self {
        self.file_stem = Some(file_stem);
        self
    }

    pub fn with_script_definition(
        mut self,
        definition: &'a crate::script_definitions::ScriptDefinition,
    ) -> Self {
        self.script_definition = Some(definition);
        self
    }

    pub fn kotlin(text: &'a str) -> Self {
        Self::new(SourceKind::Kotlin, text)
    }

    pub fn kotlin_script(text: &'a str) -> Self {
        Self::new(SourceKind::KotlinScript, text)
    }

    pub fn java(text: &'a str) -> Self {
        Self::new(SourceKind::Java, text)
    }
}

pub const SUPPORTED_EXTENSIONS: &[&str] = &["kt", "kts", "java"];

pub fn kind(path: &Path) -> Option<SourceKind> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("kt") => Some(SourceKind::Kotlin),
        Some("kts") => Some(SourceKind::KotlinScript),
        Some("java") => Some(SourceKind::Java),
        _ => None,
    }
}

pub fn is_supported_path(path: &Path) -> bool {
    kind(path).is_some()
}

pub fn is_batch_compilable_path(path: &Path) -> bool {
    kind(path).is_some_and(SourceKind::is_batch_compilable)
}

pub fn dependency_candidates(kind: SourceKind, text: &str) -> Vec<String> {
    let mut candidates = match kind {
        SourceKind::Java => java_dependency_candidates(text),
        SourceKind::Kotlin | SourceKind::KotlinScript => kotlin_dependency_candidates(text),
    };
    candidates.sort();
    candidates.dedup();
    candidates
}

fn kotlin_dependency_candidates(text: &str) -> Vec<String> {
    let mut diagnostics = crate::diag::DiagSink::new();
    let tokens = crate::lexer::lex(text, &mut diagnostics);
    // Package and import directives are read from tokens. The file AST is not needed to name the
    // dependencies a source can pull in, and scripts use the same directives as files.
    let header = scan_file_imports(text, &tokens);
    candidates_from_header(text, &tokens, &header)
}

struct ScannedImport {
    path: String,
    wildcard: bool,
    imported_name: Option<String>,
}

struct ScannedFileHeader {
    package: Option<String>,
    imports: Vec<ScannedImport>,
}

/// The same token-only preamble consumed by the syntax parser and name lexer.
fn scan_file_imports(text: &str, tokens: &[crate::token::Token]) -> ScannedFileHeader {
    let header = crate::token::file_header::from_tokens(text, tokens);
    ScannedFileHeader {
        package: header.package,
        imports: header
            .imports
            .into_iter()
            .map(|import| ScannedImport {
                path: import.path,
                wildcard: import.wildcard,
                imported_name: import.imported_name,
            })
            .collect(),
    }
}

fn candidates_from_header(
    text: &str,
    tokens: &[crate::token::Token],
    header: &ScannedFileHeader,
) -> Vec<String> {
    use crate::token::TokenKind;

    let mut candidates = header
        .imports
        .iter()
        .map(|import| {
            let mut path = import.path.clone();
            if import.wildcard {
                path.push_str(".*");
            }
            path
        })
        .collect::<Vec<_>>();
    let wildcard_imports = header
        .imports
        .iter()
        .filter(|import| import.wildcard)
        .map(|import| import.path.as_str())
        .collect::<Vec<_>>();
    for token in tokens {
        let name = token.text(text);
        if token.kind == TokenKind::Ident && name.chars().next().is_some_and(char::is_uppercase) {
            let explicitly_imported = header
                .imports
                .iter()
                .any(|import| import.imported_name.as_deref() == Some(name));
            if !explicitly_imported {
                if let Some(package) = &header.package {
                    candidates.push(format!("{package}.{name}"));
                }
                for package in &wildcard_imports {
                    candidates.push(format!("{package}.{name}"));
                }
            }
        }
    }

    let mut start = 0;
    while start < tokens.len() {
        if tokens[start].kind != TokenKind::Ident {
            start += 1;
            continue;
        }
        let mut end = start;
        while tokens
            .get(end + 1)
            .is_some_and(|token| token.kind == TokenKind::Dot)
            && tokens
                .get(end + 2)
                .is_some_and(|token| token.kind == TokenKind::Ident)
        {
            end += 2;
        }
        if end > start {
            candidates.push(
                tokens[start..=end]
                    .iter()
                    .map(|token| token.text(text))
                    .collect(),
            );
        }
        start = end + 1;
    }
    candidates
}

fn java_dependency_candidates(text: &str) -> Vec<String> {
    let Some(file) = crate::java_source::parse_source_file(text) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for import in &file.imports {
        if import.is_static {
            let owner = if import.wildcard {
                import.path.as_str()
            } else {
                import.path.rsplit_once('.').map_or("", |(owner, _)| owner)
            };
            candidates.push(owner.to_string());
        } else if import.wildcard {
            candidates.push(format!("{}.*", import.path));
        } else {
            candidates.push(import.path.clone());
        }
    }
    for reference in &file.references {
        let head = reference.path.split('.').next().unwrap_or_default();
        if file.imports.iter().any(|import| {
            !import.is_static
                && !import.wildcard
                && (import.path == reference.path || import.path.rsplit('.').next() == Some(head))
        }) {
            continue;
        }
        if reference.path.contains('.') {
            candidates.push(reference.path.clone());
        }
        if !file.package.is_empty() {
            candidates.push(format!(
                "{}.{}",
                file.package.replace('/', "."),
                reference.path
            ));
        }
        for import in &file.imports {
            if !import.is_static && import.wildcard {
                candidates.push(format!("{}.{}", import.path, reference.path));
            }
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_source_paths() {
        assert!(is_supported_path(Path::new("Main.kt")));
        assert!(is_supported_path(Path::new("build.gradle.kts")));
        assert!(is_supported_path(Path::new("Main.java")));
        assert!(!is_supported_path(Path::new("README.md")));
        assert!(is_batch_compilable_path(Path::new("Main.kt")));
        assert!(is_batch_compilable_path(Path::new("Main.java")));
        assert!(is_batch_compilable_path(Path::new("script.kts")));
        assert_eq!(
            SourceKind::from_wire_code(SourceKind::KotlinScript.wire_code()),
            Some(SourceKind::KotlinScript)
        );
        assert_eq!(SourceKind::from_wire_code(u8::MAX), None);
    }

    #[test]
    fn dependency_candidates_ignore_comments_and_resolve_source_context() {
        assert_eq!(
            dependency_candidates(
                SourceKind::Kotlin,
                "package p\n// q.Ignored\nimport q.Base\nfun use(x: Widget): Base = Base()",
            ),
            ["p.Widget", "q.Base"]
        );
        assert_eq!(
            dependency_candidates(
                SourceKind::Java,
                "package p; // import q.Ignored;\nimport q.Base; class Use extends Local {}",
            ),
            ["p.Local", "q.Base"]
        );
    }

    #[test]
    fn dependency_candidates_follow_file_directives_not_nested_ones() {
        let source = "\
@file:JvmName(\"Demo\")
package demo
import q.Widget as Renamed
import r.*
fun use(x: Local): Renamed = helper(java.util.List::class)
fun hidden() {
    import q.Nested
    import hidden.*
    val value: Shown = value
}
val text = \"import q.Quoted\"
";
        let candidates = dependency_candidates(SourceKind::Kotlin, source);
        assert!(candidates.iter().any(|candidate| candidate == "q.Widget"));
        assert!(candidates.iter().any(|candidate| candidate == "r.*"));
        assert!(candidates
            .iter()
            .any(|candidate| candidate == "java.util.List"));
        assert!(candidates.iter().any(|candidate| candidate == "demo.Local"));
        assert!(candidates.iter().any(|candidate| candidate == "demo.Shown"));
        assert!(
            !candidates.iter().any(|candidate| {
                candidate == "demo.Renamed"
                    || candidate == "r.Renamed"
                    || candidate == "hidden.*"
                    || candidate.contains("Quoted")
            }),
            "{candidates:?}"
        );
    }

    #[test]
    fn scanned_dependency_candidates_match_the_parser() {
        let sources = [
            "package p\n// q.Ignored\nimport q.Base\nfun use(x: Widget): Base = Base()",
            "package\nclass Foo\nfun use(x: Widget) = x",
            "@file:JvmName(\"Demo\")\npackage\npackage demo\nimport a.B\nfun use(x: T) = x",
            "package demo\nimport q.Widget as Renamed\nimport r.*\nfun use(x: Local) = java.util.List::class",
            "package p\nimport q.Top\nfun f() {\n    import q.Hidden\n    import q.*\n    val x: Shown = x\n}\n",
            "package p\nval text = \"import q.Hidden\"\nimport q.Shown\nfun use(x: Widget) = x",
            "fun render() = 1\nimport q.Later\nval value: Shown = value\n",
            "package p\nclass Outer {\n    import q.Inner\n}\nimport q.After\nfun use(x: Shown) = x\n",
            // Only the file preamble owns import directives; declaration bodies keep ordinary names.
            "package p\nimport q.Shown\nval import = Shown()\nfun use(import: Widget) = import\n",
            "package p; import q.Semi\nfun use(x: Semi) = x\n",
            "package p import q.Same import r.Other as Alias\nfun use(x: Same) = Alias()\n",
            "@file:Suppress(\"unused\")\nimport q.Shown\nval value = Shown()\n",
            "fun import(value: Int) = value\nimport(1)\n",
            "`import`(1)\n",
            "",
        ];
        for source in sources {
            assert_eq!(
                dependency_candidates(SourceKind::Kotlin, source),
                parsed_dependency_candidates(SourceKind::Kotlin, source),
                "{source}"
            );
            assert_eq!(
                dependency_candidates(SourceKind::KotlinScript, source),
                parsed_dependency_candidates(SourceKind::KotlinScript, source),
                "{source}"
            );
        }
    }

    fn parsed_dependency_candidates(kind: SourceKind, text: &str) -> Vec<String> {
        let mut diagnostics = crate::diag::DiagSink::new();
        let tokens = crate::lexer::lex(text, &mut diagnostics);
        let file = match kind {
            SourceKind::KotlinScript => crate::parser::parse_script_with_features(
                text,
                &tokens,
                &mut diagnostics,
                &crate::features::LangFeatures::default(),
                "script",
                &crate::script_definitions::ScriptDefinition::standard(),
            ),
            _ => crate::parser::parse(text, &tokens, &mut diagnostics),
        };
        let header = ScannedFileHeader {
            package: file.package,
            imports: file
                .import_paths
                .iter()
                .map(|import| ScannedImport {
                    path: import.path(),
                    wildcard: import.wildcard,
                    imported_name: import.imported_name().map(str::to_string),
                })
                .collect(),
        };
        let mut candidates = candidates_from_header(text, &tokens, &header);
        candidates.sort();
        candidates.dedup();
        candidates
    }
}
