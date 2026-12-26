//! Java source syntax shared by compiler stubs and editor analysis.

mod const_expr;
mod constants;

use crate::diag::Span;
use crate::fx_hash::HashSet;

pub(crate) use const_expr::{JavaConstExpr, JavaConstName};
pub(crate) use constants::JavaConstant;

const ACC_PUBLIC: u16 = 0x0001;
const ACC_PRIVATE: u16 = 0x0002;
const ACC_PROTECTED: u16 = 0x0004;
const ACC_STATIC: u16 = 0x0008;
const ACC_FINAL: u16 = 0x0010;
const ACC_ABSTRACT: u16 = 0x0400;
/// Real JVM flag: the method's last parameter is a `...` vararg (`ACC_VARARGS`).
pub(crate) const ACC_VARARGS: u16 = 0x0080;
pub(crate) const STUB_DEFAULT: u16 = 0x8000;

// --- Tokenizer -------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    StringLiteral(String),
    /// The raw text between the quotes of a character literal.
    CharLiteral(String),
    /// A numeric literal as spelled, with its radix prefix and type suffix.
    Number(String),
    Punct(char),
}

pub(crate) struct LexedJava {
    tokens: Vec<Tok>,
    spans: Vec<Span>,
}

/// Tokenize Java source into identifiers and single-char punctuation with byte spans.
pub(crate) fn lex_java(src: &str) -> LexedJava {
    let mut i = 0;
    let mut tokens = Vec::new();
    let mut spans = Vec::new();
    while i < src.len() {
        let c = src[i..].chars().next().unwrap();
        let width = c.len_utf8();
        if c.is_whitespace() {
            i += width;
        } else if src[i..].starts_with("//") {
            i += 2;
            while i < src.len() {
                let next = src[i..].chars().next().unwrap();
                if next == '\n' {
                    break;
                }
                i += next.len_utf8();
            }
        } else if src[i..].starts_with("/*") {
            i += 2;
            while i < src.len() && !src[i..].starts_with("*/") {
                i += src[i..].chars().next().unwrap().len_utf8();
            }
            i = (i + 2).min(src.len());
        } else if c == '"' {
            let quote = c;
            let start = i;
            i += width;
            let content_start = i;
            while i < src.len() {
                let next = src[i..].chars().next().unwrap();
                let next_start = i;
                i += next.len_utf8();
                if next == '\\' {
                    if i < src.len() {
                        i += src[i..].chars().next().unwrap().len_utf8();
                    }
                } else if next == quote {
                    tokens.push(Tok::StringLiteral(
                        src[content_start..next_start].to_string(),
                    ));
                    spans.push(Span::new(start as u32, i as u32));
                    break;
                }
            }
        } else if c == '\'' {
            let quote = c;
            let start = i;
            i += width;
            let content_start = i;
            while i < src.len() {
                let next = src[i..].chars().next().unwrap();
                let next_start = i;
                i += next.len_utf8();
                if next == '\\' {
                    if i < src.len() {
                        i += src[i..].chars().next().unwrap().len_utf8();
                    }
                } else if next == quote {
                    tokens.push(Tok::CharLiteral(src[content_start..next_start].to_string()));
                    spans.push(Span::new(start as u32, i as u32));
                    break;
                }
            }
        } else if c.is_ascii_digit()
            || (c == '.' && src[i + 1..].starts_with(|next: char| next.is_ascii_digit()))
        {
            let start = i;
            let hex = src[i..].starts_with("0x") || src[i..].starts_with("0X");
            i += 1;
            while let Some(next) = src[i..].chars().next() {
                let previous = src.as_bytes()[i - 1].to_ascii_lowercase();
                let exponent_sign =
                    (next == '+' || next == '-') && previous == if hex { b'p' } else { b'e' };
                if !(next.is_ascii_alphanumeric() || next == '_' || next == '.' || exponent_sign) {
                    break;
                }
                i += 1;
            }
            tokens.push(Tok::Number(src[start..i].to_string()));
            spans.push(Span::new(start as u32, i as u32));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            i += width;
            while i < src.len() {
                let next = src[i..].chars().next().unwrap();
                if !next.is_alphanumeric() && next != '_' && next != '$' {
                    break;
                }
                i += next.len_utf8();
            }
            tokens.push(Tok::Ident(src[start..i].to_string()));
            spans.push(Span::new(start as u32, i as u32));
        } else {
            tokens.push(Tok::Punct(c));
            spans.push(Span::new(i as u32, (i + width) as u32));
            i += width;
        }
    }
    LexedJava { tokens, spans }
}

// --- Parsed shapes ----------------------------------------------------------

/// Per-file context: package (internal form, `""` = root) and imports.
#[derive(Clone, Debug)]
pub(crate) struct FileCtx {
    pub(crate) package: String,
    pub(crate) imports: Vec<JavaImport>,
    /// The annotations on the `package` declaration, as `package-info.java` writes them.
    pub(crate) package_annotations: Vec<SrcAnnotation>,
}

/// One dotted segment of a source-level type, retaining the arguments attached to that exact
/// classifier segment. Java permits parameterized owners (`Outer<T>.Inner<U>`), whose generic JVM
/// signature cannot be reconstructed from one flattened argument list.
#[derive(Clone, Debug)]
pub(crate) struct SrcTypeSegment {
    pub(crate) name: String,
    pub(crate) args: Vec<SrcType>,
    annotations: Vec<SrcAnnotation>,
}

/// A source-level type reference: dotted name as written, its qualified segments, and array depth.
#[derive(Clone, Debug)]
pub(crate) struct SrcType {
    pub(crate) name: String,
    pub(crate) segments: Vec<SrcTypeSegment>,
    pub(crate) array: u32,
    pub(crate) span: Option<Span>,
    /// The wildcard this type argument was written as. The type itself is its declared bound, with
    /// `java.lang.Object` standing in for an unbounded `?`.
    pub(crate) wildcard: Option<SrcWildcard>,
    /// Annotation spellings in the member/parameter modifier prefix. Resolution decides whether a
    /// recognized qualifier permits declaration-site use or is only a leading type-use annotation.
    modifier_annotations: Vec<SrcAnnotation>,
    /// Type-use annotations with their JVMS array-element path depth. Depth zero qualifies this
    /// type itself; positive depth qualifies an array component and must not affect outer
    /// nullability. An annotation on a nested argument lives on that argument's own `SrcType`.
    type_annotations: Vec<SrcTypeAnnotation>,
}

#[derive(Clone, Debug)]
struct SrcTypeAnnotation {
    use_: SrcAnnotation,
    array_depth: u32,
}

