//! What one top-level declaration tree states about its own structure, without its bodies.
//!
//! A module indexes its declarations by the identities bodies link to them under before it
//! decodes any tree. The index needs only the declaration structure: each top-level declaration,
//! the classes nested in it, and the functions, accessors and enum entries those declare. This
//! module reads that structure from the serialized message ([`scan`]) and, for trees that are
//! already decoded, from the arena ([`of_tree`]). Both produce the same [`TreeFacts`], which is
//! all the index consumes.
//!
//! Function bodies, parameters, types and initializers are not read here, and a declaration a
//! body declares (a lambda, a local class) is not part of the structure: such a declaration is
//! indexed when the tree that holds it is decoded.

use super::symbols::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
#[cfg(any(test, feature = "test-support"))]
use super::tree::{KlibIrClassId, KlibIrFunctionId, KlibIrMember};
use super::tree_decoding::{FileTables, Msg};
#[cfg(any(test, feature = "test-support"))]
use super::KlibIrDeclarationTree;
use super::KlibIrDecodeError;
use crate::metadata::semantic::declaration_visibility;
use crate::types::Visibility;

/// A function the structure of a tree declares.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FunctionFact {
    pub(super) signature: KlibIrSignature,
    /// The tree's own declaration, or an accessor of the property it declares.
    pub(super) top_level: bool,
    /// The declaration flags the function is serialized with.
    pub(super) flags: u64,
    /// Whether any value parameter is serialized with a default value.
    pub(super) parameter_defaults: bool,
    /// The signature of each annotation constructor the function is annotated with.
    pub(super) annotations: Vec<KlibIrSignature>,
}

/// A class the structure of a tree declares.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ClassFact {
    /// The member index taken at each class on the way from the tree's declaration to this class.
    pub(super) path: Box<[u32]>,
    pub(super) symbol: KlibIrSymbol,
    /// Whether the class is an enum entry's class, or nested in one.
    pub(super) in_enum_entry: bool,
    /// Whether the class, or a class it is nested in through class members, is private.
    pub(super) private: bool,
    /// The functions, constructors and property accessors it declares, in member order.
    pub(super) functions: Vec<KlibIrSignature>,
    /// The enum entries it declares directly.
    pub(super) enum_entries: Vec<KlibIrSignature>,
    /// The classes nested directly in it, through class members and enum entries, in member order.
    pub(super) children: Vec<u32>,
}

/// A top-level property of a tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PropertyFact {
    pub symbol: KlibIrSymbol,
    /// The backing field's symbol and whether it has an initializer.
    pub backing: Option<(KlibIrSymbol, bool)>,
}

/// What kind of declaration a tree is the declaration of.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum RootFact {
    Function,
    Class,
    Property(Box<PropertyFact>),
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TreeFacts {
    pub(super) root: RootFact,
    /// The functions the structure declares, the tree's own declaration first when it is one.
    pub(super) functions: Vec<FunctionFact>,
    /// The classes the structure declares, the tree's own declaration first when it is one.
    pub(super) classes: Vec<ClassFact>,
}

// ---- reading the serialized message ---------------------------------------------------------

/// The facts of the top-level declaration `msg`.
pub(super) fn scan(
    file: &mut FileTables<'_>,
    msg: &Msg<'_>,
) -> Result<TreeFacts, KlibIrDecodeError> {
    let mut scanner = Scanner {
        file,
        facts: TreeFacts {
            root: RootFact::Other,
            functions: Vec::new(),
            classes: Vec::new(),
        },
    };
    let (kind, declaration) = msg
        .oneof(1..=12, "IrDeclaration")?
        .ok_or_else(|| msg.error("declaration is empty"))?;
    match kind {
        2 => {
            scanner.facts.root = RootFact::Class;
            scanner.class(&declaration, Vec::new(), false, false)?;
        }
        3 | 6 => {
            scanner.facts.root = RootFact::Function;
            scanner.function(&declaration, true)?;
        }
        4 => {
            scanner.enum_entry(&declaration, Vec::new(), None)?;
        }
        7 => scanner.property(&declaration)?,
        _ => {}
    }
    Ok(scanner.facts)
}

struct Scanner<'t, 'a> {
    file: &'t mut FileTables<'a>,
    facts: TreeFacts,
}

impl Scanner<'_, '_> {
    fn symbol(&mut self, base: &Msg<'_>) -> Result<KlibIrSymbol, KlibIrDecodeError> {
        let code = base.required_varint(1, "declaration symbol")?;
        self.file.signatures.symbol(code)
    }

