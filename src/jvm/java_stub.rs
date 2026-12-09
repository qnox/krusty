//! Java **signature stubs** for Java-source interop.
//!
//! Kotlin-first mixed compilation needs Java *signatures* before javac can run (the Java may
//! reference Kotlin declarations, so javac must come AFTER krusty). This module parses the
//! signature surface of a Java source — package, imports, type declarations, extends/implements,
//! member signatures; never bodies — and emits **stub `.class` files** carrying exactly what
//! krusty's classreader consumes: names, descriptors, access flags, and generic `Signature`
//! attributes. The stubs sit on krusty's compile classpath and are then DISCARDED: javac compiles
//! the real Java against krusty's output, and only javac's classes ship. A stub is never loaded by
//! a JVM, so concrete method bodies are a 2-byte `aconst_null; athrow`.
//!
//! Name resolution is delegated to the caller through a `resolve` callback (candidate internal
//! name → exists?), so the parser holds NO class lists: candidates are the explicit imports, the
//! file's own package, wildcard imports, the root package, and `java.lang` (the language-mandated
//! implicit import) — checked against the caller's world (Kotlin module symbols + classpath).
//! An unresolvable reference type aborts stub generation (`None`): a guessed supertype or
//! parameter type would MIS-COMPILE the Kotlin side, and the callers' contract is skip-not-wrong.
//!
//! The modeled subset includes classes, interfaces, enums, records, annotations, generic
//! signatures, fields, constructors, and methods.

use super::classfile::{
    ClassWriter, CodeBuilder, InnerClassSpec, TypeAnnotation, TypeAnnotationStep,
    TypeAnnotationTarget, ACC_ABSTRACT, ACC_ANNOTATION, ACC_ENUM, ACC_FINAL, ACC_INTERFACE,
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ACC_SUPER,
};
use crate::fx_hash::{HashMap, HashSet};
use crate::java_source::{
    lex_java, parse_raw_file, primitive_desc, resolve_internal_name,
    resolve_internal_name_with_depth, DeclKind, FileCtx, JavaConstant, JavaFieldInitializer,
    Member, RawDecl, ResolvedJavaName, SrcType, SrcWildcard, STUB_DEFAULT,
};
use crate::libraries::{LibConst, LibraryConst};

#[cfg(test)]
use crate::java_source::parse_source_file;

mod member_types;

pub use member_types::{
    EmittedClassesHeaderWorld, JavaHeaderWorld, JavaMemberType, SourceModuleHeaderWorld,
};
use member_types::{MemberTypeLookup, MemberTypes};

/// What a stub does with a type its source names but no classpath entry or source declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StubMode {
    /// Reject the whole source set.
    Strict,
    /// Keep the declaration, and keep the unresolved type under its written name, as kotlinc's Java
    /// model does: `Absent` (even when imported from `missing.dependency`) names the class
    /// `Absent`, which the classpath lacks, so a Kotlin use of it reports the missing class rather
    /// than meeting a fabricated `Object`.
    Lenient,
}

impl StubMode {
    fn is_lenient(self) -> bool {
        self == Self::Lenient
    }
}

/// The internal name of a type reference nothing declares: its written spelling.
fn unresolved_internal(name: &str) -> String {
    name.replace('.', "/")
}

/// Package identity of a type reference that did not resolve to one classifier.
///
/// A resolved classifier is its own internal name. An unresolved or ambiguous reference is not that
/// identity, even when a root-package class is spelled the same way: nesting the written name here
/// keeps `classifier()` from authenticating the placeholder. The segment under this package is the
/// written spelling diagnostics report.
const UNRESOLVED_EVIDENCE_PACKAGE: &str = "~unresolved";

/// The written spelling of an unresolved or ambiguous Java reference stored under
/// [`UNRESOLVED_EVIDENCE_PACKAGE`], or `None` when `class` is an ordinary classifier identity.
pub(crate) fn unresolved_evidence_spelling(class: crate::types::TypeName) -> Option<String> {
    let sentinel = crate::types::type_name(UNRESOLVED_EVIDENCE_PACKAGE);
    let mut parts = Vec::new();
    let mut current = class;
    loop {
        if current == sentinel {
            if parts.is_empty() {
                return None;
            }
            parts.reverse();
            return Some(parts.join("."));
        }
        if current == crate::types::TypeName::ROOT {
            return None;
        }
        parts.push(current.segment());
        current = current.parent()?;
    }
}

/// How a Java type reference resolved, before a stub turns it into a binary name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum JavaTypeLookup {
    /// One classifier.
    Resolved(String),
    /// No declaration has this name.
    Unresolved,
    /// More than one member type is visible. Not a license to pick a same-spelled root class.
    Ambiguous,
}

/// One checked Java header field initialized by a direct reference to another field. The
/// destination uses its physical descriptor. The qualifier retains its lexical import scope only
/// if the target might be a Kotlin file class which has not been published yet.
pub(crate) struct JavaSourceConstantLink {
    pub(crate) owner: String,
    pub(crate) name: String,
    pub(crate) descriptor: String,
    pub(crate) target_owner: JavaConstantQualifier,
    pub(crate) target: String,
}

impl JavaSourceConstantLink {
    pub(crate) fn convert_value(&self, value: &LibraryConst) -> Option<LibConst> {
        JavaConstant::from_library_constant(value)?
            .field_constant(&self.descriptor)
            .and_then(JavaConstant::library_value)
    }
}

pub(crate) enum JavaConstantQualifier {
    Resolved(String),
    FileClass { context: FileCtx, name: String },
}

impl JavaConstantQualifier {
    pub(crate) fn resolve_file_class(&self, exists: &impl Fn(&str) -> bool) -> Option<String> {
        let Self::FileClass { context, name } = self else {
            return None;
        };
        resolve_internal_name(&context.package, &context.imports, name, exists)
    }
}

pub(crate) struct JavaStubHeaders {
    pub(crate) classes: Vec<(String, Vec<u8>)>,
    pub(crate) constant_links: Vec<JavaSourceConstantLink>,
}

/// Generate stub classes for Java sources.
pub fn stub_classes(
    sources: &[(String, String)],
    mode: StubMode,
    world: &dyn JavaHeaderWorld,
) -> Option<Vec<(String, Vec<u8>)>> {
    build_stub_headers(sources, mode, world, false).map(|headers| headers.classes)
}

pub(crate) fn stub_classes_with_constants(
    sources: &[(String, String)],
    mode: StubMode,
    world: &dyn JavaHeaderWorld,
) -> Option<JavaStubHeaders> {
    build_stub_headers(sources, mode, world, true)
}

fn build_stub_headers(
    sources: &[(String, String)],
    mode: StubMode,
    world: &dyn JavaHeaderWorld,
    collect_constant_links: bool,
) -> Option<JavaStubHeaders> {
    // Two passes: collect every declared type's internal name first, so same-compilation Java
    // types resolve against each other regardless of file order.
    let mut parsed: Vec<(FileCtx, Vec<RawDecl>)> = Vec::new();
    for (_, src) in sources {
        let toks = lex_java(src);
        let (ctx, decls, _) = match parse_raw_file(&toks) {
            Some(parsed) => parsed,
            None if mode.is_lenient() => continue,
            None => return None,
        };
        parsed.push((ctx, decls));
    }
    let source_declarations = parsed
        .iter()
        .flat_map(|(_, declarations)| declarations)
        .map(|declaration| declaration.internal.as_str())
        .collect::<HashSet<_>>();
    // This parser-owned graph is the only authority for lexical nesting and the type parameters
    // visible through it. Walking encoded names by splitting `$` would make a legal `$` inside an
    // identifier look like an enclosing declaration.
    let mut declarations_by_internal = HashMap::default();
    let mut contexts_by_internal = HashMap::default();
    for (ctx, declarations) in &parsed {
        for declaration in declarations {
            // Emission keeps the first declaration for a duplicate internal name. Lexical-owner,
            // supertype, and type-variable lookup must consult that same declaration rather than a
            // later duplicate.
            if let std::collections::hash_map::Entry::Vacant(entry) =
                declarations_by_internal.entry(declaration.internal.as_str())
            {
                entry.insert(declaration);
                contexts_by_internal.insert(declaration.internal.as_str(), ctx);
            }
        }
    }
    // Signature/descriptor resolution knows every parsed declaration, including private nested
    // classes: javac emits real class files for them, and a member signature may name one. Only
    // the overlay's emission set excludes them (they are invisible to Kotlin source).
    let resolve_all = |cand: &str| source_declarations.contains(cand) || world.contains(cand);

    let member_types = MemberTypes::new(
        world,
        parsed
            .iter()
            .flat_map(|(_, declarations)| declarations)
            .filter_map(|declaration| {
                Some((
                    (
                        declaration.outer_internal.as_deref()?,
                        declaration.simple_name.as_str(),
                    ),
                    JavaMemberType {
                        internal: declaration.internal.clone(),
                        visibility: crate::jvm::classreader::visibility_of_access(
                            declaration.access,
                        ),
                    },
                ))
            }),
    );
    let mut out = Vec::new();
    let mut constant_links = Vec::new();
    let mut emitted: HashSet<&str> = HashSet::default();
    for (ctx, decls) in &parsed {
        for raw in decls {
            if (raw.outer_internal.is_some() && raw.access & ACC_PRIVATE != 0)
                || !emitted.insert(raw.internal.as_str())
            {
                continue;
            }
            let r = Resolver {
                ctx,
                resolve: &resolve_all,
                mode,
                owner: Some(raw.internal.as_str()),
                declarations_by_internal: &declarations_by_internal,
                contexts_by_internal: &contexts_by_internal,
                member_types: &member_types,
            };
            let type_variables = TypeVariables::for_declaration(raw, &declarations_by_internal);
            match r.emit(raw, &type_variables) {
                Some(bytes) => {
                    out.push((raw.internal.clone(), bytes));
                    if collect_constant_links {
                        constant_links.extend(r.constant_links(raw, &type_variables));
                    }
                }
                None if mode.is_lenient() => continue,
                None => return None,
            }
        }
    }
    Some(JavaStubHeaders {
        classes: out,
        constant_links,
    })
}

#[derive(Clone, Copy)]
struct Resolver<'a> {
    ctx: &'a FileCtx,
    resolve: &'a dyn Fn(&str) -> bool,
    mode: StubMode,
    /// Internal name of the declaration being emitted — member types of the enclosing chain,
    /// declared or inherited, shadow the package (`Proc` inside `Builder` is `Builder$Proc`, JLS
    /// scoping).
    owner: Option<&'a str>,
    /// Parsed internal name → declaration. This supplies both the syntactic enclosing edge and the
    /// enclosing type-parameter scope without interpreting the encoded JVM spelling.
    declarations_by_internal: &'a HashMap<&'a str, &'a RawDecl>,
    /// Parsed internal name → the file context its supertype spellings resolve in.
    contexts_by_internal: &'a HashMap<&'a str, &'a FileCtx>,
    member_types: &'a MemberTypes<'a>,
}

/// Type variables in scope at one source position: the class's, then a member's own. Each level is
/// a declaration's type-parameter list with its leftmost bounds, so a bound is read in the scope
/// that declares it (a method `<T>` does not capture the `T` in a class parameter's bound).
#[derive(Clone)]
struct TypeVariables<'a> {
    levels: Vec<&'a [(String, Option<SrcType>)]>,
}

/// Stable identity of a type parameter within one lexical type-variable scope.
///
/// Source spelling is insufficient: an inner declaration or member may shadow an enclosing type
/// parameter while referring to it indirectly through another parameter's bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScopedTypeVariable {
    level: usize,
    index: usize,
}

impl<'a> TypeVariables<'a> {
    fn for_declaration(
        declaration: &'a RawDecl,
        declarations: &HashMap<&str, &'a RawDecl>,
    ) -> Self {
        let mut levels = Vec::new();
        let mut current = declaration;
        loop {
            levels.push(current.tparams.as_slice());
            if current.outer_internal.is_none()
                || semantic_declaration_access(current) & ACC_STATIC != 0
            {
                break;
            }
            let Some(outer) = current
                .outer_internal
                .as_deref()
                .and_then(|internal| declarations.get(internal).copied())
            else {
                break;
            };
            current = outer;
        }
        levels.reverse();
        Self { levels }
    }

    fn with<'b>(&self, declared: &'b [(String, Option<SrcType>)]) -> TypeVariables<'b>
    where
        'a: 'b,
    {
        let mut levels: Vec<&'b [(String, Option<SrcType>)]> = self.levels.clone();
        levels.push(declared);
        TypeVariables { levels }
    }

    fn contains(&self, name: &str) -> bool {
        self.levels
            .iter()
            .any(|level| level.iter().any(|(declared, _)| declared == name))
    }

    /// The identity and leftmost bound of the innermost type variable `name`, with the scope it is
    /// written in.
    fn bound(&self, name: &str) -> Option<(ScopedTypeVariable, Option<&'a SrcType>, Self)> {
        let level = self
            .levels
            .iter()
            .rposition(|level| level.iter().any(|(declared, _)| declared == name))?;
        let index = self.levels[level]
            .iter()
            .position(|(declared, _)| declared == name)?;
        let bound = self.levels[level][index].1.as_ref();
        Some((
            ScopedTypeVariable { level, index },
            bound,
            Self {
                levels: self.levels[..=level].to_vec(),
            },
        ))
    }
}

