//! Common-IR record of `companion { … }` block members.
//!
//! A block member is a static member of the classifier that declares the block. Common lowering
//! places block functions and property accessors among that class's methods and records here which
//! functions, statics and properties came from a block, so the backend realizes them as class
//! statics and records them in the class's `@Metadata`. A written `companion fun C.f()` /
//! `companion val C.p` is a package declaration and is not recorded here.

use crate::fx_hash::{HashMap, HashSet};

use super::{ClassId, FunId, IrPackageProperty, Ty, TypeName};

#[derive(Clone, Debug, Default)]
pub struct IrCompanionBlocks {
    /// Function → the class whose block declared it (listed in that class's `methods`).
    functions: HashMap<FunId, ClassId>,
    /// Another file's inline template function → the class whose `companion { … }` block declared it.
    foreign_functions: HashMap<FunId, TypeName>,
    /// Static storage of block properties; its `IrStatic::owner` is the declaring class.
    storage: HashSet<u32>,
    properties: Vec<IrCompanionBlockProperty>,
    /// Block properties whose initializer is a metadata constant (`HAS_CONSTANT`).
    constant_initializers: HashSet<crate::fir::PropertyId>,
}

/// A `companion { … }` block property: a static member of `class`, realized by `storage` (a static
/// owned by that class) and/or accessor functions placed among the class's static methods.
#[derive(Clone, Debug)]
pub struct IrCompanionBlockProperty {
    pub class: TypeName,
    pub name: String,
    /// Written declaration including annotations and modifiers.
    pub declaration_span: Option<crate::diag::Span>,
    /// Span beginning at `val` or `var` for representation-level declaration-clash diagnostics.
    pub diagnostic_span: Option<crate::diag::Span>,
    /// Exact accessor declaration spans, beginning at the first accessor annotation when present.
    pub getter_diagnostic_span: Option<crate::diag::Span>,
    pub setter_diagnostic_span: Option<crate::diag::Span>,
    /// Checked FIELD-targeted applications owned by this exact property declaration. Block
    /// properties are hoisted out of the classifier's ordinary property list, so their backing
    /// field annotations travel with the stable block-property record instead of being joined by
    /// field spelling.
    pub field_annotations: crate::ir::DeclarationAnnotations,
    /// Resolved Kotlin annotation identities of the declaration. A target backend interprets
    /// the ones in its namespace (a JVM `@JvmField` makes the storage the property's surface).
    pub annotations: Box<[TypeName]>,
    /// The checked declaration flags, which decide what a target may realize the storage as.
    pub flags: crate::fir::DeclarationFlags,
    pub ty: Ty,
    pub is_var: bool,
    pub is_const: bool,
    pub has_constant: bool,
    pub visibility: crate::types::Visibility,
    /// The setter's own visibility: its declaration's (`internal set`), else the property's.
    pub setter_visibility: crate::types::Visibility,
    /// Which accessors source declared; a declared one's metadata word is not the default.
    pub modifiers: crate::ir::IrPropertyModifiers,
    pub storage: Option<u32>,
    pub getter: Option<FunId>,
    pub setter: Option<FunId>,
    pub source_order: u32,
}

impl IrCompanionBlocks {
    pub(super) fn remap_classifier_identities(
        &mut self,
        names: &HashMap<TypeName, TypeName>,
        mut remap_ty: impl FnMut(Ty) -> Ty,
    ) {
        for owner in self.foreign_functions.values_mut() {
            *owner = names.get(owner).copied().unwrap_or(*owner);
        }
        for property in &mut self.properties {
            property.class = names
                .get(&property.class)
                .copied()
                .unwrap_or(property.class);
            property.ty = remap_ty(property.ty);
        }
    }

    /// Record that `function`, listed among `owner`'s methods, was declared by `owner`'s block.
    pub fn place_function(&mut self, function: FunId, owner: ClassId) {
        self.functions.insert(function, owner);
    }

    /// Record that foreign inline template `function` was declared inside `declaring_class`'s
    /// `companion { … }` block.
    pub fn place_foreign_function(&mut self, function: FunId, declaring_class: TypeName) {
        self.foreign_functions.insert(function, declaring_class);
    }

    /// The class whose `companion { … }` block declared the foreign inline template `function`.
    pub fn foreign_declaring_class(&self, function: FunId) -> Option<TypeName> {
        self.foreign_functions.get(&function).copied()
    }

    /// The class whose block declared `function`: the static owner a same-file call names.
    pub fn declaring_class(&self, function: FunId) -> Option<ClassId> {
        self.functions.get(&function).copied()
    }

    pub fn is_function(&self, function: FunId) -> bool {
        self.functions.contains_key(&function)
    }

    pub fn has_functions(&self) -> bool {
        !self.functions.is_empty()
    }

    pub fn mark_storage(&mut self, index: u32) {
        self.storage.insert(index);
    }

    /// Whether static `index` stores a block property.
    pub fn is_storage(&self, index: u32) -> bool {
        self.storage.contains(&index)
    }

    pub fn record_property(&mut self, property: IrCompanionBlockProperty) {
        self.properties.push(property);
    }

    /// Every block property this file declares.
    pub fn properties(&self) -> impl Iterator<Item = &IrCompanionBlockProperty> {
        self.properties.iter()
    }

    /// The block properties `class` declares, for its `@Metadata`.
    pub fn properties_of(
        &self,
        class: TypeName,
    ) -> impl Iterator<Item = &IrCompanionBlockProperty> {
        self.properties
            .iter()
            .filter(move |property| property.class == class)
    }

    /// The block property whose physical backing storage is `static_index`.
    pub fn property_for_storage(&self, static_index: u32) -> Option<&IrCompanionBlockProperty> {
        self.properties
            .iter()
            .find(|property| property.storage == Some(static_index))
    }

    pub fn mark_constant_initializer(&mut self, property: crate::fir::PropertyId) {
        self.constant_initializers.insert(property);
    }

    pub fn has_constant_initializer(&self, property: crate::fir::PropertyId) -> bool {
        self.constant_initializers.contains(&property)
    }
}

impl IrPackageProperty {
    /// Whether this is a written `companion val C.p`: its receiver selects the companion scope and is
    /// not a JVM accessor parameter.
    pub fn is_companion_extension(&self) -> bool {
        self.flags.has(crate::fir::DeclarationFlags::COMPANION)
    }
}

/// Where a module declaration with no dispatch owner is realized. Common lowering fixes it once
/// from the checked declaration: a `companion { … }` block member is a static member of its
/// declaring class, anything else lives in its file's package. A target never recovers the
/// placement from another fact or falls back from one placement to the other.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrStaticPlacement {
    Package,
    CompanionBlock { declaring_class: TypeName },
}