    /// The function `declaration` (an `IrFunction` or `IrConstructor`), recorded; its signature.
    fn function(
        &mut self,
        declaration: &Msg<'_>,
        top_level: bool,
    ) -> Result<KlibIrSignature, KlibIrDecodeError> {
        let function = declaration.required(1, "function base")?;
        let base = function.required(1, "declaration base")?;
        let signature = self.symbol(&base)?.signature;
        let flags = base.varint(4, "declaration flags")?.unwrap_or(0);
        let mut parameter_defaults = false;
        for parameter in function.messages(6, "regular parameter")? {
            parameter_defaults |= parameter.varint(4, "default value")?.is_some();
        }
        let annotations = base
            .messages(5, "annotation")?
            .iter()
            .map(|annotation| {
                let code = annotation.required_varint(1, "annotation constructor")?;
                Ok(self.file.signatures.symbol(code)?.signature)
            })
            .collect::<Result<_, KlibIrDecodeError>>()?;
        self.facts.functions.push(FunctionFact {
            signature: signature.clone(),
            top_level,
            flags,
            parameter_defaults,
            annotations,
        });
        Ok(signature)
    }

    fn property(&mut self, declaration: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        let base = declaration.required(1, "declaration base")?;
        let symbol = self.symbol(&base)?;
        let backing = declaration
            .message(3, "backing field")?
            .map(|field| {
                let base = field.required(1, "declaration base")?;
                Ok::<_, KlibIrDecodeError>((
                    self.symbol(&base)?,
                    field.varint(3, "field initializer")?.is_some(),
                ))
            })
            .transpose()?;
        self.facts.root = RootFact::Property(Box::new(PropertyFact { symbol, backing }));
        for accessor in [
            declaration.message(4, "getter")?,
            declaration.message(5, "setter")?,
        ]
        .into_iter()
        .flatten()
        {
            self.function(&accessor, true)?;
        }
        Ok(())
    }

    /// The class `declaration` at `path`; its index among the classes of the tree.
    fn class(
        &mut self,
        declaration: &Msg<'_>,
        path: Vec<u32>,
        in_enum_entry: bool,
        enclosing_private: bool,
    ) -> Result<u32, KlibIrDecodeError> {
        let base = declaration.required(1, "declaration base")?;
        let symbol = self.symbol(&base)?;
        let private = enclosing_private
            || declaration_visibility(base.varint(4, "declaration flags")?.unwrap_or(0))
                == Visibility::Private;
        let index = u32::try_from(self.facts.classes.len()).expect("a tree's classes fit u32");
        self.facts.classes.push(ClassFact {
            path: path.clone().into(),
            symbol,
            in_enum_entry,
            private,
            functions: Vec::new(),
            enum_entries: Vec::new(),
            children: Vec::new(),
        });
        let mut functions = Vec::new();
        let mut enum_entries = Vec::new();
        let mut children = Vec::new();
        for (member_index, member) in declaration.messages(5, "class member")?.iter().enumerate() {
            let Some((kind, member)) = member.oneof(1..=12, "IrDeclaration")? else {
                return Err(declaration.error("declaration is empty"));
            };
            let mut at = path.clone();
            at.push(u32::try_from(member_index).expect("a class's members fit u32"));
            match kind {
                2 => children.push(self.class(&member, at, in_enum_entry, private)?),
                3 | 6 => functions.push(self.function(&member, false)?),
                7 => {
                    for accessor in [member.message(4, "getter")?, member.message(5, "setter")?]
                        .into_iter()
                        .flatten()
                    {
                        functions.push(self.function(&accessor, false)?);
                    }
                }
                4 => {
                    let entry = self.enum_entry(&member, at, Some(private))?;
                    enum_entries.extend(entry.signature);
                    children.extend(entry.class);
                }
                _ => {}
            }
        }
        let fact = &mut self.facts.classes[index as usize];
        fact.functions = functions;
        fact.enum_entries = enum_entries;
        fact.children = children;
        Ok(index)
    }

    /// An enum entry at `path`. Directly under a class (`private` known) the entry's class is
    /// nested in that class's structure; at a tree's root it starts the structure.
    fn enum_entry(
        &mut self,
        declaration: &Msg<'_>,
        path: Vec<u32>,
        private: Option<bool>,
    ) -> Result<EntryFacts, KlibIrDecodeError> {
        let base = declaration.required(1, "declaration base")?;
        let symbol = self.symbol(&base)?;
        let signature = (symbol.kind == KlibIrSymbolKind::EnumEntry).then_some(symbol.signature);
        let class = declaration
            .message(4, "enum entry class")?
            .map(|class| self.class(&class, path, true, private.unwrap_or(false)))
            .transpose()?;
        Ok(EntryFacts { signature, class })
    }
}

/// What an enum entry declares: its signature when it is an enum entry symbol, and the index of
/// its class among the classes of the tree.
struct EntryFacts {
    signature: Option<KlibIrSignature>,
    class: Option<u32>,
}

// ---- reading a decoded tree -----------------------------------------------------------------