/// The declaration flags Java assigns after applying kind-specific implicit modifiers. This is the
/// single semantic source for both the class header and the declaration's `InnerClasses` self entry.
/// Those two classfile locations allow different flag subsets, but must never disagree about whether
/// an enum is final/abstract or whether a member interface, annotation, enum, or record is static.
fn semantic_declaration_access(d: &RawDecl) -> u16 {
    let mut access = d.access
        & (ACC_PUBLIC | ACC_PRIVATE | ACC_PROTECTED | ACC_STATIC | ACC_FINAL | ACC_ABSTRACT);
    let member_static = if d.outer_internal.is_some() {
        ACC_STATIC
    } else {
        0
    };
    match d.kind {
        DeclKind::Enum => {
            access &= !(ACC_FINAL | ACC_ABSTRACT);
            access |= member_static | ACC_ENUM;
            if d.is_abstract {
                access |= ACC_ABSTRACT;
            } else if !d.enum_has_constant_body {
                access |= ACC_FINAL;
            }
        }
        DeclKind::Interface => {
            access &= !ACC_FINAL;
            access |= member_static | ACC_INTERFACE | ACC_ABSTRACT;
        }
        DeclKind::Annotation => {
            access &= !ACC_FINAL;
            access |= member_static | ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION;
        }
        DeclKind::Record => {
            access &= !ACC_ABSTRACT;
            access |= member_static | ACC_FINAL;
        }
        DeclKind::Class => {
            if d.is_abstract {
                access &= !ACC_FINAL;
                access |= ACC_ABSTRACT;
            }
        }
    }
    access
}

/// Project semantic declaration flags onto JVMS `ClassFile.access_flags`. Member-only visibility and
/// `static` live in `InnerClasses`, while every non-interface class header carries `ACC_SUPER`.
fn classfile_header_access(d: &RawDecl, declaration_access: u16) -> u16 {
    let mut access = declaration_access
        & (ACC_PUBLIC | ACC_FINAL | ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION | ACC_ENUM);
    if !d.is_interface() {
        access |= ACC_SUPER;
    }
    access
}

