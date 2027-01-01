//! The parser's state — the token cursor and C's file scope — and the declarations that make up a
//! translation unit: what a declaration declares once its specifiers and declarators are read.

use std::collections::HashMap;
use std::rc::Rc;

use super::super::layout::{LayoutEngine, LayoutError};
use super::super::lexer::{Kind, Token};
use super::super::model::{
    Declarations, Declared, EnumId, Field, FloatKind, Function, FunctionType, IntRank, Origin,
    Record, RecordId, RecordKind, Signedness, Storage, Type, TypeId, Typedef, TypedefId, Variable,
};
use super::constant::Value;
use super::declarators::{Declarator, DeclaratorKind};
use super::specifiers::{Specifiers, StorageClass};
use super::{Header, ParseError};
use crate::{Arch, NativeTarget};

/// What a struct, union or enum tag names.
#[derive(Clone, Copy, Debug)]
pub(super) enum Tag {
    Record(RecordId),
    Enum(EnumId),
}

/// What an ordinary identifier names at file scope.
#[derive(Clone, Copy, Debug)]
pub(super) enum Ordinary {
    Typedef(TypedefId),
    /// An enumeration constant.
    Constant(Value),
    /// A function or variable, with its type.
    Object(TypeId),
}

pub(super) struct Parser<'t> {
    tokens: &'t [Token],
    at: usize,
    pub(super) declarations: Declarations,
    pub(super) layouts: LayoutEngine,
    pub(super) tags: HashMap<Rc<str>, Tag>,
    pub(super) ordinary: HashMap<Rc<str>, Ordinary>,
    functions: HashMap<Rc<str>, usize>,
    variables: HashMap<Rc<str>, usize>,
}

impl<'t> Parser<'t> {
    pub(super) fn new(tokens: &'t [Token], target: NativeTarget) -> Self {
        let mut parser = Self {
            tokens,
            at: 0,
            declarations: Declarations::default(),
            layouts: LayoutEngine::new(target),
            tags: HashMap::new(),
            ordinary: HashMap::new(),
            functions: HashMap::new(),
            variables: HashMap::new(),
        };
        // The typedefs a C compiler provides without a header.
        let va_list = parser.builtin_va_list(target);
        let int128 = parser.int_type(IntRank::Int128, Signedness::Signed);
        let uint128 = parser.int_type(IntRank::Int128, Signedness::Unsigned);
        for (name, ty) in [
            ("__builtin_va_list", va_list),
            ("__int128_t", int128),
            ("__uint128_t", uint128),
        ] {
            let name: Rc<str> = Rc::from(name);
            let id = parser.declarations.add_typedef(Typedef {
                name: name.clone(),
                ty,
                aligned: None,
                origin: None,
            });
            parser.ordinary.insert(name, Ordinary::Typedef(id));
        }
        parser.declare_floating_builtins();
        parser
    }

    /// The compiler builtins that produce a floating constant (`__builtin_inff ()`,
    /// `__builtin_nanf ("")`), declared with the prototypes clang gives them so a call is typed
    /// like any call of a declared function. They are names in scope, not header declarations,
    /// so nothing binds them.
    fn declare_floating_builtins(&mut self) {
        let char_type = self.int_type(IntRank::Char, Signedness::Plain);
        let tag = self.declarations.intern(Type::Pointer(char_type));
        for (suffix, kind) in [
            ("", FloatKind::Double),
            ("f", FloatKind::Float),
            ("l", FloatKind::LongDouble),
        ] {
            let result = self.declarations.intern(Type::Float(kind));
            for (stem, params) in [
                ("__builtin_huge_val", Vec::new()),
                ("__builtin_inf", Vec::new()),
                ("__builtin_nan", vec![tag]),
                ("__builtin_nans", vec![tag]),
            ] {
                let function = self.declarations.intern(Type::Function(FunctionType {
                    result,
                    params,
                    variadic: false,
                    prototyped: true,
                }));
                self.ordinary.insert(
                    Rc::from(format!("{stem}{suffix}")),
                    Ordinary::Object(function),
                );
            }
        }
    }