/// One annotation use: the spelling it names its type by, and the constant of its `when` element,
/// which JSR-305's `@Nonnull` states its nullability with.
#[derive(Clone, Debug)]
pub(crate) struct SrcAnnotation {
    pub(crate) spelling: String,
    /// The elements whose values are names, such as enum constants, in written order. A value
    /// written without an element name is `value`'s.
    pub(crate) names: Vec<SrcAnnotationNames>,
}

/// One annotation element written as a name or an array of names.
#[derive(Clone, Debug)]
pub(crate) struct SrcAnnotationNames {
    pub(crate) element: String,
    pub(crate) values: Vec<String>,
    /// Whether the value was written as an array initializer.
    pub(crate) array: bool,
}

impl SrcAnnotation {
    /// The constant written for JSR-305's `when`.
    pub(crate) fn when(&self) -> Option<&str> {
        let written = self.names.iter().find(|names| names.element == "when")?;
        written.values.first()?.rsplit('.').next()
    }
}

/// A Java wildcard type argument: `? extends B`, `? super B`, or an unbounded `?`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SrcWildcard {
    Extends,
    Super,
    Unbounded,
}

impl SrcType {
    pub(crate) fn arguments(&self) -> impl Iterator<Item = &SrcType> {
        self.segments.iter().flat_map(|segment| &segment.args)
    }

    pub(crate) fn has_type_arguments(&self) -> bool {
        self.segments.iter().any(|segment| !segment.args.is_empty())
    }

    pub(crate) fn modifier_annotations(&self) -> impl Iterator<Item = &SrcAnnotation> {
        self.modifier_annotations.iter()
    }

    pub(crate) fn outer_type_annotations(
        &self,
        nested_depth: usize,
    ) -> impl Iterator<Item = &SrcAnnotation> {
        let outermost = self
            .segments
            .len()
            .checked_sub(nested_depth.saturating_add(1));
        let innermost = self.segments.len().checked_sub(1);
        let classifier_annotations =
            (self.array == 0)
                .then_some(())
                .into_iter()
                .flat_map(move |_| {
                    self.segments
                        .iter()
                        .enumerate()
                        .filter(move |(index, _)| {
                            Some(*index) == outermost || Some(*index) == innermost
                        })
                        .flat_map(|(_, segment)| segment.annotations.iter())
                });
        classifier_annotations.chain(
            self.type_annotations
                .iter()
                .filter(|annotation| annotation.array_depth == 0)
                .map(|annotation| &annotation.use_),
        )
    }

    fn prepend_modifier_annotations(&mut self, annotations: Vec<SrcAnnotation>) {
        self.modifier_annotations.splice(0..0, annotations);
    }

    fn add_outer_array_dimension(&mut self, annotations: Vec<SrcAnnotation>) {
        self.array += 1;
        for annotation in &mut self.type_annotations {
            annotation.array_depth += 1;
        }
        self.type_annotations
            .extend(annotations.into_iter().map(|use_| SrcTypeAnnotation {
                use_,
                array_depth: 0,
            }));
    }
}

/// A member signature: name, params, return (`None` for a constructor), flags, own type params.
pub(crate) struct Member {
    pub(crate) name: String,
    pub(crate) tparams: Vec<(String, Option<SrcType>)>,
    pub(crate) params: Vec<SrcType>,
    /// The declared names of `params`, in order: what a `MethodParameters` attribute carries.
    pub(crate) param_names: Vec<String>,
    pub(crate) ret: Option<SrcType>,
    pub(crate) throws: Vec<SrcType>,
    pub(crate) access: u16,
    pub(crate) annotation_default: Option<JavaAnnotationDefault>,
}

/// A Java annotation element default supplied by its source declaration.
pub(crate) enum JavaAnnotationDefault {
    Literal(JavaConstant),
    ClassLiteral(Box<SrcType>),
    Unevaluated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeclKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
}

/// A parsed type declaration with unresolved source types.
pub(crate) struct RawDecl {
    /// Internal name (`pkg/Outer$Inner`).
    pub(crate) internal: String,
    /// Syntactic enclosing declaration, independent of `$` characters in Java identifiers.
    pub(crate) outer_internal: Option<String>,
    /// Declared identifier, retained because it cannot be recovered by splitting the JVM name: `$`
    /// is legal inside a Java identifier and therefore is not evidence of a nesting boundary.
    pub(crate) simple_name: String,
    pub(crate) name_span: Span,
    pub(crate) access: u16,
    /// The annotation uses on the declaration.
    pub(crate) annotations: Vec<SrcAnnotation>,
    pub(crate) kind: DeclKind,
    pub(crate) is_abstract: bool,
    pub(crate) tparams: Vec<(String, Option<SrcType>)>,
    /// `extends` for a class (`None` = `java/lang/Object`); an interface's `extends` list is in
    /// `interfaces`.
    pub(crate) superclass: Option<SrcType>,
    pub(crate) interfaces: Vec<SrcType>,
    pub(crate) permits: Vec<SrcType>,
    pub(crate) ctors: Vec<Member>,
    pub(crate) methods: Vec<Member>,
    pub(crate) fields: Vec<(String, SrcType, u16, Option<JavaFieldInitializer>)>,
    pub(crate) enum_constants: Vec<String>,
    /// Whether any enum constant declares an anonymous class body. Such an enum is not `final` even
    /// when it has no abstract member; the classfile and `InnerClasses` flags must agree on that fact.
    pub(crate) enum_has_constant_body: bool,
    pub(crate) record_components: Vec<(String, SrcType)>,
    pub(crate) record_is_varargs: bool,
}

/// The complete initializer of a Java source field, when it has the shape of a constant
/// expression (JLS §15.29). Its names are bound later, against Java and Kotlin constant fields.
#[derive(Clone, Debug)]
pub(crate) struct JavaFieldInitializer(pub(crate) JavaConstExpr);