impl Resolver<'_> {
    /// The nullability annotation qualifying the outermost `ty`, as the field descriptor of the
    /// annotation type its spelling resolves to. Stub classfiles publish this normalized provider
    /// fact as a declaration annotation; annotations on array components and nested arguments stay
    /// on their own source type-use paths and therefore cannot qualify the enclosing type.
    fn nullability_annotation(&self, ty: &SrcType) -> Option<String> {
        for spelling in ty.modifier_annotations() {
            let Some((qualifier, descriptor)) = self.resolved_nullability_annotation(spelling)
            else {
                continue;
            };
            // A type-use-only qualifier written in the modifier prefix applies to the component
            // type of an array. Declaration-site qualifiers instead apply to the member itself.
            if qualifier.permits_declaration_site || ty.array == 0 {
                return Some(descriptor);
            }
        }
        let nested_depth = self
            .internal_of_with_depth(&ty.name)
            .map_or(0, |resolved| resolved.nested_depth);
        ty.outer_type_annotations(nested_depth)
            .find_map(|spelling| {
                self.resolved_nullability_annotation(spelling)
                    .map(|(_, descriptor)| descriptor)
            })
    }

    /// The nullability qualifiers on the types written inside `ty`'s type arguments, as the type
    /// annotations a classfile states them with: `Holder<@Nullable String, ? extends @NonNull T>`
    /// qualifies `[Argument(0)]` and `[Argument(1), WildcardBound]`. A classifier a qualifying type
    /// encloses (`Outer<A>.Inner<B>`) and an array element are addressed by path steps the stub does
    /// not write, so their arguments stay unqualified.
    fn argument_type_annotations(
        &self,
        ty: &SrcType,
        target: TypeAnnotationTarget,
    ) -> Vec<TypeAnnotation> {
        let mut annotations = Vec::new();
        self.collect_argument_type_annotations(ty, target, &mut Vec::new(), &mut annotations);
        annotations
    }

    fn collect_argument_type_annotations(
        &self,
        ty: &SrcType,
        target: TypeAnnotationTarget,
        path: &mut Vec<TypeAnnotationStep>,
        out: &mut Vec<TypeAnnotation>,
    ) {
        // The arguments belong to the last written segment; a package-qualified spelling
        // (`java.util.List<...>`) has segments before it. A nested classifier or an enclosing
        // type with arguments of its own is addressed by path steps the stub does not write.
        let (Some((segment, enclosing)), 0, true) = (
            ty.segments.split_last(),
            ty.array,
            self.written_through_static_members(&ty.name),
        ) else {
            return;
        };
        if enclosing.iter().any(|segment| !segment.args.is_empty()) {
            return;
        }
        for (index, argument) in segment.args.iter().enumerate() {
            let Ok(index) = u8::try_from(index) else {
                return;
            };
            let depth = path.len();
            path.push(TypeAnnotationStep::Argument(index));
            if argument.wildcard.is_some() {
                path.push(TypeAnnotationStep::WildcardBound);
            }
            let nested_depth = self
                .internal_of_with_depth(&argument.name)
                .map_or(0, |resolved| resolved.nested_depth);
            if let Some((_, descriptor)) = argument
                .outer_type_annotations(nested_depth)
                .find_map(|spelling| self.resolved_nullability_annotation(spelling))
            {
                out.push(TypeAnnotation {
                    target,
                    path: path.clone(),
                    annotation: descriptor,
                });
            }
            self.collect_argument_type_annotations(argument, target, path, out);
            path.truncate(depth);
        }
    }

    /// Whether `name` reaches its classifier through static member classes only (`Api.Holder`,
    /// not `Outer<A>.Inner`). A static member contributes no `type_path` step, so the arguments of
    /// `Api.Holder<@Nullable String>` are addressed exactly like those of a top-level class; an
    /// inner class would need an inner-type step the stub does not write. A classifier outside this
    /// source set is not known to be static.
    fn written_through_static_members(&self, name: &str) -> bool {
        let Some(resolved) = self.internal_of_with_depth(name) else {
            return true;
        };
        let mut internal = resolved.internal.as_str();
        for _ in 0..resolved.nested_depth {
            let Some(declaration) = self.declarations_by_internal.get(internal) else {
                return false;
            };
            if semantic_declaration_access(declaration) & ACC_STATIC == 0 {
                return false;
            }
            let Some(outer) = declaration.outer_internal.as_deref() else {
                return false;
            };
            internal = outer;
        }
        true
    }

    fn resolved_nullability_annotation(
        &self,
        spelling: &str,
    ) -> Option<(
        super::java_nullability_qualifiers::NullabilityQualifier,
        String,
    )> {
        let internal = self.internal_of(spelling)?;
        let qualifier = super::java_nullability_qualifiers::nullability_qualifier(
            crate::types::type_name(&internal),
        )?;
        Some((qualifier, format!("L{internal};")))
    }

    fn internal_of(&self, name: &str) -> Option<String> {
        self.internal_of_with_depth(name)
            .map(|resolved| resolved.internal)
    }

    /// The internal name a type reference carries in a stub.
    ///
    /// A unique classifier keeps its internal name. An unresolved or ambiguous reference is not a
    /// classifier identity: lenient mode keeps the written spelling only when that spelling is not
    /// already a resolved class, and otherwise nests it under [`UNRESOLVED_EVIDENCE_PACKAGE`] so a
    /// root-package class of the same spelling cannot satisfy it.
    fn type_internal(&self, name: &str) -> Option<String> {
        match self.lookup_type(name) {
            JavaTypeLookup::Resolved(internal) => Some(internal),
            JavaTypeLookup::Unresolved | JavaTypeLookup::Ambiguous if self.mode.is_lenient() => {
                Some(self.unresolved_evidence(name))
            }
            JavaTypeLookup::Unresolved | JavaTypeLookup::Ambiguous => None,
        }
    }

    /// Written spelling of a reference that is not a resolved classifier.
    ///
    /// When that spelling is already some class's internal name, the reference cannot use it: the
    /// class reader would treat the descriptor as that class.
    fn unresolved_evidence(&self, name: &str) -> String {
        let written = unresolved_internal(name);
        if (self.resolve)(&written) {
            format!("{UNRESOLVED_EVIDENCE_PACKAGE}/{written}")
        } else {
            written
        }
    }

    fn constant_links(
        &self,
        declaration: &RawDecl,
        type_variables: &TypeVariables<'_>,
    ) -> Vec<JavaSourceConstantLink> {
        declaration
            .fields
            .iter()
            .enumerate()
            .filter_map(|(index, (name, ty, access, initializer))| {
                let Some(JavaFieldInitializer::FieldReference {
                    qualifier,
                    name: target,
                }) = initializer
                else {
                    return None;
                };
                if !declaration.is_interface()
                    && access & (ACC_STATIC | ACC_FINAL) != (ACC_STATIC | ACC_FINAL)
                {
                    return None;
                }
                if declaration
                    .fields
                    .iter()
                    .filter(|(candidate, ..)| candidate == name)
                    .nth(1)
                    .is_some()
                {
                    return None;
                }
                let descriptor = self.desc(ty, type_variables)?;
                if !matches!(
                    descriptor.as_str(),
                    "Z" | "B" | "S" | "C" | "I" | "J" | "F" | "D" | "Ljava/lang/String;"
                ) {
                    return None;
                }
                let target_owner = match qualifier {
                    None => {
                        // A simple name referring to a later field in the same class is an illegal
                        // forward reference. Leave inherited and statically imported names to the
                        // full Java name resolver rather than guessing their owner.
                        declaration.fields[..index]
                            .iter()
                            .any(|(name, ..)| name == target)
                            .then(|| {
                                JavaConstantQualifier::Resolved(declaration.internal.clone())
                            })?
                    }
                    Some(qualifier) => {
                        let head = qualifier.split('.').next()?;
                        // This header pass can rule out a value qualifier only when it can
                        // account for every visible field with this spelling.
                        if type_variables.contains(head)
                            || declaration.fields.iter().any(|(name, ..)| name == head)
                            || declaration.enum_constants.iter().any(|name| name == head)
                            || declaration
                                .record_components
                                .iter()
                                .any(|(name, ..)| name == head)
                            || declaration.superclass.is_some()
                            || !declaration.interfaces.is_empty()
                            || declaration.outer_internal.is_some()
                            || self.ctx.imports.iter().any(|import| {
                                import.is_static
                                    && (import.wildcard
                                        || import.path.rsplit('.').next() == Some(head))
                            })
                        {
                            return None;
                        }
                        match self.lookup_type(qualifier) {
                            JavaTypeLookup::Resolved(owner) => {
                                JavaConstantQualifier::Resolved(owner)
                            }
                            JavaTypeLookup::Unresolved => JavaConstantQualifier::FileClass {
                                context: self.ctx.clone(),
                                name: qualifier.clone(),
                            },
                            JavaTypeLookup::Ambiguous => return None,
                        }
                    }
                };
                Some(JavaSourceConstantLink {
                    owner: declaration.internal.clone(),
                    name: name.clone(),
                    descriptor,
                    target_owner,
                    target: target.clone(),
                })
            })
            .collect()
    }

    fn lookup_type(&self, name: &str) -> JavaTypeLookup {
        let Some(resolved) = self.internal_of_with_depth(name) else {
            return if self.member_reference_is_ambiguous(name) {
                JavaTypeLookup::Ambiguous
            } else {
                JavaTypeLookup::Unresolved
            };
        };
        JavaTypeLookup::Resolved(resolved.internal)
    }

    /// Whether a member-type lookup of `name` is ambiguous, including a qualified segment.
    ///
    /// `internal_of_with_depth` answers `None` for both "nothing declares this" and "two member
    /// types do". Those are not the same fact: only the second must stay ambiguous when a
    /// root-package class happens to use the spelling.
    fn member_reference_is_ambiguous(&self, name: &str) -> bool {
        let mut segments = name.split('.');
        let Some(head) = segments.next() else {
            return false;
        };
        for current in self.lexical_owners() {
            match self.member_type(current, head) {
                MemberTypeLookup::Ambiguous => return true,
                MemberTypeLookup::Found(mut internal) => {
                    for segment in segments {
                        match self.qualified_member_type(&internal, segment) {
                            MemberTypeLookup::Ambiguous => return true,
                            MemberTypeLookup::Found(member) => internal = member,
                            MemberTypeLookup::Absent => return false,
                        }
                    }
                    return false;
                }
                MemberTypeLookup::Absent => {}
            }
        }
        false
    }

    fn internal_of_with_depth(&self, name: &str) -> Option<ResolvedJavaName> {
        let mut segments = name.split('.');
        let head = segments.next()?;
        for current in self.lexical_owners() {
            match self.member_type(current, head) {
                MemberTypeLookup::Found(mut internal) => {
                    let mut nested_depth = 0;
                    for segment in segments {
                        let MemberTypeLookup::Found(member) =
                            self.qualified_member_type(&internal, segment)
                        else {
                            return None;
                        };
                        internal = member;
                        nested_depth += 1;
                    }
                    return Some(ResolvedJavaName {
                        internal,
                        nested_depth,
                    });
                }
                MemberTypeLookup::Ambiguous => return None,
                MemberTypeLookup::Absent => {}
            }
        }
        resolve_internal_name_with_depth(&self.ctx.package, &self.ctx.imports, name, self.resolve)
    }

    /// The member type `name` of `class`, declared or inherited, as code in this file sees it.
    fn member_type(&self, class: &str, name: &str) -> MemberTypeLookup {
        self.member_types
            .lookup(class, name, &|source| self.source_supertypes(source))
    }

    fn qualified_member_type(&self, class: &str, name: &str) -> MemberTypeLookup {
        self.member_types.lookup_qualified(
            class,
            name,
            &|source| self.source_supertypes(source),
            &|declaring, visibility| self.member_type_accessible(declaring, visibility),
        )
    }

    fn lexical_owners(&self) -> impl Iterator<Item = &str> {
        std::iter::successors(self.owner, |owner| {
            self.declarations_by_internal
                .get(*owner)
                .and_then(|declaration| declaration.outer_internal.as_deref())
        })
    }

    fn member_type_accessible(
        &self,
        declaring: &str,
        visibility: crate::types::Visibility,
    ) -> bool {
        use crate::types::Visibility;
        let same_package = declaring
            .rsplit_once('/')
            .map_or("", |(package, _)| package)
            == self.ctx.package;
        match visibility {
            Visibility::Public | Visibility::Internal => true,
            Visibility::PackagePrivate => same_package,
            Visibility::Private => {
                // A source nest is the parser's enclosing graph. A legal `$` in a top-level
                // identifier never invents an enclosing declaration or grants private access.
                let mut declaring_nest = declaring;
                while let Some(outer) = self
                    .declarations_by_internal
                    .get(declaring_nest)
                    .and_then(|declaration| declaration.outer_internal.as_deref())
                {
                    declaring_nest = outer;
                }
                self.lexical_owners().last() == Some(declaring_nest)
            }
            Visibility::Protected => {
                same_package
                    || self.lexical_owners().any(|owner| {
                        self.member_types
                            .is_subclass_of(owner, declaring, &|source| {
                                self.source_supertypes(source)
                            })
                    })
            }
        }
    }

    /// A parsed source declaration's direct supertypes, resolved in its own file and in the scope
    /// that encloses it. `None` for a classifier these sources do not declare.
    fn source_supertypes(&self, class: &str) -> Option<Vec<String>> {
        let declaration = self.declarations_by_internal.get(class).copied()?;
        let ctx = self.contexts_by_internal.get(class).copied()?;
        let enclosing = Resolver {
            ctx,
            owner: declaration.outer_internal.as_deref(),
            ..*self
        };
        Some(
            declaration
                .superclass
                .iter()
                .chain(&declaration.interfaces)
                .filter_map(|supertype| enclosing.internal_of(&supertype.name))
                .collect(),
        )
    }

    /// Erased JVM descriptor of a source type (JLS §4.6). `None` if a reference type doesn't
    /// resolve.
    fn desc(&self, t: &SrcType, tparams: &TypeVariables<'_>) -> Option<String> {
        self.erased_desc(t, tparams, &mut Vec::new())
    }

    /// A type variable erases to the erasure of its leftmost bound, `Object` when it has none; a
    /// bound that is itself a type variable is erased in turn (`<A, B extends A>` erases `B` to
    /// `Object`). `erasing` holds the variables being expanded: javac rejects a cyclic bound.
    fn erased_desc<'t>(
        &self,
        t: &'t SrcType,
        tparams: &TypeVariables<'t>,
        erasing: &mut Vec<ScopedTypeVariable>,
    ) -> Option<String> {
        let mut s = "[".repeat(t.array as usize);
        if let Some(p) = primitive_desc(&t.name) {
            s.push_str(p);
        } else if let Some((parameter, bound, bound_scope)) = tparams.bound(&t.name) {
            match bound {
                None => s.push_str("Ljava/lang/Object;"),
                Some(_) if erasing.contains(&parameter) => {
                    if !self.mode.is_lenient() {
                        return None;
                    }
                    s.push_str("Ljava/lang/Object;");
                }
                Some(bound) => {
                    erasing.push(parameter);
                    let erased = self.erased_desc(bound, &bound_scope, erasing);
                    erasing.pop();
                    s.push_str(&erased?);
                }
            }
        } else {
            s.push('L');
            s.push_str(&self.type_internal(&t.name)?);
            s.push(';');
            for a in t.arguments() {
                self.resolves(a, tparams)?;
            }
        }
        Some(s)
    }

    /// Whether every classifier a type argument names resolves. Erasure drops the arguments, but a
    /// strict stub must still reject an unknown type rather than guess it.
    fn resolves(&self, t: &SrcType, tparams: &TypeVariables<'_>) -> Option<()> {
        if primitive_desc(&t.name).is_some() || tparams.contains(&t.name) {
            return Some(());
        }
        self.type_internal(&t.name)?;
        for a in t.arguments() {
            self.resolves(a, tparams)?;
        }
        Some(())
    }

    fn append_type_arguments(
        &self,
        output: &mut String,
        arguments: &[SrcType],
        tparams: &TypeVariables<'_>,
    ) -> Option<()> {
        if arguments.is_empty() {
            return Some(());
        }
        output.push('<');
        for argument in arguments {
            // JVMS 4.7.9.1 writes variance before a bound and `*` for an unbounded wildcard.
            match argument.wildcard {
                Some(SrcWildcard::Unbounded) => {
                    output.push('*');
                    continue;
                }
                Some(SrcWildcard::Extends) => output.push('+'),
                Some(SrcWildcard::Super) => output.push('-'),
                None => {}
            }
            output.push_str(&self.sig(argument, tparams)?);
        }
        output.push('>');
        Some(())
    }

    /// JVM generic-`Signature` form of a source type (`LA<TE;>;`, `TE;`, `I`).
    fn sig(&self, t: &SrcType, tparams: &TypeVariables<'_>) -> Option<String> {
        let mut s = "[".repeat(t.array as usize);
        if let Some(p) = primitive_desc(&t.name) {
            s.push_str(p);
            return Some(s);
        }
        if tparams.contains(&t.name) {
            s.push('T');
            s.push_str(&t.name);
            s.push(';');
            return Some(s);
        }
        // Find the first source segment that denotes a classifier. Segments before it are package
        // qualifiers; segments after it are member classifiers and use `.` (not `$`) in the JVMS
        // generic Signature grammar. Resolve every prefix so strict mode still rejects an unknown
        // member in the chain.
        let Some(classifier_start) = (0..t.segments.len()).find(|end| {
            let prefix = t.segments[..=*end]
                .iter()
                .map(|segment| segment.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            self.internal_of(&prefix).is_some()
        }) else {
            // Nothing declares any prefix: the whole written name is one unresolved classifier.
            let last = t.segments.last()?;
            s.push('L');
            s.push_str(&self.type_internal(&t.name)?);
            self.append_type_arguments(&mut s, &last.args, tparams)?;
            s.push(';');
            return Some(s);
        };
        let root_name = t.segments[..=classifier_start]
            .iter()
            .map(|segment| segment.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        s.push('L');
        s.push_str(&self.internal_of(&root_name)?);
        self.append_type_arguments(&mut s, &t.segments[classifier_start].args, tparams)?;
        for segment_index in classifier_start + 1..t.segments.len() {
            let prefix = t.segments[..=segment_index]
                .iter()
                .map(|segment| segment.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            self.internal_of(&prefix)?;
            let segment = &t.segments[segment_index];
            s.push('.');
            s.push_str(&segment.name);
            self.append_type_arguments(&mut s, &segment.args, tparams)?;
        }
        s.push(';');
        Some(s)
    }

    /// `<E:Bound;F:Ljava/lang/Object;>` — the type-parameter block of a `Signature` attribute.
    fn tparam_block(
        &self,
        tparams: &[(String, Option<SrcType>)],
        scope: &TypeVariables<'_>,
    ) -> Option<String> {
        if tparams.is_empty() {
            return Some(String::new());
        }
        let mut s = String::from("<");
        for (name, bound) in tparams {
            s.push_str(name);
            s.push(':');
            match bound {
                Some(b) => s.push_str(&self.sig(b, scope)?),
                None => s.push_str("Ljava/lang/Object;"),
            }
        }
        s.push('>');
        Some(s)
    }

    fn build_class_sig(
        &self,
        d: &RawDecl,
        tp: &TypeVariables<'_>,
        default_super: &str,
    ) -> Option<String> {
        let mut sig = self.tparam_block(&d.tparams, tp)?;
        match &d.superclass {
            Some(t) => sig.push_str(&self.sig(t, tp)?),
            None => {
                sig.push('L');
                sig.push_str(default_super);
                sig.push(';');
            }
        }
        for i in &d.interfaces {
            sig.push_str(&self.sig(i, tp)?);
        }
        Some(sig)
    }

    fn emit(&self, d: &RawDecl, tp: &TypeVariables<'_>) -> Option<Vec<u8>> {
        let is_enum = d.kind == DeclKind::Enum;
        let is_record = d.kind == DeclKind::Record;
        let super_internal = if is_enum {
            "java/lang/Enum".to_string()
        } else if is_record {
            "java/lang/Record".to_string()
        } else {
            match &d.superclass {
                Some(t) => self.type_internal(&t.name)?,
                None => "java/lang/Object".to_string(),
            }
        };
        let is_annotation = d.kind == DeclKind::Annotation;
        let mut w = ClassWriter::new(&d.internal, &super_internal);
        let declaration_access = semantic_declaration_access(d);
        w.set_access(classfile_header_access(d, declaration_access));
        if let Some(outer) = &d.outer_internal {
            // A nested class carries its own InnerClasses entry. Classpath visibility and inherited
            // classifier lookup read this entry rather than the class header. Reuse the declaration
            // access computed above so the two projections cannot independently encode kind flags.
            w.add_inner_class(InnerClassSpec {
                inner: d.internal.clone(),
                outer: Some(outer.clone()),
                name: Some(d.simple_name.clone()),
                access: declaration_access,
            });
        }
        for i in &d.interfaces {
            w.add_interface(&self.type_internal(&i.name)?);
        }
        if is_annotation {
            w.add_interface("java/lang/annotation/Annotation");
        }
        if is_enum {
            let mut signature = format!("Ljava/lang/Enum<L{};>;", d.internal);
            let mut complete = true;
            for interface in &d.interfaces {
                match self.sig(interface, tp) {
                    Some(interface) => signature.push_str(&interface),
                    None if self.mode.is_lenient() => {
                        complete = false;
                        break;
                    }
                    None => return None,
                }
            }
            if complete {
                w.set_signature(&signature);
            } else {
                w.set_signature(&format!("Ljava/lang/Enum<L{};>;", d.internal));
            }
        } else {
            let generic = !d.tparams.is_empty()
                || d.superclass
                    .iter()
                    .chain(d.interfaces.iter())
                    .any(|t| t.has_type_arguments() || tp.contains(&t.name));
            if generic {
                let default_super = if is_record {
                    "java/lang/Record"
                } else {
                    "java/lang/Object"
                };
                match self.build_class_sig(d, tp, default_super) {
                    Some(sig) => w.set_signature(&sig),
                    None if self.mode.is_lenient() => {}
                    None => return None,
                }
            }
        }

        for c in &d.enum_constants {
            w.add_field_sig(
                ACC_PUBLIC | ACC_STATIC | ACC_FINAL | ACC_ENUM,
                c,
                &format!("L{};", d.internal),
                None,
            );
        }

        for (name, ty, acc, initializer) in &d.fields {
            let desc = self.desc(ty, tp)?;
            let fsig = if ty.has_type_arguments() || tp.contains(&ty.name) {
                match self.sig(ty, tp) {
                    Some(s) => Some(s),
                    None if self.mode.is_lenient() => None,
                    None => return None,
                }
            } else {
                None
            };
            // Interface fields are implicitly public static final (JLS §9.3). Stamping the
            // semantic JVM flags here keeps every constant-holder interface on the same path;
            // callers never need to recognize a particular holder or field name.
            let acc = (*acc & !STUB_DEFAULT)
                | if d.is_interface() {
                    ACC_PUBLIC | ACC_STATIC | ACC_FINAL
                } else {
                    0
                };
            let constant = match initializer {
                Some(JavaFieldInitializer::Literal(constant))
                    if acc & (ACC_STATIC | ACC_FINAL) == (ACC_STATIC | ACC_FINAL) =>
                {
                    constant.field_constant(&desc)
                }
                _ => None,
            };
            let nullability = self.nullability_annotation(ty);
            w.add_field_late_sig(
                acc,
                name,
                &desc,
                fsig.as_deref(),
                constant,
                nullability.as_deref(),
            );
            w.set_member_type_annotations(
                name,
                &desc,
                &self.argument_type_annotations(ty, TypeAnnotationTarget::Field),
            );
        }

        if is_record {
            for (name, ty) in &d.record_components {
                let desc = self.desc(ty, tp)?;
                let fsig = if ty.has_type_arguments() || tp.contains(&ty.name) {
                    match self.sig(ty, tp) {
                        Some(s) => Some(s),
                        None if self.mode.is_lenient() => None,
                        None => return None,
                    }
                } else {
                    None
                };
                w.add_field_sig(ACC_PRIVATE | ACC_FINAL, name, &desc, fsig.as_deref());
                w.add_record_component(name, &desc, fsig.as_deref(), Vec::new(), Vec::new());
            }
        }

        let default_ctor = Member {
            name: "<init>".into(),
            tparams: Vec::new(),
            params: Vec::new(),
            param_names: Vec::new(),
            ret: None,
            throws: Vec::new(),
            access: ACC_PUBLIC,
            annotation_default: None,
        };
        let enum_default_ctor = Member {
            name: "<init>".into(),
            tparams: Vec::new(),
            params: Vec::new(),
            param_names: Vec::new(),
            ret: None,
            throws: Vec::new(),
            access: ACC_PRIVATE,
            annotation_default: None,
        };
        let record_canonical_ctor = Member {
            name: "<init>".into(),
            tparams: Vec::new(),
            params: d.record_components.iter().map(|(_, t)| t.clone()).collect(),
            param_names: d.record_components.iter().map(|(n, _)| n.clone()).collect(),
            ret: None,
            throws: Vec::new(),
            access: ACC_PUBLIC
                | if d.record_is_varargs {
                    crate::java_source::ACC_VARARGS
                } else {
                    0
                },
            annotation_default: None,
        };
        let ctors: Vec<&Member> = if is_record {
            let canonical_descriptor = self.erased_parameters(&record_canonical_ctor.params, tp)?;
            let has_explicit_canonical = d
                .ctors
                .iter()
                .filter_map(|member| self.erased_parameters(&member.params, tp))
                .any(|descriptor| descriptor == canonical_descriptor);
            let mut v: Vec<&Member> = Vec::new();
            if !has_explicit_canonical {
                v.push(&record_canonical_ctor);
            }
            v.extend(d.ctors.iter());
            v
        } else if !d.ctors.is_empty() {
            d.ctors.iter().collect()
        } else if is_enum {
            vec![&enum_default_ctor]
        } else if !d.is_interface() {
            vec![&default_ctor]
        } else {
            Vec::new()
        };

        let mut record_accessors: Vec<Member> = Vec::new();
        if is_record {
            for (name, ty) in &d.record_components {
                let declared = d
                    .methods
                    .iter()
                    .any(|m| m.name == *name && m.params.is_empty());
                if !declared {
                    record_accessors.push(Member {
                        name: name.clone(),
                        tparams: Vec::new(),
                        params: Vec::new(),
                        param_names: Vec::new(),
                        ret: Some(ty.clone()),
                        throws: Vec::new(),
                        access: ACC_PUBLIC,
                        annotation_default: None,
                    });
                }
            }
        }

        for m in ctors
            .into_iter()
            .chain(record_accessors.iter())
            .chain(d.methods.iter())
        {
            self.emit_member(&mut w, d, m, tp)?;
        }
        if is_enum {
            let arr = format!("()[L{};", d.internal);
            let vof = format!("(Ljava/lang/String;)L{};", d.internal);
            add_static_stub(&mut w, "values", &arr, 0);
            add_static_stub(&mut w, "valueOf", &vof, 1);
        }
        Some(w.finish())
    }

    fn build_member_sig(&self, m: &Member, scope: &TypeVariables<'_>) -> Option<String> {
        let mut s = self.tparam_block(&m.tparams, scope)?;
        s.push('(');
        for p in &m.params {
            s.push_str(&self.sig(p, scope)?);
        }
        s.push(')');
        match &m.ret {
            Some(r) => s.push_str(&self.sig(r, scope)?),
            None => s.push('V'),
        }
        Some(s)
    }

    fn emit_member(
        &self,
        w: &mut ClassWriter,
        d: &RawDecl,
        m: &Member,
        class_tp: &TypeVariables<'_>,
    ) -> Option<()> {
        let scope = class_tp.with(&m.tparams);
        let enum_constructor = d.kind == DeclKind::Enum && m.name == "<init>";
        let mut desc = if enum_constructor {
            "(Ljava/lang/String;I".to_string()
        } else {
            "(".to_string()
        };
        desc.push_str(&self.erased_parameters(&m.params, &scope)?);
        desc.push(')');
        match &m.ret {
            Some(r) => desc.push_str(&self.desc(r, &scope)?),
            None => desc.push('V'),
        }
        let generic = !m.tparams.is_empty()
            || m.params
                .iter()
                .chain(m.ret.iter())
                .any(|t| t.has_type_arguments() || scope.contains(&t.name));
        let sig = if generic {
            match self.build_member_sig(m, &scope) {
                Some(s) => Some(s),
                None if self.mode.is_lenient() => None,
                None => return None,
            }
        } else {
            None
        };
        // Abstractness: explicit `abstract`, or an interface method that is neither `default` nor
        // `static`. Everything else gets a 2-byte dummy body (stubs are never JVM-loaded).
        let is_abstract = m.access & ACC_ABSTRACT != 0
            || (d.is_interface() && m.access & (STUB_DEFAULT | ACC_STATIC) == 0);
        let mut acc = (m.access & !STUB_DEFAULT & !ACC_ABSTRACT)
            | if d.is_interface() { ACC_PUBLIC } else { 0 };
        if enum_constructor {
            acc = (acc & !(ACC_PUBLIC | ACC_PROTECTED)) | ACC_PRIVATE;
        }
        if is_abstract {
            w.add_abstract_method_sig(acc, &m.name, &desc, sig.as_deref());
        } else {
            let this_slot = if m.access & ACC_STATIC != 0 { 0 } else { 1 };
            let synthetic_locals = if enum_constructor { 2 } else { 0 };
            let arg_locals =
                this_slot + synthetic_locals + m.params.iter().map(slot_width).sum::<u16>();
            let mut code = CodeBuilder::new(arg_locals);
            code.aconst_null();
            code.athrow();
            w.add_method_sig(acc, &m.name, &desc, &code, sig.as_deref());
        }
        // The declared names, as `javac -parameters` writes them: one entry per physical
        // parameter, an enum constructor's leading name and ordinal unnamed and synthetic.
        if m.param_names.len() == m.params.len() && !m.params.is_empty() {
            let synthetic =
                std::iter::repeat_n((None, 0x1000), if enum_constructor { 2 } else { 0 });
            let declared = m.param_names.iter().map(|name| (Some(name.clone()), 0));
            w.set_method_parameters(
                &m.name,
                &desc,
                &synthetic.chain(declared).collect::<Vec<_>>(),
            );
        }
        if let Some(default) = &m.annotation_default {
            let value = match default {
                crate::java_source::JavaAnnotationDefault::Literal(literal) => desc
                    .strip_prefix("()")
                    .and_then(|ty| literal.field_constant(ty)),
                crate::java_source::JavaAnnotationDefault::Unevaluated => None,
            };
            if let Some(value) = value {
                w.set_last_method_annotation_default(&crate::ir::AnnoValue::Const(value));
            } else {
                w.mark_unevaluated_annotation_default(&m.name, &desc);
            }
        }
        let result = m
            .ret
            .as_ref()
            .and_then(|ty| self.nullability_annotation(ty));
        let parameters = std::iter::repeat_n(None, if enum_constructor { 2 } else { 0 })
            .chain(m.params.iter().map(|ty| self.nullability_annotation(ty)))
            .collect::<Vec<_>>();
        if result.is_some() || parameters.iter().any(Option::is_some) {
            let parameters = parameters.iter().map(Option::as_deref).collect::<Vec<_>>();
            w.set_method_nullability(&m.name, &desc, result.as_deref(), &parameters);
        }
        if !enum_constructor {
            let annotations = m
                .ret
                .iter()
                .flat_map(|ty| self.argument_type_annotations(ty, TypeAnnotationTarget::Return))
                .chain(m.params.iter().enumerate().flat_map(|(index, ty)| {
                    let target = u8::try_from(index).map(TypeAnnotationTarget::Parameter);
                    target
                        .into_iter()
                        .flat_map(|target| self.argument_type_annotations(ty, target))
                }))
                .collect::<Vec<_>>();
            w.set_member_type_annotations(&m.name, &desc, &annotations);
        }
        Some(())
    }

    fn erased_parameters(&self, params: &[SrcType], scope: &TypeVariables<'_>) -> Option<String> {
        let mut descriptor = String::new();
        for parameter in params {
            descriptor.push_str(&self.desc(parameter, scope)?);
        }
        Some(descriptor)
    }
}

fn add_static_stub(w: &mut ClassWriter, name: &str, desc: &str, arg_locals: u16) {
    let mut code = CodeBuilder::new(arg_locals);
    code.aconst_null();
    code.athrow();
    w.add_method_sig(ACC_PUBLIC | ACC_STATIC, name, desc, &code, None);
}

/// JVM local-slot width of a parameter (2 for `long`/`double` scalars, else 1).
fn slot_width(t: &SrcType) -> u16 {
    if t.array == 0 && (t.name == "long" || t.name == "double") {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::classreader::parse_class;

    fn stubs(java: &str, known: &[&str]) -> Option<Vec<(String, Vec<u8>)>> {
        let sources = vec![("T.java".to_string(), java.to_string())];
        let known: Vec<String> = known.iter().map(|s| s.to_string()).collect();
        stub_classes(&sources, StubMode::Strict, &|c: &str| {
            known.iter().any(|k| k == c)
        })
    }

    #[test]
    fn plain_class_with_static_method() {
        let out = stubs(
            "public class J { public static String greet() { return \"x\"; } }",
            &["java/lang/String", "java/lang/Object"],
        )
        .expect("stub");
        assert_eq!(out.len(), 1);
        let ci = parse_class(&out[0].1).expect("parse stub");
        assert_eq!(ci.this_class.render(), "J");
        assert_eq!(
            ci.super_class.as_ref().map(|s| s.render()).as_deref(),
            Some("java/lang/Object")
        );
        let m = ci
            .method("greet", "()Ljava/lang/String;")
            .expect("greet present");
        assert!(m.is_static());
        // Implicit default ctor synthesized.
        assert!(ci.method("<init>", "()V").is_some());
    }

    /// A Java constructor parameter written as a same-package Kotlin classifier is that classifier.
    /// Leaving it unresolved makes a Kotlin call report a type mismatch against the written name.
    #[test]
    fn a_same_package_kotlin_classifier_is_the_java_parameter_type() {
        let mut diagnostics = crate::diag::DiagSink::new();
        let module = crate::fir::stream_file_stub_inventory(
            &[crate::frontend::SourceInput::kotlin(
                "package p\ninterface Item\n",
            )],
            &crate::features::LangFeatures::new(),
            &mut diagnostics,
            |_, _, _| {},
        );
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let classifiers = module
            .source_classifiers()
            .into_iter()
            .collect::<HashMap<_, _>>();
        let classpath = crate::jvm::classpath::Classpath::empty();
        let world = SourceModuleHeaderWorld {
            source_classifiers: &classifiers,
            classpath: &classpath,
        };
        let java = [(
            "Box.java".to_string(),
            "package p;\nimport missing.Absent;\nimport org.jetbrains.annotations.NotNull;\n\
             public class Box {\n  public Box(@NotNull Item item) {}\n  \
             public Item item() { return null; }\n  public Absent gone() { return null; }\n}\n"
                .to_string(),
        )];
        let out = stub_classes(&java, StubMode::Lenient, &world).expect("stubs");
        let bytes = &out
            .iter()
            .find(|(name, _)| name == "p/Box")
            .expect("Box stub")
            .1;
        let ci = parse_class(bytes).expect("parse Box");
        assert!(
            ci.method("<init>", "(Lp/Item;)V").is_some(),
            "constructor parameter must be p.Item, methods: {:?}",
            ci.methods
                .iter()
                .map(|method| format!("{}{}", method.name, method.descriptor))
                .collect::<Vec<_>>()
        );
        assert!(ci.method("item", "()Lp/Item;").is_some());
    }

    #[test]
    fn annotation_element_literal_defaults_survive_source_header_stubs() {
        let out = stubs(
            "public @interface State { String name(); boolean reloadable() default true; }",
            &["java/lang/String", "java/lang/Object"],
        )
        .expect("annotation stub");
        let class = parse_class(&out[0].1).expect("parse annotation stub");

        assert!(
            !class
                .method("name", "()Ljava/lang/String;")
                .unwrap()
                .has_annotation_default
        );
        assert!(
            class
                .method("reloadable", "()Z")
                .unwrap()
                .has_annotation_default
        );
        assert_eq!(
            class.annotation_element_defaults,
            [(
                Box::from("reloadable"),
                crate::libraries::AnnotationElementDefault::Evaluated(
                    crate::types::AnnotationValue::Boolean(true),
                ),
            )]
        );
    }

    #[test]
    fn source_string_constant_survives_the_java_header_stub() {
        let out = stubs(
            "public class Constants { public static final String VALUE = \"OK\"; }",
            &["java/lang/String", "java/lang/Object"],
        )
        .expect("constant stub");
        let class = parse_class(&out[0].1).expect("parse constant stub");
        let value = class
            .fields
            .iter()
            .find(|field| field.name == "VALUE")
            .and_then(|field| field.const_value.as_ref());

        assert_eq!(
            value,
            Some(&crate::jvm::classreader::ConstVal::Str(
                crate::kt_string::KtString::from("OK")
            ))
        );
    }

    #[test]
    fn generic_class_extends_known_generic_supertype_with_signature() {
        // The kt40180_3 shape: Java abstract class extends a (Kotlin) generic class and
        // implements a (Kotlin) generic interface.
        let out = stubs(
            "public abstract class B<E> extends A<E> implements L<E> {\n\
             public String callIndexAdd(int x) { add(0, null); return null; }\n\
             }",
            &["A", "L", "java/lang/String", "java/lang/Object"],
        )
        .expect("stub");
        let ci = parse_class(&out[0].1).expect("parse stub");
        assert_eq!(
            ci.super_class.as_ref().map(|s| s.render()).as_deref(),
            Some("A")
        );
        assert_eq!(
            ci.interfaces.iter().map(|i| i.render()).collect::<Vec<_>>(),
            ["L"]
        );
        assert_eq!(
            ci.signature.as_deref(),
            Some("<E:Ljava/lang/Object;>LA<TE;>;LL<TE;>;")
        );
        assert!(ci.method("callIndexAdd", "(I)Ljava/lang/String;").is_some());
    }

    #[test]
    fn parameterized_inner_return_retains_owner_and_member_arguments() {
        let out = stubs(
            "public interface Sam<TO, TI> { Outer<TO>.Inner<TI> get(String s); }",
            &[
                "Outer",
                "Outer$Inner",
                "java/lang/String",
                "java/lang/Object",
            ],
        )
        .expect("stub");
        let ci = parse_class(&out[0].1).expect("parse stub");
        let method = ci
            .method("get", "(Ljava/lang/String;)LOuter$Inner;")
            .expect("generic inner return");
        assert_eq!(
            method.signature.as_deref(),
            Some("(Ljava/lang/String;)LOuter<TTO;>.Inner<TTI;>;")
        );
    }

    #[test]
    fn java_source_wildcards_keep_their_signature_markers() {
        let out = stubs(
            "interface Box<T> {}\n\
             interface WildcardContract<T> {\n\
             \u{20} void mix(Box<? extends T> upper, Box<? super T> lower, Box<?> star);\n\
             }",
            &["java/lang/Object"],
        )
        .expect("wildcard stub");
        let contract = out
            .iter()
            .find(|(name, _)| name == "WildcardContract")
            .map(|(_, bytes)| parse_class(bytes).expect("parse wildcard contract"))
            .expect("WildcardContract stub");
        let method = contract
            .method("mix", "(LBox;LBox;LBox;)V")
            .expect("erased wildcard method");

        assert_eq!(
            method.signature.as_deref(),
            Some("(LBox<+TT;>;LBox<-TT;>;LBox<*>;)V")
        );
    }

    #[test]
    fn interface_methods_are_abstract_unless_default() {
        let out = stubs(
            "public interface Test<T> { T test(T p); default int n() { return 1; } }",
            &["java/lang/Object"],
        )
        .expect("stub");
        let ci = parse_class(&out[0].1).expect("parse stub");
        let t = ci
            .method("test", "(Ljava/lang/Object;)Ljava/lang/Object;")
            .expect("test");
        assert!(t.access & ACC_ABSTRACT != 0);
        let n = ci.method("n", "()I").expect("default n");
        assert!(n.access & ACC_ABSTRACT == 0);
    }

    #[test]
    fn unresolvable_reference_type_aborts() {
        assert!(stubs(
            "public class J { public Missing f() { return null; } }",
            &["java/lang/Object"],
        )
        .is_none());
    }

    #[test]
    fn imports_package_and_varargs_resolve() {
        let out = stubs(
            "package p.q;\nimport java.util.List;\npublic class J {\n\
             public List<String> xs(int... ns) { return null; }\n\
             }",
            &["java/util/List", "java/lang/String", "java/lang/Object"],
        )
        .expect("stub");
        assert_eq!(out[0].0, "p/q/J");
        let ci = parse_class(&out[0].1).expect("parse");
        assert!(ci.method("xs", "([I)Ljava/util/List;").is_some());
    }

    #[test]
    fn nested_class_gets_dollar_name() {
        let out = stubs(
            "public class Outer { public static class Inner { public int v; } }",
            &["java/lang/Object"],
        )
        .expect("stub");
        let names: Vec<&str> = out.iter().map(|(n, _)| n.as_str()).collect();
        assert!(
            names.contains(&"Outer") && names.contains(&"Outer$Inner"),
            "{names:?}"
        );
        let inner = out
            .iter()
            .find(|(name, _)| name == "Outer$Inner")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("nested class");
        assert!(inner.inner_classes.iter().any(|entry| {
            entry.inner == "Outer$Inner"
                && entry.outer.as_deref() == Some("Outer")
                && entry.name.as_deref() == Some("Inner")
                && entry.access & (ACC_PUBLIC | ACC_STATIC) == (ACC_PUBLIC | ACC_STATIC)
        }));
    }

    #[test]
    fn interface_and_annotation_member_classes_are_public_static() {
        let out = stubs(
            "public interface Host { class Nested {} } @interface Mark { class Nested {} }",
            &["java/lang/Object", "java/lang/annotation/Annotation"],
        )
        .expect("stubs");
        for internal in ["Host$Nested", "Mark$Nested"] {
            let nested = out
                .iter()
                .find(|(name, _)| name == internal)
                .and_then(|(_, bytes)| parse_class(bytes).ok())
                .expect("member class");
            assert!(nested.inner_classes.iter().any(|entry| {
                entry.inner == internal
                    && entry.access & (ACC_PUBLIC | ACC_STATIC) == (ACC_PUBLIC | ACC_STATIC)
            }));
        }
    }

    #[test]
    fn dollar_in_declared_names_does_not_change_inner_class_ownership() {
        let out = stubs(
            "class Dollar$Top {} class Outer { class Inner$Part {} }",
            &["java/lang/Object"],
        )
        .expect("stubs");
        let top = out
            .iter()
            .find(|(name, _)| name == "Dollar$Top")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("top-level class");
        assert!(top.inner_classes.is_empty());

        let member = out
            .iter()
            .find(|(name, _)| name == "Outer$Inner$Part")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("member class");
        assert!(member.inner_classes.iter().any(|entry| {
            entry.inner == "Outer$Inner$Part"
                && entry.outer.as_deref() == Some("Outer")
                && entry.name.as_deref() == Some("Inner$Part")
        }));
    }

    #[test]
    fn dollar_in_top_level_name_does_not_create_a_lexical_parent() {
        // `Dollar$Top` is one top-level identifier, not `Top` nested in `Dollar`. The old encoded-name
        // walk incorrectly found `Dollar$Target` as an enclosing-scope member and accepted this stub.
        // A strict parse must reject the unresolved `Target` instead of inventing that relationship.
        assert!(stubs(
            "class Dollar { static class Target {} } class Dollar$Top { Target value; }",
            &["java/lang/Object"],
        )
        .is_none());
    }

    #[test]
    fn member_kind_flags_share_one_semantic_projection() {
        // These are the implicit JLS member modifiers that must be projected consistently into the
        // class header and its `InnerClasses` self entry. `static` and non-public visibility exist only
        // in the latter, while kind/finality/abstractness must agree between both locations.
        let out = stubs(
            "class Host { \
             interface Contract {} \
             @interface Mark {} \
             record Data(int value) {} \
             static final class Leaf {} \
             }",
            &[
                "java/lang/Object",
                "java/lang/Record",
                "java/lang/annotation/Annotation",
            ],
        )
        .expect("member-kind stubs");
        let cases = [
            (
                "Host$Contract",
                ACC_STATIC | ACC_INTERFACE | ACC_ABSTRACT,
                ACC_FINAL | ACC_ANNOTATION,
            ),
            (
                "Host$Mark",
                ACC_STATIC | ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION,
                ACC_FINAL,
            ),
            (
                "Host$Data",
                ACC_STATIC | ACC_FINAL,
                ACC_INTERFACE | ACC_ABSTRACT,
            ),
            (
                "Host$Leaf",
                ACC_STATIC | ACC_FINAL,
                ACC_INTERFACE | ACC_ABSTRACT,
            ),
        ];
        for (internal, expected, forbidden) in cases {
            let class = out
                .iter()
                .find(|(name, _)| name == internal)
                .and_then(|(_, bytes)| parse_class(bytes).ok())
                .unwrap_or_else(|| panic!("missing {internal}"));
            let entry = class
                .inner_classes
                .iter()
                .find(|entry| entry.inner == internal)
                .unwrap_or_else(|| panic!("missing self entry for {internal}"));
            assert_eq!(entry.access & expected, expected, "{internal} self entry");
            assert_eq!(entry.access & forbidden, 0, "{internal} self entry");
            // `ACC_STATIC` is member metadata and therefore absent from ClassFile.access_flags.
            let shared = expected & !ACC_STATIC;
            assert_eq!(class.access & shared, shared, "{internal} class header");
            assert_eq!(class.access & forbidden, 0, "{internal} class header");
            assert_eq!(class.access & ACC_STATIC, 0, "{internal} class header");
        }
    }

    #[test]
    fn enum_emits_constants_values_and_valueof() {
        let out = stubs(
            "package p;\npublic enum Color { RED, GREEN, BLUE; public int rank() { return 0; } }",
            &["java/lang/Enum", "java/lang/String", "java/lang/Object"],
        )
        .expect("enum stub");
        let ci = crate::jvm::classreader::parse_class(&out[0].1).expect("parse");
        assert_eq!(
            ci.super_class.as_ref().map(|s| s.render()).as_deref(),
            Some("java/lang/Enum")
        );
        assert!(ci.access & ACC_ENUM != 0, "class is ACC_ENUM");
        assert!(
            ci.fields.iter().any(|f| f.name == "RED") && ci.fields.iter().any(|f| f.name == "BLUE"),
            "constants as fields"
        );
        assert!(ci.method("values", "()[Lp/Color;").is_some());
        assert!(ci
            .method("valueOf", "(Ljava/lang/String;)Lp/Color;")
            .is_some());
        assert!(ci.method("rank", "()I").is_some());
        assert!(
            ci.method("<init>", "()V").is_none(),
            "no public no-arg ctor for an enum with no declared constructor"
        );
        let ctor = ci
            .method("<init>", "(Ljava/lang/String;I)V")
            .expect("implicit enum ctor (String, int)");
        assert!(
            ctor.access & ACC_PUBLIC == 0,
            "implicit enum ctor must be private, not public"
        );
    }

    #[test]
    fn nested_enum_flags_follow_constant_bodies_and_abstract_members() {
        let out = stubs(
            "class Outer { \
             enum Style { PLAIN, CUSTOM {} } \
             enum AbstractStyle { ONE { int value() { return 1; } }; abstract int value(); } \
             }",
            &["java/lang/Enum", "java/lang/String", "java/lang/Object"],
        )
        .expect("stubs");
        let nested = out
            .iter()
            .find(|(name, _)| name == "Outer$Style")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("nested enum");
        assert_eq!(nested.access & ACC_FINAL, 0);
        let entry = nested
            .inner_classes
            .iter()
            .find(|entry| entry.inner == "Outer$Style")
            .expect("self entry");
        assert_eq!(entry.access & ACC_FINAL, 0);
        assert_ne!(entry.access & ACC_ENUM, 0);
        assert_ne!(entry.access & ACC_STATIC, 0);

        let abstract_enum = out
            .iter()
            .find(|(name, _)| name == "Outer$AbstractStyle")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("abstract nested enum");
        assert_eq!(abstract_enum.access & ACC_FINAL, 0);
        assert_ne!(abstract_enum.access & ACC_ABSTRACT, 0);
        let abstract_entry = abstract_enum
            .inner_classes
            .iter()
            .find(|entry| entry.inner == "Outer$AbstractStyle")
            .expect("abstract self entry");
        assert_eq!(abstract_entry.access & ACC_FINAL, 0);
        assert_ne!(abstract_entry.access & ACC_ABSTRACT, 0);
    }

    #[test]
    fn enum_keeps_generic_interface_and_explicit_constructor_abi() {
        let out = stubs(
            "public interface Label<T> {} \
             public enum Color implements Label<String> { RED(1); Color(int rank) {} }",
            &["java/lang/Enum", "java/lang/String", "java/lang/Object"],
        )
        .expect("enum stubs");
        let ci = out
            .iter()
            .find(|(name, _)| name == "Color")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("Color");

        assert_eq!(
            ci.signature.as_deref(),
            Some("Ljava/lang/Enum<LColor;>;LLabel<Ljava/lang/String;>;")
        );
        let ctor = ci
            .method("<init>", "(Ljava/lang/String;II)V")
            .expect("explicit enum constructor");
        assert_eq!(ctor.access & (ACC_PUBLIC | ACC_PROTECTED), 0);
    }

    #[test]
    fn same_compilation_cross_file_types_resolve() {
        let sources = vec![
            (
                "A.java".to_string(),
                "public class A { public B mk() { return null; } }".to_string(),
            ),
            ("B.java".to_string(), "public class B {}".to_string()),
        ];
        let out = stub_classes(&sources, StubMode::Strict, &|c: &str| {
            c == "java/lang/Object"
        })
        .expect("stubs");
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn record_emits_fields_accessors_and_canonical_ctor() {
        let out = stubs(
            "package p;\npublic record Point(int x, String y) {}",
            &["java/lang/Record", "java/lang/String", "java/lang/Object"],
        )
        .expect("record stub");
        let ci = crate::jvm::classreader::parse_class(&out[0].1).expect("parse");
        assert_eq!(
            ci.super_class.as_ref().map(|s| s.render()).as_deref(),
            Some("java/lang/Record")
        );
        assert!(ci.method("x", "()I").is_some(), "component accessor x()");
        assert!(
            ci.method("y", "()Ljava/lang/String;").is_some(),
            "component accessor y()"
        );
        assert_eq!(
            ci.record_components
                .as_ref()
                .map(|names| names.iter().map(Box::as_ref).collect::<Vec<_>>()),
            Some(vec!["x", "y"]),
            "the Record attribute names the components"
        );
        let constructor = ci
            .method("<init>", "(ILjava/lang/String;)V")
            .expect("canonical ctor");
        assert!(
            !constructor.is_vararg(),
            "an ordinary final record component must not gain ACC_VARARGS"
        );
    }

    #[test]
    fn record_canonical_constructor_deduplicates_resolved_types() {
        let out = stubs(
            "public record Name(String value) { \
             public Name(java.lang.String value) {} \
             }",
            &["java/lang/Record", "java/lang/String", "java/lang/Object"],
        )
        .expect("record stub");
        let ci = parse_class(&out[0].1).expect("parse");
        assert_eq!(
            ci.methods
                .iter()
                .filter(|method| {
                    method.name == "<init>" && method.descriptor == "(Ljava/lang/String;)V"
                })
                .count(),
            1
        );
    }

    #[test]
    fn bounded_record_components_use_their_erased_descriptors_everywhere() {
        let out = stubs(
            "public record Box<T extends Number>(T value, T[] values) {}",
            &["java/lang/Record", "java/lang/Number", "java/lang/Object"],
        )
        .expect("record stub");
        let class = parse_class(&out[0].1).expect("parse");
        let field = |name: &str| {
            class
                .fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| field.descriptor.as_str())
        };

        assert_eq!(field("value"), Some("Ljava/lang/Number;"));
        assert_eq!(field("values"), Some("[Ljava/lang/Number;"));
        assert!(class.method("value", "()Ljava/lang/Number;").is_some());
        assert!(class.method("values", "()[Ljava/lang/Number;").is_some());
        assert!(class
            .method("<init>", "(Ljava/lang/Number;[Ljava/lang/Number;)V")
            .is_some());
    }

    #[test]
    fn annotation_type_emits_abstract_element_methods() {
        let out = stubs(
            "package p;\npublic @interface Tag { int value() default 1; String[] names(); }",
            &[
                "java/lang/annotation/Annotation",
                "java/lang/String",
                "java/lang/Object",
            ],
        )
        .expect("annotation stub");
        let ci = crate::jvm::classreader::parse_class(&out[0].1).expect("parse");
        assert!(ci.access & ACC_ANNOTATION != 0 && ci.access & ACC_INTERFACE != 0);
        assert_eq!(
            ci.interfaces.iter().map(|i| i.render()).collect::<Vec<_>>(),
            ["java/lang/annotation/Annotation"]
        );
        assert!(ci.method("value", "()I").is_some());
        assert!(ci.method("names", "()[Ljava/lang/String;").is_some());
    }

    /// An unresolved type keeps its written name in every position, as kotlinc's Java model does,
    /// even when an import names a package for it: the stub then refers to a class the classpath
    /// lacks instead of a fabricated `Object`, and a generic member keeps its type parameter.
    #[test]
    fn lenient_keeps_an_unresolved_type_under_its_written_name() {
        let sources = vec![(
            "J.java".to_string(),
            "package p; import missing.dependency.Absent; \
             public class J { \
             public Absent ret() { return null; } \
             public void take(Absent value) {} \
             public java.util.List<Absent> list() { return null; } \
             public <T extends Absent> T bounded() { return null; } \
             public qualified.Missing qualified() { return null; } }"
                .to_string(),
        )];
        let out = stub_classes(&sources, StubMode::Lenient, &|c: &str| {
            matches!(c, "java/lang/Object" | "java/util/List")
        })
        .expect("lenient emits despite unresolvable types");
        let ci = crate::jvm::classreader::parse_class(&out[0].1).expect("parse");
        assert!(ci.method("ret", "()LAbsent;").is_some());
        assert!(ci.method("take", "(LAbsent;)V").is_some());
        assert!(ci.method("qualified", "()Lqualified/Missing;").is_some());
        let list = ci.method("list", "()Ljava/util/List;").expect("list");
        assert_eq!(
            list.signature.as_deref(),
            Some("()Ljava/util/List<LAbsent;>;")
        );
        let bounded = ci.method("bounded", "()LAbsent;").expect("bounded");
        assert_eq!(bounded.signature.as_deref(), Some("<T:LAbsent;>()TT;"));
    }

    /// A file the header parser cannot read publishes nothing, without withdrawing other files; an
    /// unresolved supertype stays in the header under its written name.
    #[test]
    fn lenient_mode_isolates_malformed_files_and_keeps_unresolved_interfaces() {
        let sources = vec![
            (
                "Broken.java".to_string(),
                "public class Broken {".to_string(),
            ),
            (
                "Good.java".to_string(),
                "public class Good implements Missing {}".to_string(),
            ),
        ];
        let out = stub_classes(&sources, StubMode::Lenient, &|candidate: &str| {
            candidate == "java/lang/Object"
        })
        .expect("partial stubs");
        assert_eq!(out.len(), 1);
        let ci = parse_class(&out[0].1).expect("Good");
        assert_eq!(ci.this_class.render(), "Good");
        assert_eq!(
            ci.interfaces
                .iter()
                .map(|interface| interface.render())
                .collect::<Vec<_>>(),
            ["Missing"]
        );
    }

    #[test]
    fn duplicate_types_emit_once_and_private_nested_stay_out() {
        let sources = vec![
            ("First.java".to_string(), "public class Same {}".to_string()),
            (
                "Second.java".to_string(),
                "public class Same {}".to_string(),
            ),
            (
                "Outer.java".to_string(),
                "class Outer { private static class Secret {} \
                 public static class Visible {} }"
                    .to_string(),
            ),
            (
                "Holder.java".to_string(),
                "class Holder { Same value() { return null; } }".to_string(),
            ),
        ];
        let out = stub_classes(&sources, StubMode::Lenient, &|candidate: &str| {
            candidate == "java/lang/Object"
        })
        .expect("stubs");
        assert_eq!(out.iter().filter(|(name, _)| name == "Same").count(), 1);
        assert!(!out.iter().any(|(name, _)| name == "Outer$Secret"));
        let outer = out
            .iter()
            .find(|(name, _)| name == "Outer")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("Outer");
        assert!(!outer.is_public());
        let visible = out
            .iter()
            .find(|(name, _)| name == "Outer$Visible")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("Visible");
        assert!(visible.is_public());
        let holder = out
            .iter()
            .find(|(name, _)| name == "Holder")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("Holder");
        assert!(holder.method("value", "()LSame;").is_some());
    }

    #[test]
    fn strict_stub_resolves_a_private_nested_class_in_a_member_signature() {
        // javac emits a real class file for a private nested class, so a member signature may name
        // it. The overlay does not emit a stub for it (invisible to Kotlin source), but resolution
        // during stub generation must still know the type exists.
        let sources = vec![(
            "Outer.java".to_string(),
            "public class Outer {\n\
             \u{20}   private static class Secret<T> {}\n\
             \u{20}   private static <T> Secret<T> make() { return null; }\n\
             \u{20}   public static Object go() { return make(); }\n\
             }"
            .to_string(),
        )];
        let out = stub_classes(&sources, StubMode::Strict, &|candidate: &str| {
            candidate == "java/lang/Object"
        })
        .expect("private nested class in a member signature still stubs");
        assert!(out.iter().any(|(name, _)| name == "Outer"));
        assert!(!out.iter().any(|(name, _)| name == "Outer$Secret"));
    }

    #[test]
    fn interface_nested_types_are_implicitly_public() {
        // JLS §9.5: member types of an interface are implicitly public even without a modifier.
        let out = stubs(
            "public interface Registry { final class Handler { public static void go() {} } }",
            &["java/lang/Object"],
        )
        .expect("interface with nested class");
        let handler = out
            .iter()
            .find(|(name, _)| name == "Registry$Handler")
            .map(|(_, bytes)| parse_class(bytes).expect("parse"))
            .expect("Handler stub");
        assert!(handler.is_public(), "interface member types are public");
    }

    #[test]
    fn java_varargs_parameters_emit_acc_varargs() {
        // `Fix... fixes` must carry ACC_VARARGS so member resolution accepts element-style
        // calls and spreads; without it the parameter is an ordinary array.
        let out = stubs(
            "public class Holder {\n\
             \u{20} public void reg(String s, Object... fixes) {}\n\
             \u{20} public Holder(int... ns) {}\n\
             }",
            &["java/lang/Object", "java/lang/String"],
        )
        .expect("varargs stub");
        let ci = parse_class(&out[0].1).expect("parse");
        let reg = ci
            .method("reg", "(Ljava/lang/String;[Ljava/lang/Object;)V")
            .expect("reg method");
        assert!(reg.is_vararg(), "method varargs flag");
        let ctor = ci.method("<init>", "([I)V").expect("varargs ctor");
        assert!(ctor.is_vararg(), "constructor varargs flag");
    }

    #[test]
    fn declared_parameter_names_are_recorded_for_methods_constructors_and_records() {
        let out = stubs(
            "public class Holder {\n\
             \u{20} public Holder(int count, String label) {}\n\
             \u{20} public long add(long amount, int[] more, Object... rest) { return 0; }\n\
             \u{20} public void none() {}\n\
             }\n\
             record Pair(String first, int second) {}",
            &["java/lang/Object", "java/lang/String", "java/lang/Record"],
        )
        .expect("stubs");
        let names = |class: &str, name: &str, descriptor: &str| {
            let bytes = &out.iter().find(|(stub, _)| stub == class).expect(class).1;
            parse_class(bytes)
                .expect("parse")
                .method(name, descriptor)
                .expect(name)
                .parameter_names
                .clone()
        };
        let some = |names: &[&str]| {
            names
                .iter()
                .map(|name| Some((*name).to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("Holder", "<init>", "(ILjava/lang/String;)V"),
            some(&["count", "label"])
        );
        assert_eq!(
            names("Holder", "add", "(J[I[Ljava/lang/Object;)J"),
            some(&["amount", "more", "rest"])
        );
        assert_eq!(names("Holder", "none", "()V"), Vec::<Option<String>>::new());
        assert_eq!(
            names("Pair", "<init>", "(Ljava/lang/String;I)V"),
            some(&["first", "second"])
        );
    }

    #[test]
    fn record_component_varargs_mark_the_canonical_constructor() {
        let out = stubs(
            "public record Set(String... values) {}",
            &["java/lang/Record", "java/lang/String", "java/lang/Object"],
        )
        .expect("stub");
        let class = parse_class(&out[0].1).expect("parse stub");
        let constructor = class
            .method("<init>", "([Ljava/lang/String;)V")
            .expect("canonical constructor");

        assert!(constructor.is_vararg());
    }

    #[test]
    fn nonfinal_varargs_parameter_is_rejected() {
        assert!(stubs(
            "public class Broken { void call(String... values, int count) {} }",
            &["java/lang/String", "java/lang/Object"],
        )
        .is_none());
        assert!(stubs(
            "public record Broken(String... values, int count) {}",
            &["java/lang/Record", "java/lang/String", "java/lang/Object"],
        )
        .is_none());
    }

    #[test]
    fn interface_fields_are_implicitly_public_static_final() {
        // JLS §9.3: every interface field is public static final. Generic fixture names keep
        // this test tied to the language rule instead of any downstream API.
        let out = stubs(
            "public interface Mods { String STATIC = \"static\"; int LEVEL = 3; }",
            &["java/lang/Object", "java/lang/String"],
        )
        .expect("interface constants stub");
        let ci = parse_class(&out[0].1).expect("parse");
        for name in ["STATIC", "LEVEL"] {
            let field = ci
                .fields
                .iter()
                .find(|field| field.name == name)
                .expect("constant field");
            assert_eq!(
                field.access & (ACC_PUBLIC | ACC_STATIC | ACC_FINAL),
                ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
                "{name} must be public static final"
            );
        }
    }

    #[test]
    fn duplicate_declarations_keep_the_first_and_stay_resolvable() {
        let sources = vec![
            (
                "first/Dup.java".to_string(),
                "package p; public class Dup { public int first() { return 1; } }".to_string(),
            ),
            (
                "second/Dup.java".to_string(),
                "package p; public class Dup { public int second() { return 2; } }".to_string(),
            ),
            (
                "Use.java".to_string(),
                "package p; public class Use { public Dup get() { return null; } }".to_string(),
            ),
        ];
        let out = stub_classes(&sources, StubMode::Strict, &|c: &str| {
            c == "java/lang/Object"
        })
        .expect("stubs");
        let dups: Vec<_> = out.iter().filter(|(name, _)| name == "p/Dup").collect();
        assert_eq!(dups.len(), 1);
        let ci = parse_class(&dups[0].1).expect("parse");
        assert!(
            ci.method("first", "()I").is_some(),
            "first declaration wins"
        );
        let use_ci = out
            .iter()
            .find(|(name, _)| name == "p/Use")
            .map(|(_, bytes)| parse_class(bytes).expect("parse"))
            .expect("Use stub");
        assert!(use_ci.method("get", "()Lp/Dup;").is_some());
    }

    #[test]
    fn duplicate_nested_declarations_use_the_first_lexical_owners_bound() {
        let sources = vec![
            (
                "first/Outer.java".to_string(),
                "public class Outer<T extends Number> { \
                 public class Inner { public T value(T value) { return value; } } \
                 }"
                .to_string(),
            ),
            (
                "second/Outer.java".to_string(),
                "public class Outer<T extends CharSequence> { \
                 public class Inner { public T value(T value) { return value; } } \
                 }"
                .to_string(),
            ),
        ];
        let out = stub_classes(&sources, StubMode::Strict, &|candidate: &str| {
            matches!(
                candidate,
                "java/lang/Object" | "java/lang/Number" | "java/lang/CharSequence"
            )
        })
        .expect("stubs");
        let inner = out
            .iter()
            .find(|(name, _)| name == "Outer$Inner")
            .map(|(_, bytes)| parse_class(bytes).expect("parse"))
            .expect("first nested declaration");

        assert!(inner
            .method("value", "(Ljava/lang/Number;)Ljava/lang/Number;")
            .is_some());
        assert!(inner
            .method(
                "value",
                "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;"
            )
            .is_none());
    }

    #[test]
    fn type_use_annotations_are_skipped_in_every_type_position() {
        let out = stubs(
            "import java.util.List; import java.util.function.Supplier;\n\
             public class T {\n\
             \u{20} private List<Supplier<@Deprecated String>> synonyms;\n\
             \u{20} public String @Deprecated [] arr() { return null; }\n\
             \u{20} public List<? extends @Deprecated CharSequence> bound() { return null; }\n\
             }",
            &[
                "java/util/List",
                "java/util/function/Supplier",
                "java/lang/String",
                "java/lang/CharSequence",
                "java/lang/Object",
            ],
        )
        .expect("type-annotated members stub");
        let ci = parse_class(&out[0].1).expect("parse");
        assert!(ci.method("arr", "()[Ljava/lang/String;").is_some());
        assert!(ci.method("bound", "()Ljava/util/List;").is_some());
    }

    #[test]
    fn annotated_enum_constants_parse() {
        let out = stubs(
            "public enum Thread { BGT, EDT, @Deprecated OLD_EDT }",
            &["java/lang/Enum", "java/lang/Object", "java/lang/String"],
        )
        .expect("annotated enum constant stub");
        let ci = parse_class(&out[0].1).expect("parse");
        assert!(ci.fields.iter().any(|field| field.name == "OLD_EDT"));
    }

    #[test]
    fn source_model_uses_exact_byte_spans_for_declarations_and_types() {
        let source = "package demo;\nclass Üse { java.util.List<String> values; }\n";
        let file = parse_source_file(source).expect("Java source");
        assert_eq!(file.declarations.len(), 1);
        let declaration = &file.declarations[0];
        assert_eq!(
            &source[declaration.name_span.lo as usize..declaration.name_span.hi as usize],
            "Üse"
        );
        let referenced = file
            .references
            .iter()
            .map(|reference| &source[reference.span.lo as usize..reference.span.hi as usize])
            .collect::<Vec<_>>();
        assert_eq!(referenced, ["java.util.List<String>", "String"]);
    }

    #[test]
    fn source_model_does_not_infer_reference_scope_from_dollar_spelling() {
        // Navigation consumes the public Java source model rather than the stub resolver. Pin the same
        // structural rule at that boundary: `Dollar$Top` must not climb into top-level `Dollar` and
        // resolve its member merely because their encoded names share a textual prefix.
        let source = "class Dollar { static class Target {} } class Dollar$Top { Target value; }";
        let file = parse_source_file(source).expect("Java source");
        let target = file
            .references
            .iter()
            .find(|reference| reference.path == "Target")
            .expect("Target reference");
        assert_eq!(
            file.resolve_reference(target, &|candidate| candidate == "Dollar$Target"),
            None
        );
    }

    #[test]
    fn source_model_collects_only_grammar_backed_body_types() {
        let source = "class Use<T> { T value; void f() { int Greeter = 1; consume(Greeter); new Actual(); } }";
        let file = parse_source_file(source).expect("Java source");
        let referenced = file
            .references
            .iter()
            .map(|reference| reference.path.as_str())
            .collect::<Vec<_>>();
        assert_eq!(referenced, ["Actual"]);
    }

    /// JLS §4.6: a type variable erases to its leftmost bound, recursively, wherever it is declared.
    /// Each expected descriptor is javac's for this source.
    #[test]
    fn type_variables_erase_to_their_leftmost_bound() {
        let out = stubs(
            "import java.util.List;\n\
             public class Erasure<N extends Number, S extends N> {\n\
                 public N number;\n\
                 public S[] numbers;\n\
                 public Erasure(N n) { number = n; }\n\
                 public N get() { return number; }\n\
                 public S narrow() { return null; }\n\
                 public static <T extends Comparable<T>> T max(List<T> xs) { return null; }\n\
                 public static <T extends Comparable<? super T>> T[] sorted(T[] xs) { return xs; }\n\
                 public static <A, B extends A> B pick(A a, B b) { return b; }\n\
                 public static <E extends CharSequence & Comparable<E>> E first(E e) { return e; }\n\
                 public <N extends CharSequence> N shadow(N n) { return n; }\n\
                 public <T> Erasure(T t, N n) { number = n; }\n\
             }",
            &[
                "java/lang/Object",
                "java/lang/Number",
                "java/lang/Comparable",
                "java/lang/CharSequence",
                "java/util/List",
            ],
        )
        .expect("stub");
        let class = parse_class(&out[0].1).expect("parse stub");
        let field = |name: &str| {
            class
                .fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| field.descriptor.as_str())
        };
        assert_eq!(field("number"), Some("Ljava/lang/Number;"));
        assert_eq!(field("numbers"), Some("[Ljava/lang/Number;"));
        let descriptors = |name: &str| {
            class
                .methods_named(name)
                .into_iter()
                .map(|method| method.descriptor.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            descriptors("<init>"),
            [
                "(Ljava/lang/Number;)V",
                "(Ljava/lang/Object;Ljava/lang/Number;)V"
            ]
        );
        assert_eq!(descriptors("get"), ["()Ljava/lang/Number;"]);
        assert_eq!(descriptors("narrow"), ["()Ljava/lang/Number;"]);
        assert_eq!(
            descriptors("max"),
            ["(Ljava/util/List;)Ljava/lang/Comparable;"]
        );
        assert_eq!(
            descriptors("sorted"),
            ["([Ljava/lang/Comparable;)[Ljava/lang/Comparable;"]
        );
        assert_eq!(
            descriptors("pick"),
            ["(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"]
        );
        assert_eq!(
            descriptors("first"),
            ["(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;"]
        );
        assert_eq!(
            descriptors("shadow"),
            ["(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;"]
        );
    }

    #[test]
    fn shadowed_type_variable_bound_chain_uses_scoped_parameter_identity() {
        let sources = vec![(
            "Outer.java".to_string(),
            "public class Outer<T extends Number> { \
             public class Inner<U extends T> { \
             public <T extends U> T value(T value) { return value; } \
             } \
             }"
            .to_string(),
        )];

        for mode in [StubMode::Strict, StubMode::Lenient] {
            let out = stub_classes(&sources, mode, &|candidate: &str| {
                matches!(candidate, "java/lang/Object" | "java/lang/Number")
            })
            .unwrap_or_else(|| panic!("{mode:?} stubs"));
            let inner = out
                .iter()
                .find(|(name, _)| name == "Outer$Inner")
                .map(|(_, bytes)| parse_class(bytes).expect("parse"))
                .expect("Inner");

            assert!(
                inner
                    .method("value", "(Ljava/lang/Number;)Ljava/lang/Number;")
                    .is_some(),
                "{mode:?} must erase the complete shadowing chain to Number"
            );
        }
    }

    #[test]
    fn implicit_static_type_boundaries_do_not_capture_outer_type_variables() {
        for source in [
            "class Outer<T extends Number> { interface Nested { T invalid(); } }",
            "interface Outer<T extends Number> { class Nested { T invalid; } }",
        ] {
            assert!(
                stubs(source, &["java/lang/Object", "java/lang/Number"]).is_none(),
                "an implicitly static nested type must not capture outer T: {source}"
            );
        }
    }

    #[test]
    fn a_non_static_member_class_inherits_its_enclosing_type_variable_scope() {
        let out = stubs(
            "public class Outer<T extends Number> {\n\
                 public class Inner<U extends T> {\n\
                     public T outer;\n\
                     public U inner;\n\
                     public T echo(T value) { return value; }\n\
                     public <V extends U> V narrow(V value) { return value; }\n\
                 }\n\
                 public static class StaticMiddle<S extends CharSequence> {\n\
                     public class Deep { public S value; }\n\
                 }\n\
             }",
            &[
                "java/lang/Object",
                "java/lang/Number",
                "java/lang/CharSequence",
            ],
        )
        .expect("stub");
        let class = |internal: &str| {
            let bytes = &out
                .iter()
                .find(|(name, _)| name == internal)
                .unwrap_or_else(|| panic!("missing {internal}"))
                .1;
            parse_class(bytes).unwrap_or_else(|error| panic!("parse {internal}: {error:?}"))
        };

        let inner = class("Outer$Inner");
        assert_eq!(
            inner
                .fields
                .iter()
                .find(|field| field.name == "outer")
                .map(|field| field.descriptor.as_str()),
            Some("Ljava/lang/Number;")
        );
        assert_eq!(
            inner
                .fields
                .iter()
                .find(|field| field.name == "inner")
                .map(|field| field.descriptor.as_str()),
            Some("Ljava/lang/Number;")
        );
        assert!(inner
            .method("echo", "(Ljava/lang/Number;)Ljava/lang/Number;")
            .is_some());
        assert!(inner
            .method("narrow", "(Ljava/lang/Number;)Ljava/lang/Number;")
            .is_some());

        let deep = class("Outer$StaticMiddle$Deep");
        assert_eq!(
            deep.fields
                .iter()
                .find(|field| field.name == "value")
                .map(|field| field.descriptor.as_str()),
            Some("Ljava/lang/CharSequence;")
        );
    }

    #[test]
    fn a_static_member_class_does_not_capture_an_enclosing_type_variable() {
        assert!(stubs(
            "public class Outer<T extends Number> {\n\
                 public static class Nested { public T invalid; }\n\
             }",
            &["java/lang/Object", "java/lang/Number"],
        )
        .is_none());
    }

    /// The descriptor of the method `name` the stub for `class` declares.
    fn method_descriptor(out: &[(String, Vec<u8>)], class: &str, name: &str) -> String {
        let class = out
            .iter()
            .find(|(internal, _)| internal == class)
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("stubbed class");
        class
            .methods
            .iter()
            .find(|method| method.name == name)
            .map(|method| method.descriptor.clone())
            .expect("stubbed method")
    }

    /// One classifier of a test world with its direct supertypes and declared member types.
    struct Declared {
        name: &'static str,
        supertypes: &'static [&'static str],
        members: &'static [(&'static str, &'static str, Visibility)],
    }

    const fn declared(name: &'static str) -> Declared {
        Declared {
            name,
            supertypes: &[],
            members: &[],
        }
    }

    struct DeclaredWorld<'a>(&'a [Declared]);

    impl DeclaredWorld<'_> {
        fn get(&self, internal: &str) -> Option<&Declared> {
            self.0.iter().find(|declared| declared.name == internal)
        }
    }

    impl JavaHeaderWorld for DeclaredWorld<'_> {
        fn contains(&self, internal: &str) -> bool {
            self.get(internal).is_some()
        }

        fn member_type(&self, owner: &str, simple_name: &str) -> Option<JavaMemberType> {
            self.get(owner)?
                .members
                .iter()
                .find(|(simple, _, _)| *simple == simple_name)
                .map(|(_, internal, visibility)| JavaMemberType {
                    internal: internal.to_string(),
                    visibility: *visibility,
                })
        }

        fn direct_supertypes(&self, internal: &str) -> Vec<String> {
            self.get(internal).map_or_else(Vec::new, |declared| {
                declared
                    .supertypes
                    .iter()
                    .map(|name| name.to_string())
                    .collect()
            })
        }
    }

    use crate::types::Visibility;

    fn stubs_in(
        world: &DeclaredWorld<'_>,
        sources: &[(&str, &str)],
    ) -> Option<Vec<(String, Vec<u8>)>> {
        let sources = sources
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect::<Vec<_>>();
        stub_classes(&sources, StubMode::Strict, world)
    }

    const CHILD_TAKES_REQ: &str = "package p;\nimport q.Req;\n\
         public class Child extends Base { public void take(Req request) {} }";

    #[test]
    fn a_member_type_of_the_superclass_shadows_an_import() {
        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            Declared {
                name: "p/Base",
                supertypes: &[],
                members: &[("Req", "p/Base$Req", Visibility::Public)],
            },
            declared("p/Base$Req"),
            declared("q/Req"),
        ]);
        let out = stubs_in(&world, &[("Child.java", CHILD_TAKES_REQ)]).expect("stubs");
        assert_eq!(
            method_descriptor(&out, "p/Child", "take"),
            "(Lp/Base$Req;)V"
        );
    }

    #[test]
    fn a_top_level_dollar_name_is_not_a_member_type() {
        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            declared("p/Base"),
            declared("p/Base$Req"),
            declared("q/Req"),
        ]);
        let out = stubs_in(&world, &[("Child.java", CHILD_TAKES_REQ)]).expect("stubs");
        assert_eq!(method_descriptor(&out, "p/Child", "take"), "(Lq/Req;)V");
        let unimported = "package p;\n\
             public class Child extends Base { public void take(Req request) {} }";
        assert!(stubs_in(&world, &[("Child.java", unimported)]).is_none());
    }

    #[test]
    fn a_private_member_type_is_not_inherited() {
        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            Declared {
                name: "p/Base",
                supertypes: &[],
                members: &[("Req", "p/Base$Req", Visibility::Private)],
            },
            declared("p/Base$Req"),
            declared("q/Req"),
        ]);
        let out = stubs_in(&world, &[("Child.java", CHILD_TAKES_REQ)]).expect("stubs");
        assert_eq!(method_descriptor(&out, "p/Child", "take"), "(Lq/Req;)V");

        let source_base = "package p; public class Base { private static class Req {} }";
        let out = stubs_in(
            &DeclaredWorld(&[declared("java/lang/Object"), declared("q/Req")]),
            &[("Base.java", source_base), ("Child.java", CHILD_TAKES_REQ)],
        )
        .expect("stubs");
        assert_eq!(method_descriptor(&out, "p/Child", "take"), "(Lq/Req;)V");
    }

    #[test]
    fn a_package_private_member_type_is_inherited_only_within_its_package() {
        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            Declared {
                name: "lib/Base",
                supertypes: &[],
                members: &[("Req", "lib/Base$Req", Visibility::PackagePrivate)],
            },
            declared("lib/Base$Req"),
            Declared {
                name: "p/Base",
                supertypes: &[],
                members: &[("Req", "p/Base$Req", Visibility::PackagePrivate)],
            },
            declared("p/Base$Req"),
            declared("q/Req"),
        ]);
        let other_package = "package p;\nimport q.Req;\n\
             public class Child extends lib.Base { public void take(Req request) {} }";
        let out = stubs_in(&world, &[("Child.java", other_package)]).expect("stubs");
        assert_eq!(method_descriptor(&out, "p/Child", "take"), "(Lq/Req;)V");

        let out = stubs_in(&world, &[("Child.java", CHILD_TAKES_REQ)]).expect("stubs");
        assert_eq!(
            method_descriptor(&out, "p/Child", "take"),
            "(Lp/Base$Req;)V"
        );
    }

    #[test]
    fn a_package_private_member_type_is_not_inherited_across_an_intermediate_package() {
        let base = "package p; public class Base { static class N {} }";
        let mid = "package q; public class Mid extends p.Base {}";
        let leaf = "package p; public class Leaf extends q.Mid { public N f() { return null; } }";
        let world = DeclaredWorld(&[declared("java/lang/Object")]);
        assert!(stubs_in(
            &world,
            &[("Base.java", base), ("Mid.java", mid), ("Leaf.java", leaf)]
        )
        .is_none());

        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            Declared {
                name: "p/Base",
                supertypes: &[],
                members: &[("N", "p/Base$N", Visibility::PackagePrivate)],
            },
            declared("p/Base$N"),
            Declared {
                name: "q/Mid",
                supertypes: &["p/Base"],
                members: &[],
            },
        ]);
        assert!(stubs_in(&world, &[("Leaf.java", leaf)]).is_none());
    }

    #[test]
    fn a_package_private_member_type_cannot_leave_its_package_through_a_subclass() {
        let base = "package p; public class Base { static class N {} }";
        let mid = "package p; public class Mid extends Base {}";
        let leaf = "package q; public class Leaf extends p.Mid { public N f() { return null; } }";
        let world = DeclaredWorld(&[declared("java/lang/Object")]);
        assert!(stubs_in(
            &world,
            &[("Base.java", base), ("Mid.java", mid), ("Leaf.java", leaf)]
        )
        .is_none());

        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            Declared {
                name: "p/Base",
                supertypes: &[],
                members: &[("N", "p/Base$N", Visibility::PackagePrivate)],
            },
            declared("p/Base$N"),
            Declared {
                name: "p/Mid",
                supertypes: &["p/Base"],
                members: &[],
            },
        ]);
        assert!(stubs_in(&world, &[("Leaf.java", leaf)]).is_none());
    }

    #[test]
    fn qualified_inherited_containers_do_not_expose_inaccessible_member_types() {
        let child = "package q; public class Child extends p.Base { \
             public Container.Secret leak() { return null; } }";
        for (modifier, members) in [
            (
                "private",
                &[("Secret", "p/Base$Container$Secret", Visibility::Private)][..],
            ),
            (
                "",
                &[(
                    "Secret",
                    "p/Base$Container$Secret",
                    Visibility::PackagePrivate,
                )][..],
            ),
            (
                "protected",
                &[("Secret", "p/Base$Container$Secret", Visibility::Protected)][..],
            ),
        ] {
            let visibility = members[0].2;
            let base = format!(
                "package p; public class Base {{ public static class Container {{ \
                 {modifier} static class Secret {{}} }} }}"
            );
            assert!(
                stubs_in(
                    &DeclaredWorld(&[declared("java/lang/Object")]),
                    &[("Base.java", &base), ("Child.java", child)]
                )
                .is_none(),
                "source {visibility:?} Secret must be inaccessible"
            );
            let world = DeclaredWorld(&[
                declared("java/lang/Object"),
                Declared {
                    name: "p/Base",
                    supertypes: &[],
                    members: &[("Container", "p/Base$Container", Visibility::Public)],
                },
                Declared {
                    name: "p/Base$Container",
                    supertypes: &[],
                    members,
                },
                declared("p/Base$Container$Secret"),
            ]);
            assert!(
                stubs_in(&world, &[("Child.java", child)]).is_none(),
                "world {visibility:?} Secret must be inaccessible"
            );
        }
    }

    #[test]
    fn qualified_private_member_types_remain_accessible_within_the_source_nest() {
        let out = stubs(
            "package p; public class Outer$Owner { \
             public static class Container { private static class Secret {} } \
             public Container.Secret own() { return null; } \
             public static class Sibling { public Container.Secret sibling() { return null; } } }",
            &["java/lang/Object"],
        )
        .expect("private member types are accessible throughout their source nest");
        for (owner, method) in [
            ("p/Outer$Owner", "own"),
            ("p/Outer$Owner$Sibling", "sibling"),
        ] {
            assert_eq!(
                method_descriptor(&out, owner, method),
                "()Lp/Outer$Owner$Container$Secret;"
            );
        }
    }

    #[test]
    fn qualified_package_private_member_types_remain_accessible_in_their_package() {
        let out = stubs(
            "package p; class Base { public static class Container { static class Secret {} } } \
             class Child extends Base { public Container.Secret own() { return null; } }",
            &["java/lang/Object"],
        )
        .expect("a package-private member type is accessible in its declaring package");
        assert_eq!(
            method_descriptor(&out, "p/Child", "own"),
            "()Lp/Base$Container$Secret;"
        );
    }

    #[test]
    fn a_qualified_container_must_inherit_the_member_before_access_is_checked() {
        assert!(stubs_in(
            &DeclaredWorld(&[declared("java/lang/Object")]),
            &[
                ("Root.java", "package p; public class Root { static class Secret {} }"),
                ("Base.java", "package q; public class Base { public static class Container extends p.Root {} }"),
                ("Child.java", "package p; public class Child extends q.Base { public Container.Secret leak() { return null; } }"),
            ],
        ).is_none(), "the referencing package cannot restore a member the qualifier does not inherit");
    }

    #[test]
    fn qualified_protected_member_types_are_accessible_from_a_lexical_subclass() {
        let out = stubs_in(
            &DeclaredWorld(&[declared("java/lang/Object")]),
            &[
                (
                    "Base.java",
                    "package p; public class Base { public static class Container { \
                     protected static class Secret {} } }",
                ),
                (
                    "Child.java",
                    "package q; public class Child extends p.Base { \
                     public static class Derived extends Container { \
                     public Container.Secret own() { return null; } \
                     public static class Nested { public Container.Secret nested() { return null; } } } }",
                ),
            ],
        )
        .expect("a lexical subclass may access a protected member type through its declaring type");
        for (owner, method) in [
            ("q/Child$Derived", "own"),
            ("q/Child$Derived$Nested", "nested"),
        ] {
            assert_eq!(
                method_descriptor(&out, owner, method),
                "()Lp/Base$Container$Secret;"
            );
        }
    }

    #[test]
    fn a_member_type_is_inherited_through_source_and_world_supertypes() {
        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            Declared {
                name: "lib/Root",
                supertypes: &["lib/Base"],
                members: &[],
            },
            Declared {
                name: "lib/Base",
                supertypes: &["java/lang/Object"],
                members: &[("Entry", "lib/Base$Entry", Visibility::Public)],
            },
            declared("lib/Base$Entry"),
        ]);
        let out = stubs_in(
            &world,
            &[
                (
                    "Middle.java",
                    "package p; public abstract class Middle extends lib.Root implements Marked {}",
                ),
                (
                    "Marked.java",
                    "package p; public interface Marked { interface Tag {} }",
                ),
                (
                    "Leaf.java",
                    "package p; public class Leaf extends Middle { \
                     public Entry entry() { return null; } public Tag tag() { return null; } }",
                ),
            ],
        )
        .expect("stubs");
        assert_eq!(
            method_descriptor(&out, "p/Leaf", "entry"),
            "()Llib/Base$Entry;"
        );
        assert_eq!(method_descriptor(&out, "p/Leaf", "tag"), "()Lp/Marked$Tag;");
    }

    #[test]
    fn two_distinct_inherited_member_types_make_the_simple_name_ambiguous() {
        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            Declared {
                name: "lib/A",
                supertypes: &[],
                members: &[("Item", "lib/A$Item", Visibility::Public)],
            },
            declared("lib/A$Item"),
            Declared {
                name: "lib/B",
                supertypes: &[],
                members: &[("Item", "lib/B$Item", Visibility::Public)],
            },
            declared("lib/B$Item"),
        ]);
        let both = "package p; public abstract class Both implements lib.A, lib.B { \
             public abstract Item item(); }";
        assert!(stubs_in(&world, &[("Both.java", both)]).is_none());
    }

    /// An ambiguous inherited member type is not the root-package class of the same spelling, and
    /// neither is an unresolved import. Both stay evidence that no single classifier was selected.
    #[test]
    fn lenient_unresolved_and_ambiguous_types_are_not_a_same_spelled_root_class() {
        let world = DeclaredWorld(&[
            declared("java/lang/Object"),
            declared("Item"),
            declared("Absent"),
            Declared {
                name: "lib/A",
                supertypes: &[],
                members: &[("Item", "lib/A$Item", Visibility::Public)],
            },
            declared("lib/A$Item"),
            Declared {
                name: "lib/B",
                supertypes: &[],
                members: &[("Item", "lib/B$Item", Visibility::Public)],
            },
            declared("lib/B$Item"),
        ]);
        let sources = vec![
            (
                "Both.java".to_string(),
                "package p; public abstract class Both implements lib.A, lib.B { \
                 public abstract Item item(); }"
                    .to_string(),
            ),
            (
                "Partial.java".to_string(),
                "package p; import missing.dependency.Absent; \
                 public class Partial { public Absent absent() { return null; } }"
                    .to_string(),
            ),
        ];
        let out = stub_classes(&sources, StubMode::Lenient, &world)
            .expect("lenient stubs keep the declarations");
        let both = out
            .iter()
            .find(|(name, _)| name == "p/Both")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("Both");
        assert!(both.method("item", "()L~unresolved/Item;").is_some());
        assert!(both.method("item", "()LItem;").is_none());
        assert_eq!(
            unresolved_evidence_spelling(crate::types::type_name("~unresolved/Item")).as_deref(),
            Some("Item")
        );
        let partial = out
            .iter()
            .find(|(name, _)| name == "p/Partial")
            .and_then(|(_, bytes)| parse_class(bytes).ok())
            .expect("Partial");
        assert!(partial.method("absent", "()L~unresolved/Absent;").is_some());
        assert!(partial.method("absent", "()LAbsent;").is_none());
    }
}