    /// The target's `__builtin_va_list`, as clang declares it: on x86-64 an array of one
    /// `struct __va_list_tag`, on AArch64 a `struct __va_list`, on RISC-V a `void *`.
    fn builtin_va_list(&mut self, target: NativeTarget) -> TypeId {
        let void = self.declarations.intern(Type::Void);
        let pointer = self.declarations.intern(Type::Pointer(void));
        let unsigned = self.int_type(IntRank::Int, Signedness::Unsigned);
        let int = self.int_type(IntRank::Int, Signedness::Signed);
        let (tag, fields): (&str, &[(&str, TypeId)]) = match target.arch {
            Arch::X86_64 => (
                "__va_list_tag",
                &[
                    ("gp_offset", unsigned),
                    ("fp_offset", unsigned),
                    ("overflow_arg_area", pointer),
                    ("reg_save_area", pointer),
                ],
            ),
            Arch::Aarch64 => (
                "__va_list",
                &[
                    ("__stack", pointer),
                    ("__gr_top", pointer),
                    ("__vr_top", pointer),
                    ("__gr_offs", int),
                    ("__vr_offs", int),
                ],
            ),
            Arch::Riscv64 => return pointer,
        };
        let tag: Rc<str> = Rc::from(tag);
        let record = self.declarations.add_record(Record {
            kind: RecordKind::Struct,
            tag: Some(tag.clone()),
            fields: Some(
                fields
                    .iter()
                    .map(|&(name, ty)| Field {
                        name: Some(Rc::from(name)),
                        ty,
                        bit_width: None,
                        aligned: None,
                        packed: false,
                    })
                    .collect(),
            ),
            pack: None,
            packed: false,
            aligned: None,
            origin: Origin {
                file: Rc::from("<built-in>"),
                line: 0,
            },
        });
        self.tags.insert(tag, Tag::Record(record));
        let record = self.declarations.intern(Type::Record(record));
        match target.arch {
            Arch::X86_64 => self.declarations.intern(Type::Array {
                element: record,
                length: Some(1),
            }),
            _ => record,
        }
    }

    /// Run `read` over `tokens` instead of the translation unit's, at their start, then resume
    /// where the translation unit was.
    pub(super) fn reading<R>(
        &mut self,
        tokens: &'t [Token],
        read: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let (saved, at) = (self.tokens, self.at);
        self.tokens = tokens;
        self.at = 0;
        let result = read(self);
        self.tokens = saved;
        self.at = at;
        result
    }

    pub(super) fn finish(self) -> Header {
        Header {
            declarations: self.declarations,
            layouts: self.layouts,
        }
    }

    // ---- the token cursor ---------------------------------------------------------------------