impl RawDecl {
    pub(crate) fn is_interface(&self) -> bool {
        matches!(self.kind, DeclKind::Interface | DeclKind::Annotation)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaImport {
    pub path: String,
    pub wildcard: bool,
    pub is_static: bool,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaDeclaration {
    pub internal: String,
    /// Syntactic enclosing declaration. Consumers must use this relation instead of treating `$` in
    /// `internal` as a separator because `$` is also a legal character in a top-level identifier.
    pub outer_internal: Option<String>,
    pub name_span: Span,
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaTypeReference {
    pub path: String,
    pub span: Span,
    pub owner: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JavaSourceFile {
    pub package: String,
    pub imports: Vec<JavaImport>,
    pub declarations: Vec<JavaDeclaration>,
    pub references: Vec<JavaTypeReference>,
}

impl JavaSourceFile {
    pub fn resolve_reference_path(
        &self,
        name: &str,
        exists: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        resolve_internal_name(&self.package, &self.imports, name, exists)
    }

    pub fn resolve_reference(
        &self,
        reference: &JavaTypeReference,
        exists: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        if let Some(owner) = &reference.owner {
            let nested = reference.path.replace('.', "$");
            let mut scope = Some(owner.as_str());
            while let Some(current) = scope {
                let candidate = format!("{current}${nested}");
                if exists(&candidate) {
                    return Some(candidate);
                }
                scope = self
                    .declarations
                    .iter()
                    .find(|declaration| declaration.internal == current)
                    .and_then(|declaration| declaration.outer_internal.as_deref());
            }
        }
        self.resolve_reference_path(&reference.path, exists)
    }
}

pub fn parse_source_file(source: &str) -> Option<JavaSourceFile> {
    let tokens = lex_java(source);
    let (ctx, declarations, body_refs) = parse_raw_file(&tokens)?;
    let mut references = Vec::new();
    for import in &ctx.imports {
        if !import.wildcard && !import.is_static {
            references.push(JavaTypeReference {
                path: import.path.clone(),
                span: import.span,
                owner: None,
            });
        }
    }
    for declaration in &declarations {
        let mut scope = declaration
            .tparams
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<HashSet<_>>();
        let mut outer = declaration.outer_internal.as_deref();
        while let Some(owner) = outer {
            if let Some(enclosing) = declarations
                .iter()
                .find(|candidate| candidate.internal == owner)
            {
                scope.extend(enclosing.tparams.iter().map(|(name, _)| name.as_str()));
                outer = enclosing.outer_internal.as_deref();
            } else {
                outer = None;
            }
        }
        for (_, bound) in &declaration.tparams {
            if let Some(bound) = bound {
                collect_source_type_references(
                    bound,
                    &scope,
                    Some(&declaration.internal),
                    &mut references,
                );
            }
        }
        if let Some(superclass) = &declaration.superclass {
            collect_source_type_references(
                superclass,
                &scope,
                Some(&declaration.internal),
                &mut references,
            );
        }
        for reference in declaration
            .interfaces
            .iter()
            .chain(&declaration.permits)
            .chain(declaration.fields.iter().map(|(_, ty, _, _)| ty))
            .chain(declaration.record_components.iter().map(|(_, ty)| ty))
        {
            collect_source_type_references(
                reference,
                &scope,
                Some(&declaration.internal),
                &mut references,
            );
        }
        for member in declaration.ctors.iter().chain(&declaration.methods) {
            let mut member_scope = scope.clone();
            member_scope.extend(member.tparams.iter().map(|(name, _)| name.as_str()));
            for (_, bound) in &member.tparams {
                if let Some(bound) = bound {
                    collect_source_type_references(
                        bound,
                        &member_scope,
                        Some(&declaration.internal),
                        &mut references,
                    );
                }
            }
            let default_class = match &member.annotation_default {
                Some(JavaAnnotationDefault::ClassLiteral(ty)) => Some(ty.as_ref()),
                _ => None,
            };
            for reference in member
                .params
                .iter()
                .chain(member.ret.iter())
                .chain(&member.throws)
                .chain(default_class)
            {
                collect_source_type_references(
                    reference,
                    &member_scope,
                    Some(&declaration.internal),
                    &mut references,
                );
            }
        }
    }
    for reference in &body_refs {
        collect_source_type_references(reference, &HashSet::default(), None, &mut references);
    }
    references.sort_unstable_by_key(|reference| {
        (reference.span.lo, reference.span.hi, reference.path.clone())
    });
    references.dedup();
    Some(JavaSourceFile {
        package: ctx.package,
        imports: ctx.imports,
        declarations: declarations
            .into_iter()
            .map(|declaration| JavaDeclaration {
                internal: declaration.internal,
                outer_internal: declaration.outer_internal,
                name_span: declaration.name_span,
                private: declaration.access & ACC_PRIVATE != 0,
            })
            .collect(),
        references,
    })
}

pub fn parse_file(source: &str) -> Option<JavaSourceFile> {
    parse_source_file(source)
}

fn collect_source_type_references(
    reference: &SrcType,
    type_parameters: &HashSet<&str>,
    owner: Option<&str>,
    out: &mut Vec<JavaTypeReference>,
) {
    if primitive_desc(&reference.name).is_none()
        && !type_parameters.contains(reference.name.as_str())
    {
        if let Some(span) = reference.span {
            out.push(JavaTypeReference {
                path: reference.name.clone(),
                span,
                owner: owner.map(str::to_owned),
            });
        }
    }
    for argument in reference.arguments() {
        collect_source_type_references(argument, type_parameters, owner, out);
    }
}

// --- Parser ----------------------------------------------------------------

struct P<'a> {
    t: &'a [Tok],
    spans: &'a [Span],
    i: usize,
    body_refs: Vec<SrcType>,
}

impl P<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn bump(&mut self) -> Option<&Tok> {
        let t = self.t.get(self.i);
        self.i += 1;
        t
    }
    fn eat_punct(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Punct(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn eat_ident(&mut self, s: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Ident(x)) if x == s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn ident(&mut self) -> Option<String> {
        match self.t.get(self.i) {
            Some(Tok::Ident(s)) => {
                self.i += 1;
                Some(s.clone())
            }
            _ => None,
        }
    }
    fn span(&self) -> Option<Span> {
        self.spans.get(self.i).copied()
    }
    /// Dotted name `a.b.C` as written. A `.` is consumed only when an identifier FOLLOWS it, so a
    /// trailing `...` (varargs) or `.*` (wildcard import) is left for the caller.
    fn dotted(&mut self) -> Option<String> {
        self.dotted_spanned().map(|(name, _)| name)
    }
    fn dotted_spanned(&mut self) -> Option<(String, Span)> {
        let start = self.span()?;
        let mut s = self.ident()?;
        let mut end = start;
        while self.peek() == Some(&Tok::Punct('.'))
            && matches!(self.t.get(self.i + 1), Some(Tok::Ident(_)))
        {
            self.i += 1;
            s.push('.');
            end = *self.spans.get(self.i)?;
            s.push_str(&self.ident()?);
        }
        Some((s, Span::new(start.lo, end.hi)))
    }
    /// Skip a balanced `{ ... }` (opening brace already consumed).
    fn skip_braces(&mut self) {
        let mut depth = 1;
        while depth > 0 {
            match self.bump() {
                Some(Tok::Punct('{')) => depth += 1,
                Some(Tok::Punct('}')) => depth -= 1,
                Some(_) => {}
                None => return,
            }
        }
    }
    fn skip_body(&mut self) {
        let start = self.i;
        self.skip_braces();
        let end = self.i.saturating_sub(1);
        self.body_refs.extend(explicit_body_type_refs(
            &self.t[start..end],
            &self.spans[start..end],
        ));
    }
    /// Skip an annotation use, `@Name` or `@Name(...)` (`@` already consumed), keeping its
    /// spelling and the element values that are names.
    fn skip_annotation(&mut self) -> Option<SrcAnnotation> {
        let spelling = self.dotted()?;
        let mut names = Vec::new();
        if self.eat_punct('(') {
            let mut depth = 1;
            let mut element_starts = true;
            while depth > 0 {
                if element_starts {
                    element_starts = false;
                    names.extend(self.annotation_names());
                }
                match self.bump() {
                    Some(Tok::Punct('(' | '{')) => depth += 1,
                    Some(Tok::Punct(')' | '}')) => depth -= 1,
                    Some(Tok::Punct(',')) => element_starts = depth == 1,
                    Some(_) => {}
                    None => return None,
                }
            }
        }
        Some(SrcAnnotation { spelling, names })
    }
    /// The element starting here, if its whole value is a name or an array of names. Anything else
    /// is left for the caller to skip.
    fn annotation_names(&mut self) -> Option<SrcAnnotationNames> {
        let start = self.i;
        let element = match (self.peek(), self.t.get(self.i + 1)) {
            (Some(Tok::Ident(name)), Some(Tok::Punct('='))) => {
                let name = name.clone();
                self.i += 2;
                name
            }
            _ => "value".to_string(),
        };
        let array = self.eat_punct('{');
        let mut values = Vec::new();
        while let Some(value) = self.dotted() {
            values.push(value);
            if !(array && self.eat_punct(',')) {
                break;
            }
        }
        let whole =
            (!array || self.eat_punct('}')) && matches!(self.peek(), Some(Tok::Punct(',' | ')')));
        if !whole {
            self.i = start;
            return None;
        }
        Some(SrcAnnotationNames {
            element,
            values,
            array,
        })
    }
    fn skip_default_value(&mut self) -> Option<()> {
        if self.eat_punct('{') {
            self.skip_braces();
            return Some(());
        }
        if self.eat_punct('@') {
            return self.skip_annotation().map(drop);
        }
        let mut depth = 0i32;
        loop {
            match self.peek() {
                Some(Tok::Punct(';')) if depth == 0 => return Some(()),
                Some(Tok::Punct('(' | '[')) => {
                    depth += 1;
                    self.i += 1;
                }
                Some(Tok::Punct(')' | ']')) => {
                    depth -= 1;
                    self.i += 1;
                }
                Some(_) => self.i += 1,
                None => return None,
            }
        }
    }

    /// Whether the `<` at the cursor opens type arguments rather than comparing: it follows a `.`
    /// (explicit method type arguments, `Collections.<K, V>emptyMap()`) or ends the type named by
    /// `new` or `instanceof`. These are the expression positions where the grammar admits only a
    /// type, so a comma inside them never separates field declarators.
    fn opens_type_arguments(&self) -> bool {
        let Some(mut at) = self.i.checked_sub(1) else {
            return false;
        };
        match &self.t[at] {
            Tok::Punct('.') => return true,
            Tok::Ident(_) => {}
            _ => return false,
        }
        while at >= 2
            && self.t[at - 1] == Tok::Punct('.')
            && matches!(self.t[at - 2], Tok::Ident(_))
        {
            at -= 2;
        }
        at.checked_sub(1).is_some_and(|keyword| {
            matches!(&self.t[keyword], Tok::Ident(word) if word == "new" || word == "instanceof")
        })
    }
    /// Skip a balanced `<...>` type-argument list, the cursor on its `<`. A type-use annotation's
    /// arguments are expressions, so `@A(1 > 0)` is skipped whole rather than counted.
    fn skip_type_arguments(&mut self) -> Option<()> {
        let mut depth = 0u32;
        loop {
            match self.bump()? {
                Tok::Punct('@') => {
                    self.skip_annotation()?;
                }
                Tok::Punct('<') => depth += 1,
                Tok::Punct('>') => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(());
                    }
                }
                _ => {}
            }
        }
    }
    /// Consume one field initializer without consuming its following comma/semicolon. The
    /// initializer is retained when it is wholly a constant expression: literals, names, operators,
    /// casts and conditionals.
    fn field_initializer(&mut self) -> Option<Option<JavaFieldInitializer>> {
        if !self.eat_punct('=') {
            return Some(None);
        }
        let start = self.i;
        let mut parens = 0i32;
        let mut brackets = 0i32;
        let mut braces = 0i32;
        loop {
            match self.peek() {
                Some(Tok::Punct(',' | ';')) if parens == 0 && brackets == 0 && braces == 0 => {
                    break;
                }
                Some(Tok::Punct('(')) => parens += 1,
                Some(Tok::Punct(')')) => parens -= 1,
                Some(Tok::Punct('[')) => brackets += 1,
                Some(Tok::Punct(']')) => brackets -= 1,
                Some(Tok::Punct('{')) => braces += 1,
                Some(Tok::Punct('}')) => braces -= 1,
                Some(Tok::Punct('<')) if self.opens_type_arguments() => {
                    self.skip_type_arguments()?;
                    continue;
                }
                Some(_) => {}
                None => return None,
            }
            self.i += 1;
        }
        Some(
            const_expr::parse(&self.t[start..self.i], &self.spans[start..self.i])
                .map(JavaFieldInitializer),
        )
    }
}

fn class_literal_type(tokens: &[Tok], spans: &[Span]) -> Option<SrcType> {
    let [type_tokens @ .., Tok::Punct('.'), Tok::Ident(keyword)] = tokens else {
        return None;
    };
    if keyword != "class" {
        return None;
    }
    let mut parser = P {
        t: type_tokens,
        spans: &spans[..type_tokens.len()],
        i: 0,
        body_refs: Vec::new(),
    };
    let ty = src_type(&mut parser)?;
    (parser.i == type_tokens.len() && ty.wildcard.is_none() && !ty.has_type_arguments())
        .then_some(ty)
}

/// The value of an initializer that is a constant expression without names.
fn constant_value(tokens: &[Tok], spans: &[Span]) -> Option<JavaConstant> {
    const_expr::parse(tokens, spans)?.evaluate(&mut |_| None)
}

fn decode_java_string(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let escaped = chars.next()?;
        match escaped {
            'b' => out.push('\u{0008}'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'f' => out.push('\u{000c}'),
            'r' => out.push('\r'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            '\\' => out.push('\\'),
            'u' => {
                while chars.peek() == Some(&'u') {
                    chars.next();
                }
                let digits = (0..4).map(|_| chars.next()).collect::<Option<String>>()?;
                let value = u32::from_str_radix(&digits, 16).ok()?;
                out.push(char::from_u32(value)?);
            }
            first @ '0'..='7' => {
                let mut value = first.to_digit(8)?;
                for _ in 0..2 {
                    let Some(next @ '0'..='7') = chars.peek().copied() else {
                        break;
                    };
                    chars.next();
                    value = value * 8 + next.to_digit(8)?;
                }
                out.push(char::from_u32(value)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// The one UTF-16 code unit a character literal's raw text denotes.
fn decode_java_char(raw: &str) -> Option<u16> {
    let mut units = decode_java_string(raw)?.encode_utf16().collect::<Vec<_>>();
    (units.len() == 1).then(|| units.remove(0))
}

const MODIFIERS: &[&str] = &[
    "public",
    "protected",
    "private",
    "static",
    "final",
    "abstract",
    "strictfp",
    "native",
    "synchronized",
    "transient",
    "volatile",
    "default",
    "sealed",
    "non",
];

/// The modifier bits of a declaration, with the annotation uses among them.
fn modifiers_and_annotations(p: &mut P) -> Option<(u16, Vec<SrcAnnotation>)> {
    let mut acc = 0u16;
    let mut annotations = Vec::new();
    loop {
        if p.peek() == Some(&Tok::Punct('@')) {
            // `@interface` is a declaration kind, not an annotation use — leave it to the caller.
            if matches!(p.t.get(p.i + 1), Some(Tok::Ident(s)) if s == "interface") {
                return Some((acc, annotations));
            }
            p.i += 1;
            annotations.push(p.skip_annotation()?);
            continue;
        }
        match p.peek() {
            Some(Tok::Ident(s)) if MODIFIERS.contains(&s.as_str()) => {
                match s.as_str() {
                    "public" => acc |= ACC_PUBLIC,
                    "protected" => acc |= ACC_PROTECTED,
                    "private" => acc |= ACC_PRIVATE,
                    "static" => acc |= ACC_STATIC,
                    "final" => acc |= ACC_FINAL,
                    "abstract" => acc |= ACC_ABSTRACT,
                    "default" => acc |= STUB_DEFAULT,
                    // `non-sealed` arrives as `non`, `-`, `sealed`; eat the tail.
                    "non" => {
                        p.i += 1;
                        p.eat_punct('-').then_some(())?;
                        p.eat_ident("sealed").then_some(())?;
                        continue;
                    }
                    _ => {}
                }
                p.i += 1;
            }
            _ => return Some((acc, annotations)),
        }
    }
}

/// `<E extends A & B, F>` — type-parameter list (leading `<` already consumed). Erasure uses the
/// FIRST bound; extra `& Bound`s are validated but dropped.
fn tparam_list(p: &mut P) -> Option<Vec<(String, Option<SrcType>)>> {
    let mut out = Vec::new();
    loop {
        let name = p.ident()?;
        let mut bound = None;
        if p.eat_ident("extends") {
            bound = Some(src_type(p)?);
            while p.eat_punct('&') {
                let _ = src_type(p)?;
            }
        }
        out.push((name, bound));
        if p.eat_punct(',') {
            continue;
        }
        if p.eat_punct('>') {
            return Some(out);
        }
        return None;
    }
}

fn src_type_arguments(p: &mut P) -> Option<Vec<SrcType>> {
    if !p.eat_punct('<') {
        return Some(Vec::new());
    }
    if p.eat_punct('>') {
        return Some(Vec::new());
    }
    let mut arguments = Vec::new();
    loop {
        arguments.push(src_type(p)?);
        if p.eat_punct(',') {
            continue;
        }
        p.eat_punct('>').then_some(())?;
        return Some(arguments);
    }
}

fn annotation_uses(p: &mut P) -> Option<Vec<SrcAnnotation>> {
    let mut annotations = Vec::new();
    while p.eat_punct('@') {
        annotations.push(p.skip_annotation()?);
    }
    Some(annotations)
}

/// A source type: `int`, `java.util.List<String>[]`, `E`, `Map.Entry<K,V>`,
/// `Outer<T>.Inner<U>`, `?`, or `? extends X`.
fn src_type(p: &mut P) -> Option<SrcType> {
    let leading_annotations = annotation_uses(p)?;
    if p.eat_punct('?') {
        let wildcard = if p.eat_ident("extends") {
            SrcWildcard::Extends
        } else if p.eat_ident("super") {
            SrcWildcard::Super
        } else {
            SrcWildcard::Unbounded
        };
        if wildcard != SrcWildcard::Unbounded {
            // These annotate the wildcard node, not its bound. Wildcards can only occur below a
            // member's outer type in the supported Java header grammar, so the source-stub
            // provider deliberately does not publish them as bound annotations.
            drop(leading_annotations);
            let mut bound = src_type(p)?;
            bound.wildcard = Some(wildcard);
            return Some(bound);
        }
        return Some(SrcType {
            name: "java.lang.Object".into(),
            segments: ["java", "lang", "Object"]
                .into_iter()
                .map(|name| SrcTypeSegment {
                    name: name.to_string(),
                    args: Vec::new(),
                    annotations: Vec::new(),
                })
                .collect(),
            array: 0,
            span: None,
            wildcard: Some(SrcWildcard::Unbounded),
            modifier_annotations: Vec::new(),
            type_annotations: Vec::new(),
        });
    }
    let start = p.span()?;
    let mut segments = Vec::new();
    let mut segment_annotations = leading_annotations;
    loop {
        let name = p.ident()?;
        let args = src_type_arguments(p)?;
        segments.push(SrcTypeSegment {
            name,
            args,
            annotations: std::mem::take(&mut segment_annotations),
        });
        if p.peek() != Some(&Tok::Punct('.')) {
            break;
        }
        let checkpoint = p.i;
        p.i += 1;
        segment_annotations = annotation_uses(p)?;
        if !matches!(p.peek(), Some(Tok::Ident(_))) {
            p.i = checkpoint;
            break;
        }
    }
    let end = p.spans.get(p.i.saturating_sub(1)).copied().unwrap_or(start);
    let name = segments
        .iter()
        .map(|segment| segment.name.as_str())
        .collect::<Vec<_>>()
        .join(".");
    let mut dimension_annotations = Vec::new();
    loop {
        let checkpoint = p.i;
        let annotations = annotation_uses(p)?;
        if !p.eat_punct('[') {
            // A vararg may carry annotations before `...`; leave those tokens to the parameter
            // parser, which adds the ellipsis as the outermost array dimension.
            p.i = checkpoint;
            break;
        }
        if !p.eat_punct(']') {
            return None;
        }
        dimension_annotations.push(annotations);
    }
    let array = dimension_annotations.len() as u32;
    let mut type_annotations = Vec::new();
    for (array_depth, annotations) in dimension_annotations.into_iter().enumerate() {
        type_annotations.extend(annotations.into_iter().map(|use_| SrcTypeAnnotation {
            use_,
            array_depth: array_depth as u32,
        }));
    }
    Some(SrcType {
        name,
        segments,
        array,
        span: Some(Span::new(start.lo, end.hi)),
        wildcard: None,
        modifier_annotations: Vec::new(),
        type_annotations,
    })
}

fn skip_type_annotations(p: &mut P) -> Option<()> {
    annotation_uses(p).map(drop)
}

/// Parse one file: package/imports, then top-level type declarations.
pub(crate) fn parse_raw_file(toks: &LexedJava) -> Option<(FileCtx, Vec<RawDecl>, Vec<SrcType>)> {
    let mut p = P {
        t: &toks.tokens,
        spans: &toks.spans,
        i: 0,
        body_refs: Vec::new(),
    };
    let mut ctx = FileCtx {
        package: String::new(),
        imports: Vec::new(),
        package_annotations: Vec::new(),
    };
    let mut decls = Vec::new();
    while let Some(tok) = p.peek() {
        match tok {
            Tok::Ident(s) if s == "package" => {
                p.i += 1;
                ctx.package = p.dotted()?.replace('.', "/");
                p.eat_punct(';').then_some(())?;
            }
            Tok::Ident(s) if s == "import" => {
                p.i += 1;
                let is_static = p.eat_ident("static");
                let (path, span) = p.dotted_spanned()?;
                let wildcard = if p.eat_punct('.') {
                    p.eat_punct('*').then_some(())?;
                    true
                } else {
                    false
                };
                p.eat_punct(';').then_some(())?;
                ctx.imports.push(JavaImport {
                    path,
                    wildcard,
                    is_static,
                    span,
                });
            }
            // JLS 7.6: a stray `;` between top-level declarations.
            Tok::Punct(';') => p.i += 1,
            _ => {
                let (access, annotations) = modifiers_and_annotations(&mut p)?;
                // JLS 7.4.1: a package declaration may carry annotations (`package-info.java`).
                // They annotate the package, not a type, so no stub declaration follows.
                if access == 0 && matches!(p.peek(), Some(Tok::Ident(s)) if s == "package") {
                    ctx.package_annotations = annotations;
                    continue;
                }
                let modifiers = (access, annotations);
                type_decl_with_access(&mut p, &ctx.package, None, &mut decls, modifiers)?;
            }
        }
    }
    Some((ctx, decls, p.body_refs))
}

fn type_decl_with_access(
    p: &mut P,
    package: &str,
    outer: Option<&str>,
    out: &mut Vec<RawDecl>,
    (acc, annotations): (u16, Vec<SrcAnnotation>),
) -> Option<()> {
    if p.peek() == Some(&Tok::Punct('@')) {
        p.i += 1;
        p.eat_ident("interface").then_some(())?;
        return annotation_type_decl(p, package, outer, out, (acc, annotations));
    }
    let kind = if p.eat_ident("class") {
        DeclKind::Class
    } else if p.eat_ident("interface") {
        DeclKind::Interface
    } else if p.eat_ident("enum") {
        DeclKind::Enum
    } else if p.eat_ident("record") {
        DeclKind::Record
    } else {
        return None;
    };
    let is_interface = matches!(kind, DeclKind::Interface | DeclKind::Annotation);
    let name_span = p.span()?;
    let simple = p.ident()?;
    let internal = match outer {
        Some(o) => format!("{o}${simple}"),
        None if package.is_empty() => simple.clone(),
        None => format!("{package}/{simple}"),
    };
    let tparams = if p.eat_punct('<') {
        tparam_list(p)?
    } else {
        Vec::new()
    };
    let (record_components, record_is_varargs) = if kind == DeclKind::Record {
        p.eat_punct('(').then_some(())?;
        record_component_list(p)?
    } else {
        (Vec::new(), false)
    };
    let mut superclass = None;
    let mut interfaces = Vec::new();
    let mut permits = Vec::new();
    if p.eat_ident("extends") {
        if is_interface {
            loop {
                interfaces.push(src_type(p)?);
                if !p.eat_punct(',') {
                    break;
                }
            }
        } else {
            superclass = Some(src_type(p)?);
        }
    }
    if p.eat_ident("implements") {
        loop {
            interfaces.push(src_type(p)?);
            if !p.eat_punct(',') {
                break;
            }
        }
    }
    if p.eat_ident("permits") {
        loop {
            permits.push(src_type(p)?);
            if !p.eat_punct(',') {
                break;
            }
        }
    }
    p.eat_punct('{').then_some(())?;

    let mut decl = RawDecl {
        internal: internal.clone(),
        outer_internal: outer.map(str::to_string),
        simple_name: simple.clone(),
        name_span,
        access: acc,
        annotations,
        kind,
        is_abstract: acc & ACC_ABSTRACT != 0,
        tparams,
        superclass,
        interfaces,
        permits,
        ctors: Vec::new(),
        methods: Vec::new(),
        fields: Vec::new(),
        enum_constants: Vec::new(),
        enum_has_constant_body: false,
        record_components,
        record_is_varargs,
    };

    if kind == DeclKind::Enum {
        loop {
            if p.eat_punct(';') {
                break;
            }
            if p.peek() == Some(&Tok::Punct('}')) {
                break;
            }
            skip_type_annotations(p)?;
            let cname = p.ident()?;
            if p.eat_punct('(') {
                let mut d = 1;
                while d > 0 {
                    match p.bump()? {
                        Tok::Punct('(') => d += 1,
                        Tok::Punct(')') => d -= 1,
                        _ => {}
                    }
                }
            }
            if p.eat_punct('{') {
                decl.enum_has_constant_body = true;
                p.skip_braces();
            }
            decl.enum_constants.push(cname);
            if p.eat_punct(',') {
                continue;
            }
            if p.eat_punct(';') {
                break;
            }
            if p.peek() == Some(&Tok::Punct('}')) {
                break;
            }
            return None;
        }
    }

    // Members until the closing `}`.
    loop {
        if p.eat_punct('}') {
            break;
        }
        if p.eat_punct(';') {
            continue;
        }
        let (macc, member_annotations) = modifiers_and_annotations(p)?;
        if matches!(p.peek(), Some(Tok::Ident(s)) if s == "class" || s == "interface" || s == "enum" || s == "record")
            || (p.peek() == Some(&Tok::Punct('@'))
                && matches!(p.t.get(p.i + 1), Some(Tok::Ident(s)) if s == "interface"))
        {
            // A type nested in an interface/annotation is implicitly public and static (JLS
            // §9.5), like interface methods and fields.
            let nested_access = if matches!(kind, DeclKind::Interface | DeclKind::Annotation) {
                macc | ACC_PUBLIC | ACC_STATIC
            } else {
                macc
            };
            let modifiers = (nested_access, member_annotations);
            type_decl_with_access(p, package, Some(&internal), out, modifiers)?;
            continue;
        }
        // Initializer block: `static { … }` (its `static` was eaten by `modifiers`) or `{ … }`.
        if p.eat_punct('{') {
            p.skip_body();
            continue;
        }
        if kind == DeclKind::Record
            && matches!(p.peek(), Some(Tok::Ident(s)) if *s == simple)
            && p.t.get(p.i + 1) == Some(&Tok::Punct('{'))
        {
            p.i += 1;
            p.eat_punct('{').then_some(())?;
            p.skip_body();
            continue;
        }
        // Method-level type params.
        let mtparams = if p.eat_punct('<') {
            tparam_list(p)?
        } else {
            Vec::new()
        };
        // Constructor: `Simple (` with no return type.
        if matches!(p.peek(), Some(Tok::Ident(s)) if *s == simple)
            && p.t.get(p.i + 1) == Some(&Tok::Punct('('))
        {
            p.i += 1;
            p.eat_punct('(').then_some(())?;
            let (params, param_names, varargs) = param_list(p)?;
            let throws = skip_throws_and_body(p)?;
            decl.ctors.push(Member {
                name: "<init>".into(),
                tparams: mtparams,
                params,
                param_names,
                ret: None,
                throws,
                access: (macc & (ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE))
                    | if varargs { ACC_VARARGS } else { 0 },
                annotation_default: None,
            });
            continue;
        }
        // Field or method: `Type name (` → method; `Type name [;=,]` → field.
        let mut ty = src_type(p)?;
        ty.prepend_modifier_annotations(member_annotations);
        let name = p.ident()?;
        if p.eat_punct('(') {
            let (params, param_names, varargs) = param_list(p)?;
            let throws = skip_throws_and_body(p)?;
            decl.methods.push(Member {
                name,
                tparams: mtparams,
                params,
                param_names,
                ret: Some(ty),
                throws,
                access: macc | if varargs { ACC_VARARGS } else { 0 },
                annotation_default: None,
            });
        } else {
            // Field, possibly a list (`int a, b = 1;`). Each initializer is bounded independently
            // so an exact literal constant can enter the semantic source header.
            let mut name = name;
            loop {
                let constant = p.field_initializer()?;
                decl.fields.push((name, ty.clone(), macc, constant));
                if p.eat_punct(',') {
                    name = p.ident()?;
                    continue;
                }
                p.eat_punct(';').then_some(())?;
                break;
            }
        }
    }
    if kind == DeclKind::Enum
        && decl
            .methods
            .iter()
            .any(|method| method.access & ACC_ABSTRACT != 0)
    {
        decl.is_abstract = true;
    }
    out.push(decl);
    Some(())
}

fn annotation_type_decl(
    p: &mut P,
    package: &str,
    outer: Option<&str>,
    out: &mut Vec<RawDecl>,
    (acc, annotations): (u16, Vec<SrcAnnotation>),
) -> Option<()> {
    let name_span = p.span()?;
    let simple = p.ident()?;
    let internal = match outer {
        Some(o) => format!("{o}${simple}"),
        None if package.is_empty() => simple.clone(),
        None => format!("{package}/{simple}"),
    };
    p.eat_punct('{').then_some(())?;

    let mut decl = RawDecl {
        internal: internal.clone(),
        outer_internal: outer.map(str::to_string),
        simple_name: simple,
        name_span,
        access: acc,
        annotations,
        kind: DeclKind::Annotation,
        is_abstract: acc & ACC_ABSTRACT != 0,
        tparams: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        permits: Vec::new(),
        ctors: Vec::new(),
        methods: Vec::new(),
        fields: Vec::new(),
        enum_constants: Vec::new(),
        enum_has_constant_body: false,
        record_components: Vec::new(),
        record_is_varargs: false,
    };

    loop {
        if p.eat_punct('}') {
            break;
        }
        if p.eat_punct(';') {
            continue;
        }
        let (macc, member_annotations) = modifiers_and_annotations(p)?;
        if matches!(p.peek(), Some(Tok::Ident(s)) if s == "class" || s == "interface" || s == "enum" || s == "record")
            || (p.peek() == Some(&Tok::Punct('@'))
                && matches!(p.t.get(p.i + 1), Some(Tok::Ident(s)) if s == "interface"))
        {
            // Nested types of an annotation type are implicitly public and static (JLS §9.5).
            type_decl_with_access(
                p,
                package,
                Some(&internal),
                out,
                (macc | ACC_PUBLIC | ACC_STATIC, member_annotations),
            )?;
            continue;
        }
        let mut ty = src_type(p)?;
        ty.prepend_modifier_annotations(member_annotations);
        let name = p.ident()?;
        p.eat_punct('(').then_some(())?;
        p.eat_punct(')').then_some(())?;
        let annotation_default = if p.eat_ident("default") {
            let start = p.i;
            p.skip_default_value()?;
            let tokens = &p.t[start..p.i];
            let default = if let Some(ty) = class_literal_type(tokens, &p.spans[start..p.i]) {
                JavaAnnotationDefault::ClassLiteral(Box::new(ty))
            } else {
                constant_value(tokens, &p.spans[start..p.i]).map_or(
                    JavaAnnotationDefault::Unevaluated,
                    JavaAnnotationDefault::Literal,
                )
            };
            Some(default)
        } else {
            None
        };
        p.eat_punct(';').then_some(())?;
        decl.methods.push(Member {
            name,
            tparams: Vec::new(),
            params: Vec::new(),
            param_names: Vec::new(),
            ret: Some(ty),
            throws: Vec::new(),
            access: macc,
            annotation_default,
        });
    }
    out.push(decl);
    Some(())
}

/// Shared `modifiers Type [... ] name` prefix for method parameters and record components. A vararg
/// spelling maps to its JVM array type here; list-level callers enforce that it is the final element.
fn typed_parameter(p: &mut P) -> Option<(String, SrcType, bool)> {
    // Method parameters and record components share this exact Java grammar prefix. Parse it once so
    // accepting an annotation/modifier, recognizing `...`, and converting that spelling to its JVM
    // array type cannot drift between the explicit-method and synthesized-record constructor paths.
    let (_, modifier_annotations) = modifiers_and_annotations(p)?;
    let mut ty = src_type(p)?;
    ty.prepend_modifier_annotations(modifier_annotations);
    let checkpoint = p.i;
    let vararg_annotations = annotation_uses(p)?;
    let is_varargs = if p.eat_punct('.') {
        p.eat_punct('.').then_some(())?;
        p.eat_punct('.').then_some(())?;
        ty.add_outer_array_dimension(vararg_annotations);
        true
    } else {
        p.i = checkpoint;
        false
    };
    let name = p.ident()?;
    Some((name, ty, is_varargs))
}

/// `( Type name, Type... name )` — parameter list (opening paren consumed). Varargs `...` maps to
/// an array, exactly as javac compiles it.
fn param_list(p: &mut P) -> Option<(Vec<SrcType>, Vec<String>, bool)> {
    let mut out = Vec::new();
    let mut names = Vec::new();
    if p.eat_punct(')') {
        return Some((out, names, false));
    }
    loop {
        let (name, mut ty, parameter_is_varargs) = typed_parameter(p)?;
        names.push(name);
        if parameter_is_varargs {
            // Java permits variable arity only in the final parameter. Requiring the closing delimiter
            // here rejects malformed declarations instead of retaining ACC_VARARGS on an earlier array.
            out.push(ty);
            p.eat_punct(')').then_some(())?;
            return Some((out, names, true));
        }
        // C-style array suffix on the NAME (`int a[]`).
        while p.eat_punct('[') {
            p.eat_punct(']').then_some(())?;
            ty.array += 1;
        }
        out.push(ty);
        if p.eat_punct(',') {
            continue;
        }
        p.eat_punct(')').then_some(())?;
        return Some((out, names, false));
    }
}

fn record_component_list(p: &mut P) -> Option<(Vec<(String, SrcType)>, bool)> {
    let mut out = Vec::new();
    if p.eat_punct(')') {
        return Some((out, false));
    }
    loop {
        let (name, ty, component_is_varargs) = typed_parameter(p)?;
        out.push((name, ty));
        if component_is_varargs {
            // The variable-arity record component defines the canonical constructor ABI and, like an
            // ordinary method vararg, must be last. `)` is therefore part of recognizing this form.
            p.eat_punct(')').then_some(())?;
            return Some((out, true));
        }
        if p.eat_punct(',') {
            continue;
        }
        p.eat_punct(')').then_some(())?;
        return Some((out, false));
    }
}

/// After a method/ctor parameter list: optional `throws A, B`, then `{ body }` or `;`.
fn skip_throws_and_body(p: &mut P) -> Option<Vec<SrcType>> {
    let mut throws = Vec::new();
    if p.eat_ident("throws") {
        loop {
            throws.push(src_type(p)?);
            if !p.eat_punct(',') {
                break;
            }
        }
    }
    if p.eat_punct('{') {
        p.skip_body();
        return Some(throws);
    }
    p.eat_punct(';').then_some(throws)
}

fn explicit_body_type_refs(tokens: &[Tok], spans: &[Span]) -> Vec<SrcType> {
    let mut p = P {
        t: tokens,
        spans,
        i: 0,
        body_refs: Vec::new(),
    };
    let mut refs = Vec::new();
    while p.i < p.t.len() {
        if p.eat_ident("new") || p.eat_ident("instanceof") {
            if let Some(reference) = src_type(&mut p) {
                refs.push(reference);
            }
            continue;
        }
        if p.eat_ident("catch") && p.eat_punct('(') {
            if let Some(reference) = src_type(&mut p) {
                refs.push(reference);
            }
            continue;
        }
        p.i += 1;
    }
    refs
}

// --- Resolution + emission -------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ResolvedJavaName {
    pub(crate) internal: String,
    /// Nested classifier segments after the outermost classifier in the source spelling.
    pub(crate) nested_depth: usize,
}

fn classifier_path(name: &str, exists: &dyn Fn(&str) -> bool) -> Option<ResolvedJavaName> {
    let segments = name
        .split(['.', '/'])
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    for classifier_end in 1..=segments.len() {
        let classifier = segments[..classifier_end].join("/");
        if !exists(&classifier) {
            continue;
        }
        let mut resolved = classifier;
        for nested in &segments[classifier_end..] {
            resolved.push('$');
            resolved.push_str(nested);
            if !exists(&resolved) {
                return None;
            }
        }
        return Some(ResolvedJavaName {
            internal: resolved,
            nested_depth: segments.len() - classifier_end,
        });
    }
    None
}

fn existing_candidates(
    candidates: impl IntoIterator<Item = String>,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<ResolvedJavaName> {
    let mut matches = candidates
        .into_iter()
        .filter_map(|candidate| classifier_path(&candidate, exists))
        .collect::<Vec<_>>();
    matches.sort_unstable();
    matches.dedup();
    matches
}

pub(crate) fn resolve_internal_name(
    package: &str,
    imports: &[JavaImport],
    name: &str,
    exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    resolve_internal_name_with_depth(package, imports, name, exists)
        .map(|resolved| resolved.internal)
}

pub(crate) fn resolve_internal_name_with_depth(
    package: &str,
    imports: &[JavaImport],
    name: &str,
    exists: &dyn Fn(&str) -> bool,
) -> Option<ResolvedJavaName> {
    let (head, tail) = name
        .split_once('.')
        .map_or((name, None), |(head, tail)| (head, Some(tail)));
    let explicit = imports
        .iter()
        .filter(|import| {
            !import.is_static && !import.wildcard && import.path.rsplit('.').next() == Some(head)
        })
        .map(|import| match tail {
            Some(tail) => format!("{}.{}", import.path, tail),
            None => import.path.clone(),
        })
        .collect::<Vec<_>>();
    if !explicit.is_empty() {
        let mut matches = existing_candidates(explicit, exists);
        let written_nested_depth = tail.map_or(0, |tail| tail.split('.').count());
        for candidate in &mut matches {
            candidate.nested_depth = written_nested_depth;
        }
        return (matches.len() == 1).then(|| matches.pop().unwrap());
    }

    if !package.is_empty() {
        let candidate = format!("{package}/{name}");
        if let Some(candidate) = classifier_path(&candidate, exists) {
            return Some(candidate);
        }
    } else if tail.is_none() {
        if let Some(candidate) = classifier_path(name, exists) {
            return Some(candidate);
        }
    }

    let wildcard = imports
        .iter()
        .filter(|import| !import.is_static && import.wildcard)
        .map(|import| format!("{}/{name}", import.path));
    let mut wildcard_matches = existing_candidates(wildcard, exists);
    match wildcard_matches.len() {
        1 => return wildcard_matches.pop(),
        2.. => return None,
        _ => {}
    }

    if let Some(candidate) = classifier_path(name, exists) {
        return Some(candidate);
    }
    classifier_path(&format!("java/lang/{name}"), exists)
}

pub(crate) fn primitive_desc(name: &str) -> Option<&'static str> {
    Some(match name {
        "void" => "V",
        "boolean" => "Z",
        "byte" => "B",
        "short" => "S",
        "char" => "C",
        "int" => "I",
        "long" => "J",
        "float" => "F",
        "double" => "D",
        _ => return None,
    })
}