/// The facts of a tree that is already decoded.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn of_tree(tree: &KlibIrDeclarationTree) -> TreeFacts {
    let mut facts = TreeFacts {
        root: RootFact::Other,
        functions: Vec::new(),
        classes: Vec::new(),
    };
    let arena = &tree.arena;
    let mut seen = std::collections::HashSet::new();
    let mut function = |facts: &mut TreeFacts, id: KlibIrFunctionId, top_level: bool| {
        let function = arena.function(id);
        if !seen.insert(id.0) {
            return function.base.symbol.signature.clone();
        }
        facts.functions.push(FunctionFact {
            signature: function.base.symbol.signature.clone(),
            top_level,
            flags: function.base.flags,
            parameter_defaults: function
                .regular_parameters
                .iter()
                .any(|parameter| parameter.default_value.is_some()),
            annotations: function
                .base
                .annotations
                .iter()
                .map(|annotation| annotation.access.symbol.signature.clone())
                .collect(),
        });
        function.base.symbol.signature.clone()
    };
    match &tree.declaration {
        KlibIrMember::Class(id) => {
            facts.root = RootFact::Class;
            class_facts(tree, &mut facts, &mut seen, *id, Vec::new(), false, false);
        }
        KlibIrMember::Function(id) => {
            facts.root = RootFact::Function;
            function(&mut facts, *id, true);
        }
        KlibIrMember::EnumEntry(entry) => {
            if let Some(class) = entry.class {
                class_facts(tree, &mut facts, &mut seen, class, Vec::new(), true, false);
            }
        }
        KlibIrMember::Property(property) => {
            facts.root = RootFact::Property(Box::new(PropertyFact {
                symbol: property.base.symbol.clone(),
                backing: property
                    .backing_field
                    .as_ref()
                    .map(|field| (field.base.symbol.clone(), field.initializer.is_some())),
            }));
            for accessor in property.getter.into_iter().chain(property.setter) {
                function(&mut facts, accessor, true);
            }
        }
        KlibIrMember::Field(_)
        | KlibIrMember::AnonymousInitializer { .. }
        | KlibIrMember::TypeAlias(_) => {}
    }
    facts
}

#[cfg(any(test, feature = "test-support"))]
fn class_facts(
    tree: &KlibIrDeclarationTree,
    facts: &mut TreeFacts,
    seen: &mut std::collections::HashSet<u32>,
    id: KlibIrClassId,
    path: Vec<u32>,
    in_enum_entry: bool,
    enclosing_private: bool,
) -> u32 {
    let arena = &tree.arena;
    let class = arena.class(id);
    let private =
        enclosing_private || declaration_visibility(class.base.flags) == Visibility::Private;
    let index = u32::try_from(facts.classes.len()).expect("a tree's classes fit u32");
    facts.classes.push(ClassFact {
        path: path.clone().into(),
        symbol: class.base.symbol.clone(),
        in_enum_entry,
        private,
        functions: Vec::new(),
        enum_entries: Vec::new(),
        children: Vec::new(),
    });
    let mut functions = Vec::new();
    let mut enum_entries = Vec::new();
    let mut children = Vec::new();
    for (member_index, member) in class.members.iter().enumerate() {
        let mut at = path.clone();
        at.push(u32::try_from(member_index).expect("a class's members fit u32"));
        let mut declared = |facts: &mut TreeFacts,
                            seen: &mut std::collections::HashSet<u32>,
                            function: KlibIrFunctionId| {
            let id = function;
            let function = arena.function(id);
            if seen.insert(id.0) {
                facts.functions.push(FunctionFact {
                    signature: function.base.symbol.signature.clone(),
                    top_level: false,
                    flags: function.base.flags,
                    parameter_defaults: function
                        .regular_parameters
                        .iter()
                        .any(|parameter| parameter.default_value.is_some()),
                    annotations: function
                        .base
                        .annotations
                        .iter()
                        .map(|annotation| annotation.access.symbol.signature.clone())
                        .collect(),
                });
            }
            functions.push(function.base.symbol.signature.clone());
        };
        match member {
            KlibIrMember::Class(nested) => {
                children.push(class_facts(
                    tree,
                    facts,
                    seen,
                    *nested,
                    at,
                    in_enum_entry,
                    private,
                ));
            }
            KlibIrMember::Function(function) => declared(facts, seen, *function),
            KlibIrMember::Property(property) => {
                for accessor in property.getter.into_iter().chain(property.setter) {
                    declared(facts, seen, accessor);
                }
            }
            KlibIrMember::EnumEntry(entry) => {
                if entry.base.symbol.kind == KlibIrSymbolKind::EnumEntry {
                    enum_entries.push(entry.base.symbol.signature.clone());
                }
                if let Some(nested) = entry.class {
                    children.push(class_facts(tree, facts, seen, nested, at, true, private));
                }
            }
            KlibIrMember::Field(_)
            | KlibIrMember::AnonymousInitializer { .. }
            | KlibIrMember::TypeAlias(_) => {}
        }
    }
    let fact = &mut facts.classes[index as usize];
    fact.functions = functions;
    fact.enum_entries = enum_entries;
    fact.children = children;
    index
}