    pub(super) fn peek(&self) -> Option<&'t Token> {
        self.tokens.get(self.at)
    }

    pub(super) fn peek_at(&self, offset: usize) -> Option<&'t Token> {
        self.tokens.get(self.at + offset)
    }

    pub(super) fn position(&self) -> usize {
        self.at
    }

    /// Return the cursor to a position [`Parser::position`] gave.
    pub(super) fn rewind(&mut self, position: usize) {
        self.at = position;
    }

    pub(super) fn next(&mut self) -> Option<&'t Token> {
        let token = self.tokens.get(self.at);
        if token.is_some() {
            self.at += 1;
        }
        token
    }

    /// Whether the next token is the punctuator or keyword `text`.
    pub(super) fn at(&self, text: &str) -> bool {
        self.peek().is_some_and(|token| token.is(text))
    }

    pub(super) fn at_any(&self, texts: &[&str]) -> bool {
        self.peek()
            .is_some_and(|token| texts.iter().any(|text| token.is(text)))
    }

    /// Consume the next token when it is `text`.
    pub(super) fn eat(&mut self, text: &str) -> bool {
        if self.at(text) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    pub(super) fn expect(&mut self, text: &str) -> Result<&'t Token, ParseError> {
        if self.at(text) {
            Ok(self.next().expect("peeked"))
        } else {
            Err(self.error(&format!("expected '{text}'{}", self.found())))
        }
    }

    pub(super) fn identifier(&mut self) -> Result<&'t Token, ParseError> {
        match self.peek() {
            Some(token) if token.kind == Kind::Identifier => Ok(self.next().expect("peeked")),
            _ => Err(self.error(&format!("expected an identifier{}", self.found()))),
        }
    }

    /// `, found 'x'` for a diagnostic, naming the next token.
    pub(super) fn found(&self) -> String {
        match self.peek() {
            Some(token) => format!(", found '{}'", token.text),
            None => ", found the end of the input".to_string(),
        }
    }

    pub(super) fn origin(&self) -> Origin {
        let token = self.peek().or_else(|| self.tokens.last());
        match token {
            Some(token) => Origin {
                file: token.location.file.clone(),
                line: token.location.line,
            },
            None => Origin {
                file: Rc::from("<input>"),
                line: 0,
            },
        }
    }

    /// An error at the next token.
    pub(super) fn error(&self, message: &str) -> ParseError {
        let origin = self.origin();
        ParseError {
            file: origin.file.to_string(),
            line: origin.line,
            message: message.to_string(),
        }
    }

    pub(super) fn error_at(&self, origin: &Origin, message: &str) -> ParseError {
        ParseError {
            file: origin.file.to_string(),
            line: origin.line,
            message: message.to_string(),
        }
    }

    pub(super) fn layout_error(&self, origin: &Origin, error: LayoutError) -> ParseError {
        self.error_at(origin, &error.0)
    }

    /// Skip a balanced `(…)`, `[…]` or `{…}` group starting at the next token.
    /// How many arguments the parenthesized call at the cursor passes, then skip past it.
    pub(super) fn skip_call_arguments(&mut self) -> Result<usize, ParseError> {
        let start = self.at;
        self.skip_group()?;
        let inner = &self.tokens[start + 1..self.at - 1];
        let mut depth = 0usize;
        let mut commas = 0;
        for token in inner.iter().filter(|token| token.kind == Kind::Punctuator) {
            match &*token.text {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "," if depth == 0 => commas += 1,
                _ => {}
            }
        }
        Ok(if inner.is_empty() { 0 } else { commas + 1 })
    }

    pub(super) fn skip_group(&mut self) -> Result<(), ParseError> {
        let origin = self.origin();
        let mut depth = 0usize;
        loop {
            let Some(token) = self.next() else {
                return Err(self.error_at(&origin, "unbalanced brackets"));
            };
            if token.kind != Kind::Punctuator {
                continue;
            }
            match &*token.text {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
    }

    /// Skip an initializer, up to the `,` or `;` that ends it.
    fn skip_initializer(&mut self) -> Result<(), ParseError> {
        while !self.at_any(&[",", ";"]) {
            if self.peek().is_none() {
                return Err(self.error("unterminated initializer"));
            }
            if self.at_any(&["(", "[", "{"]) {
                self.skip_group()?;
            } else {
                self.next();
            }
        }
        Ok(())
    }

    // ---- types --------------------------------------------------------------------------------

    pub(super) fn int_type(&mut self, rank: IntRank, signedness: Signedness) -> TypeId {
        self.declarations.intern(Type::Int { rank, signedness })
    }

    /// The typedef `name` names, when it is one.
    pub(super) fn typedef_named(&self, name: &str) -> Option<TypedefId> {
        match self.ordinary.get(name) {
            Some(Ordinary::Typedef(id)) => Some(*id),
            _ => None,
        }
    }

    // ---- declarations -------------------------------------------------------------------------

    pub(super) fn translation_unit(&mut self) -> Result<(), ParseError> {
        while self.peek().is_some() {
            self.external_declaration()?;
        }
        Ok(())
    }

    fn external_declaration(&mut self) -> Result<(), ParseError> {
        if self.eat(";") {
            return Ok(());
        }
        if self.at_any(&["_Static_assert", "static_assert"]) {
            return self.static_assertion();
        }
        if self.at_any(&["__asm__", "__asm", "asm"]) {
            // A file-scope `asm("…");` emits code and declares nothing.
            self.next();
            self.skip_group()?;
            self.expect(";")?;
            return Ok(());
        }
        let origin = self.origin();
        let specifiers = self.specifiers(true)?;
        if self.eat(";") {
            // `struct tag { … };` or `enum { … };`: the specifiers were the declaration. A record
            // declared without a body (`struct tag;`) is declared here.
            if let Type::Record(id) = *self.declarations.ty(specifiers.ty) {
                if self.declarations.record(id).fields.is_none() {
                    self.declarations.order.push(Declared::Record(id));
                }
            }
            return Ok(());
        }
        loop {
            let declarator = self.declarator(DeclaratorKind::Named)?;
            let name_origin = declarator.origin.clone().unwrap_or_else(|| origin.clone());
            let ty = self.declared_type(&specifiers, &declarator, &name_origin)?;
            if self.at("{") {
                let Type::Function(_) = self.declarations.ty(ty) else {
                    return Err(self.error("a body may only follow a function declarator"));
                };
                self.skip_group()?;
                self.declare(&specifiers, &declarator, ty, true, name_origin)?;
                return Ok(());
            }
            self.declare(&specifiers, &declarator, ty, false, name_origin)?;
            if self.eat("=") {
                self.skip_initializer()?;
            }
            if self.eat(",") {
                continue;
            }
            self.expect(";")?;
            return Ok(());
        }
    }

    /// `_Static_assert(expression, message);`, which must hold.
    pub(super) fn static_assertion(&mut self) -> Result<(), ParseError> {
        let origin = self.origin();
        self.next();
        self.expect("(")?;
        let value = self.constant_expression()?;
        if self.eat(",") {
            while self
                .peek()
                .is_some_and(|token| token.kind == Kind::StringLiteral)
            {
                self.next();
            }
        }
        self.expect(")")?;
        self.expect(";")?;
        if value.is_zero() {
            return Err(self.error_at(&origin, "static assertion failed"));
        }
        Ok(())
    }

    /// Record what one declarator of a file-scope declaration declares.
    fn declare(
        &mut self,
        specifiers: &Specifiers,
        declarator: &Declarator,
        ty: TypeId,
        has_body: bool,
        origin: Origin,
    ) -> Result<(), ParseError> {
        let Some(name) = declarator.name.clone() else {
            return Err(self.error_at(&origin, "a declaration must name what it declares"));
        };
        let aligned = specifiers
            .attributes
            .aligned
            .max(declarator.attributes.aligned);
        if specifiers.storage == Some(StorageClass::Typedef) {
            return self.declare_typedef(name, ty, aligned, origin);
        }
        let storage = match specifiers.storage {
            Some(StorageClass::Extern) => Storage::Extern,
            Some(StorageClass::Static) => Storage::Static,
            _ => Storage::None,
        };
        match self.ordinary.get(&name) {
            Some(Ordinary::Typedef(_)) | Some(Ordinary::Constant(_)) => {
                return Err(self.error_at(
                    &origin,
                    &format!("'{name}' redeclared as a different kind of symbol"),
                ));
            }
            _ => {}
        }
        self.ordinary.insert(name.clone(), Ordinary::Object(ty));
        let asm_name = declarator.asm_name.clone();
        if let Type::Function(_) = self.declarations.ty(ty) {
            let noreturn = specifiers.noreturn
                || specifiers.attributes.noreturn
                || declarator.attributes.noreturn;
            if let Some(&index) = self.functions.get(&name) {
                let existing = &mut self.declarations.functions[index];
                existing.has_body |= has_body;
                existing.inline |= specifiers.inline;
                existing.noreturn |= noreturn;
                // `int f(int); extern inline int f(int x) { … }` is one externally linked function:
                // a later `extern` states what an earlier declaration without a storage class left
                // implicit, while `static` keeps its internal linkage over any later `extern`.
                if existing.storage == Storage::None {
                    existing.storage = storage;
                }
                if existing.asm_name.is_none() {
                    existing.asm_name = asm_name;
                }
                if has_body || existing.param_names.iter().all(Option::is_none) {
                    existing.param_names = declarator.param_names.clone();
                    existing.param_types = declarator.param_types.clone();
                }
                return Ok(());
            }
            self.functions
                .insert(name.clone(), self.declarations.functions.len());
            self.declarations
                .order
                .push(Declared::Function(self.declarations.functions.len()));
            self.declarations.functions.push(Function {
                name,
                ty,
                param_names: declarator.param_names.clone(),
                param_types: declarator.param_types.clone(),
                storage,
                inline: specifiers.inline,
                noreturn,
                has_body,
                asm_name,
                origin,
            });
            return Ok(());
        }
        if let Some(&index) = self.variables.get(&name) {
            let existing = &mut self.declarations.variables[index];
            if existing.asm_name.is_none() {
                existing.asm_name = asm_name;
            }
            // A later declaration may complete an array's length (`extern int t[]; int t[4];`).
            existing.ty = ty;
            return Ok(());
        }
        self.variables
            .insert(name.clone(), self.declarations.variables.len());
        self.declarations
            .order
            .push(Declared::Variable(self.declarations.variables.len()));
        self.declarations.variables.push(Variable {
            name,
            ty,
            storage,
            thread_local: specifiers.thread_local,
            aligned,
            asm_name,
            origin,
        });
        Ok(())
    }

    fn declare_typedef(
        &mut self,
        name: Rc<str>,
        ty: TypeId,
        aligned: Option<u64>,
        origin: Origin,
    ) -> Result<(), ParseError> {
        match self.ordinary.get(&name) {
            // C11 allows a typedef to be repeated with the same type.
            Some(Ordinary::Typedef(existing)) => {
                let existing = self.declarations.typedef(*existing);
                if self.declarations.canonical(existing.ty) != self.declarations.canonical(ty)
                    || existing.aligned != aligned
                {
                    return Err(self.error_at(
                        &origin,
                        &format!(
                            "typedef redefinition with different types ('{}' vs '{}')",
                            self.declarations.spell(ty),
                            self.declarations.spell(existing.ty)
                        ),
                    ));
                }
                Ok(())
            }
            Some(_) => Err(self.error_at(
                &origin,
                &format!("'{name}' redeclared as a different kind of symbol"),
            )),
            None => {
                let id = self.declarations.add_typedef(Typedef {
                    name: name.clone(),
                    ty,
                    aligned,
                    origin: Some(origin),
                });
                self.declarations.order.push(Declared::Typedef(id));
                self.ordinary.insert(name, Ordinary::Typedef(id));
                Ok(())
            }
        }
    }
}
