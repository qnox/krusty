//! Collects the module's [`ModuleIr`] from Pass 2's checked bodies: every top-level function and
//! class of every Kotlin source, numbered by file and position as the plugin IR names them.

use crate::ast::{ClassDecl, ClassKind as AstClassKind, FunBody, Modality as AstModality};
use crate::compiler::{CheckedBodyObserver, ObservedBody, ObservedDeclarationUnit, ObservedModule};
use crate::diag::Span;
use crate::fir::{CallableId, DeclarationId, DeclarationKind, PropertyId, SourceFileId};
use crate::fx_hash::HashMap;
use crate::types::TypeName;
use krusty_plugin_api::ir::{
    AnnotationIr, ClassIr, ClassKind, ClassName, Classifier, ConstructorIr, FileIr, FunctionIr,
    InitializerIr, Modality, ModuleIr, PropertyIr, SecondaryConstructorIr, TypeIdentity,
    Visibility,
};

use super::call_spans::CallSpans;
use super::constructor::{
    encode_initializer, encode_primary_constructor, encode_secondary_constructor,
};
use super::function::{
    encode_declared_function, encode_function, plugin_span, BodyScope, FunctionDeclaration,
    OwnerClass,
};
use super::property::{encode_declared_property, encode_property, PropertyDeclaration};
use super::types::package_name;

mod defaults;
use super::Refusal;
use crate::diag::kotlinc_offsets::{kotlinc_text, Utf16Offsets};

/// One encoded class's checked declaration, classifier identity, and member callable ids.
pub(crate) struct EncodedClass {
    pub(crate) classifier: TypeName,
    /// The primary constructor, which an interface does not have.
    pub(crate) constructor: Option<DeclarationId>,
    /// The secondary constructors, in the order the IR lists them.
    pub(crate) secondary_constructors: Vec<DeclarationId>,
    pub(crate) functions: Vec<CallableId>,
    pub(crate) properties: Vec<PropertyId>,
}

/// One encoded file's source identity, top-level callable ids, and encoded top-level classes.
pub(crate) struct EncodedFile {
    pub(crate) source: SourceFileId,
    pub(crate) functions: Vec<CallableId>,
    pub(crate) properties: Vec<PropertyId>,
    pub(crate) classes: Vec<EncodedClass>,
}

/// The plugin [`ModuleIr`] alongside checked source/callable identities needed to apply a
/// transformed IR back.
pub(crate) struct EncodedModule {
    pub(crate) ir: ModuleIr,
    pub(crate) files: Vec<EncodedFile>,
}

/// The plugin IR's numbering of a constructor.
#[derive(Clone, Copy)]
pub(super) struct ConstructorPosition {
    pub(super) file: u32,
    pub(super) class: u32,
    pub(super) secondary: Option<u32>,
}

#[derive(Clone, Copy)]
pub(super) enum ModuleFunctionPosition {
    TopLevel {
        file: u32,
        function: u32,
    },
    Member {
        file: u32,
        class: u32,
        function: u32,
    },
}

/// The plugin IR's numbering of a property: top-level or inside a class.
#[derive(Clone, Copy)]
pub(super) struct PropertyPosition {
    pub(super) file: u32,
    /// The index of the property's class among the file's, when it is a member.
    pub(super) class: Option<u32>,
    pub(super) property: u32,
}

/// The plugin IR's numbering of a class's `init` block.
#[derive(Clone, Copy)]
pub(super) struct InitializerPosition {
    file: u32,
    class: u32,
    initializer: u32,
}

pub(crate) struct ModuleIrEncoder<'p> {
    /// The path of each source input, in input order.
    paths: &'p [String],
    files: Vec<FileState>,
    /// The plugin IR's numbering of each function: top-level or inside a class.
    pub(super) positions: HashMap<DeclarationId, ModuleFunctionPosition>,
    /// Each class's `(file, class)` slot by declaration id.
    class_slots: HashMap<DeclarationId, (u32, u32)>,
    /// Each constructor's class and, for a secondary one, its position among that class's.
    constructors: HashMap<DeclarationId, ConstructorPosition>,
    property_positions: HashMap<DeclarationId, PropertyPosition>,
    /// The plugin IR's numbering of each `init` block.
    initializers: HashMap<DeclarationId, InitializerPosition>,
    defaults: defaults::ParameterDefaults,
    refusal: Option<Refusal>,
}

struct FileState {
    source: SourceFileId,
    ir: FileIr,
    raw_text: String,
    offsets: Utf16Offsets,
    /// Each top-level function's name, its IR once its body is checked, and its checked callable id.
    functions: Vec<(String, Option<FunctionIr>, Option<CallableId>)>,
    /// Each top-level property's name and its IR once its initializer is checked.
    properties: Vec<PropertyState>,
    /// Each class's state, header, and members, in pre-order.
    classes: Vec<ClassState>,
}

type PropertyState = (String, PropertyId, Option<PropertyIr>);

struct ClassState {
    declaration: DeclarationId,
    classifier: TypeName,
    /// The index of the enclosing class among the file's.
    outer: Option<u32>,
    header: Option<ClassHeaderData>,
    constructor: Option<ConstructorIr>,
    constructor_declaration: Option<DeclarationId>,
    secondary_constructors: Vec<(DeclarationId, Option<SecondaryConstructorIr>)>,
    initializers: Vec<Option<InitializerIr>>,
    functions: Vec<(String, Option<FunctionIr>, Option<CallableId>)>,
    properties: Vec<PropertyState>,
}

struct ClassHeaderData {
    span: krusty_plugin_api::ir::Span,
    name: String,
    companion: bool,
    kind: ClassKind,
    visibility: Visibility,
    modality: Modality,
    super_types: Vec<TypeIdentity>,
    annotations: Vec<AnnotationIr>,
}

impl<'p> ModuleIrEncoder<'p> {
    pub(crate) fn new(paths: &'p [String]) -> Self {
        Self {
            paths,
            files: Vec::new(),
            positions: HashMap::default(),
            class_slots: HashMap::default(),
            constructors: HashMap::default(),
            property_positions: HashMap::default(),
            initializers: HashMap::default(),
            defaults: defaults::ParameterDefaults::default(),
            refusal: None,
        }
    }

    fn refuse(&mut self, refusal: Refusal) {
        self.refusal.get_or_insert(refusal);
    }

    /// The module's IR, or why the plugin IR cannot spell it: the first refusal in Pass 2's order,
    /// or a declaration/body that never reached Pass 2 as supported.
    pub(super) fn finish(self) -> Result<ModuleIr, Refusal> {
        self.finish_encoded().map(|encoded| encoded.ir)
    }

    /// The module's IR paired with its checked module metadata, or why the plugin IR cannot spell it.
    pub(crate) fn finish_encoded(mut self) -> Result<EncodedModule, Refusal> {
        if let Some(refusal) = self.refusal {
            return Err(refusal);
        }
        self.attach_defaults()?;
        let mut ir_files = Vec::with_capacity(self.files.len());
        let mut meta_files = Vec::with_capacity(self.files.len());
        for file in self.files {
            let (functions, callable_ids) = finish_functions(file.source, file.functions)?;
            let mut ir_classes = Vec::with_capacity(file.classes.len());
            let mut meta_classes = Vec::with_capacity(file.classes.len());
            for class in file.classes {
                let Some(header) = class.header else {
                    return Err(Refusal {
                        source: file.source,
                        span: Span::new(0, 0),
                        what: "a class whose declaration header was not observed".into(),
                    });
                };
                let (member_fns, member_callables) =
                    finish_functions(file.source, class.functions)?;
                let (member_properties, member_property_ids) =
                    finish_properties(file.source, class.properties)?;
                let mut secondary_constructors = Vec::new();
                let mut secondary_declarations = Vec::new();
                for (declaration, constructor) in class.secondary_constructors {
                    secondary_constructors.push(constructor.ok_or_else(|| Refusal {
                        source: file.source,
                        span: Span::new(0, 0),
                        what: format!(
                            "a secondary constructor of `{}` with no checked body",
                            header.name
                        ),
                    })?);
                    secondary_declarations.push(declaration);
                }
                let initializers = class
                    .initializers
                    .into_iter()
                    .map(|initializer| {
                        initializer.ok_or_else(|| Refusal {
                            source: file.source,
                            span: Span::new(0, 0),
                            what: format!(
                                "an initializer block of `{}` with no checked body",
                                header.name
                            ),
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                ir_classes.push(ClassIr {
                    span: header.span,
                    name: header.name,
                    outer: class.outer,
                    companion: header.companion,
                    kind: header.kind,
                    visibility: header.visibility,
                    modality: header.modality,
                    super_types: header.super_types,
                    annotations: header.annotations,
                    constructor: class.constructor,
                    secondary_constructors,
                    initializers,
                    functions: member_fns,
                    properties: member_properties,
                });
                meta_classes.push(EncodedClass {
                    classifier: class.classifier,
                    constructor: class.constructor_declaration,
                    secondary_constructors: secondary_declarations,
                    functions: member_callables,
                    properties: member_property_ids,
                });
            }
            let (properties, property_ids) = finish_properties(file.source, file.properties)?;
            ir_files.push(FileIr {
                functions,
                properties,
                classes: ir_classes,
                ..file.ir
            });
            meta_files.push(EncodedFile {
                source: file.source,
                functions: callable_ids,
                properties: property_ids,
                classes: meta_classes,
            });
        }
        Ok(EncodedModule {
            ir: ModuleIr { files: ir_files },
            files: meta_files,
        })
    }
}

/// The positions of bodiless members are unordered; the first refusal in the source is kept.
fn keep_first_in_source(kept: &mut Option<Refusal>, refusal: Refusal) {
    if kept
        .as_ref()
        .is_none_or(|known| refusal.span.lo < known.span.lo)
    {
        *kept = Some(refusal);
    }
}

fn owner_class(header: &ClassHeaderData) -> OwnerClass {
    OwnerClass {
        kind: header.kind,
        modality: header.modality,
    }
}

fn finish_functions(
    source: SourceFileId,
    raw: Vec<(String, Option<FunctionIr>, Option<CallableId>)>,
) -> Result<(Vec<FunctionIr>, Vec<CallableId>), Refusal> {
    let mut functions = Vec::with_capacity(raw.len());
    let mut callable_ids = Vec::with_capacity(raw.len());
    for (name, function, callable) in raw {
        let function = function.ok_or_else(|| Refusal {
            source,
            span: Span::new(0, 0),
            what: format!("the function `{name}`, whose body is not checked as an ordinary body"),
        })?;
        let callable = callable.ok_or_else(|| Refusal {
            source,
            span: Span::new(0, 0),
            what: format!("the function `{name}`, whose callable identity is missing"),
        })?;
        functions.push(function);
        callable_ids.push(callable);
    }
    Ok((functions, callable_ids))
}

fn finish_properties(
    source: SourceFileId,
    properties: Vec<PropertyState>,
) -> Result<(Vec<PropertyIr>, Vec<PropertyId>), Refusal> {
    let mut encoded = Vec::with_capacity(properties.len());
    let mut ids = Vec::with_capacity(properties.len());
    for (name, id, property) in properties {
        encoded.push(property.ok_or_else(|| Refusal {
            source,
            span: Span::new(0, 0),
            what: format!("the property `{name}` without a checked initializer"),
        })?);
        ids.push(id);
    }
    Ok((encoded, ids))
}

/// The classes among a file's `inventory`, each followed by the classes nested in it, with the
/// enclosing class of each. Siblings keep their source order.
fn classes_in_pre_order(
    index: &crate::fir::ResolvedModuleIndex,
    inventory: &[DeclarationId],
) -> Vec<(DeclarationId, Option<DeclarationId>)> {
    let classes: Vec<(DeclarationId, Option<DeclarationId>)> = inventory
        .iter()
        .filter_map(|&declaration| {
            let anchor = index.declaration_anchor(declaration)?;
            (anchor.kind == DeclarationKind::Classifier).then_some((declaration, anchor.owner))
        })
        .collect();
    let mut nested: HashMap<Option<DeclarationId>, Vec<DeclarationId>> = HashMap::default();
    for &(declaration, outer) in &classes {
        nested.entry(outer).or_default().push(declaration);
    }
    let mut ordered = Vec::with_capacity(classes.len());
    let mut pending = vec![None];
    while let Some(next) = pending.pop() {
        if let Some(declaration) = next {
            let outer = index
                .declaration_anchor(declaration)
                .and_then(|anchor| anchor.owner);
            ordered.push((declaration, outer));
        }
        if let Some(children) = nested.get(&next) {
            pending.extend(children.iter().rev().copied().map(Some));
        }
    }
    ordered
}

impl ModuleIrEncoder<'_> {
    /// Encodes the member functions of `unit` that have no body to be checked.
    fn encode_bodiless_functions(&mut self, unit: &ObservedDeclarationUnit<'_>) {
        for (&declaration, &position) in &self.positions {
            let ModuleFunctionPosition::Member {
                file,
                class,
                function,
            } = position
            else {
                continue;
            };
            let state = &mut self.files[file as usize];
            if state.source != unit.source {
                continue;
            }
            let Some(syntax) = unit.declarations.function(unit.file, declaration) else {
                continue;
            };
            let class = &mut state.classes[class as usize];
            let Some(header) = &class.header else {
                continue;
            };
            if !matches!(syntax.body, FunBody::None)
                || !(syntax.is_abstract() || header.kind.is_interface())
            {
                continue;
            }
            match encode_declared_function(FunctionDeclaration {
                index: unit.index,
                file: unit.file,
                source: unit.source,
                offsets: &state.offsets,
                declaration,
                syntax,
                owner_class: Some(owner_class(header)),
                platform: unit.symbols.semantic_platform(),
            }) {
                Ok(encoded) => class.functions[function as usize].1 = Some(encoded),
                Err(refusal) => keep_first_in_source(&mut self.refusal, refusal),
            }
        }
    }

    /// Encodes the member properties of `unit` that have no initializer to be checked.
    fn encode_bodiless_properties(&mut self, unit: &ObservedDeclarationUnit<'_>) {
        for (&declaration, &position) in &self.property_positions {
            let Some(class) = position.class else {
                continue;
            };
            let state = &mut self.files[position.file as usize];
            if state.source != unit.source {
                continue;
            }
            let Some(syntax) = unit.declarations.property(unit.file, declaration) else {
                continue;
            };
            let class = &mut state.classes[class as usize];
            let Some(header) = &class.header else {
                continue;
            };
            if syntax.init.is_some() || syntax.delegate.is_some() || syntax.getter.is_some() {
                continue;
            }
            match encode_declared_property(PropertyDeclaration {
                index: unit.index,
                file: unit.file,
                source: unit.source,
                offsets: &state.offsets,
                declaration,
                syntax,
                owner_class: Some(owner_class(header)),
                platform: unit.symbols.semantic_platform(),
            }) {
                Ok(encoded) => {
                    class.properties[position.property as usize].2 = Some(encoded);
                }
                Err(refusal) => keep_first_in_source(&mut self.refusal, refusal),
            }
        }
    }

    fn observe_property(
        &mut self,
        observed: ObservedBody<'_>,
        declaration: DeclarationId,
        position: PropertyPosition,
    ) {
        let state = &self.files[position.file as usize];
        let owner = position
            .class
            .and_then(|class| state.classes[class as usize].header.as_ref())
            .map(owner_class);
        let calls = CallSpans::new(observed.file);
        let scope = BodyScope {
            observed: &observed,
            raw_text: &state.raw_text,
            offsets: &state.offsets,
            calls: &calls,
            positions: &self.positions,
            property_positions: &self.property_positions,
            constructors: &self.constructors,
            classes: &self.class_slots,
            owner_is_class: position.class.is_some(),
        };
        match encode_property(scope, declaration, owner) {
            Ok(property) => {
                let file = &mut self.files[position.file as usize];
                let slots = match position.class {
                    Some(class) => &mut file.classes[class as usize].properties,
                    None => &mut file.properties,
                };
                slots[position.property as usize].2 = Some(property);
            }
            Err(refusal) => self.refuse(refusal),
        }
    }
}

impl ModuleIrEncoder<'_> {
    fn observe_initializer(
        &mut self,
        observed: ObservedBody<'_>,
        declaration: DeclarationId,
        position: InitializerPosition,
    ) {
        let state = &self.files[position.file as usize];
        let calls = CallSpans::new(observed.file);
        let scope = BodyScope {
            observed: &observed,
            raw_text: &state.raw_text,
            offsets: &state.offsets,
            calls: &calls,
            positions: &self.positions,
            property_positions: &self.property_positions,
            constructors: &self.constructors,
            classes: &self.class_slots,
            owner_is_class: true,
        };
        match encode_initializer(scope, declaration) {
            Ok(encoded) => {
                self.files[position.file as usize].classes[position.class as usize].initializers
                    [position.initializer as usize] = Some(encoded)
            }
            Err(refusal) => self.refuse(refusal),
        }
    }

    /// Encodes the constructor the class at `(file, class)` declares or has by default, and the
    /// properties its parameters declare.
    fn observe_primary_constructor(&mut self, observed: ObservedBody<'_>, file: u32, class: u32) {
        let state = &self.files[file as usize];
        let class_state = &state.classes[class as usize];
        let class_declaration = class_state.declaration;
        let header = class_state
            .header
            .as_ref()
            .map(|header| (header.span, owner_class(header)));
        let (Some((decl, syntax)), Some((class_span, owner))) = (
            observed
                .declarations
                .class(observed.file, class_declaration),
            header,
        ) else {
            self.refuse(Refusal {
                source: observed.source,
                span: Span::new(0, 0),
                what: "a constructor whose enclosing class was not observed".into(),
            });
            return;
        };
        let calls = CallSpans::new(observed.file);
        let scope = BodyScope {
            observed: &observed,
            raw_text: &state.raw_text,
            offsets: &state.offsets,
            calls: &calls,
            positions: &self.positions,
            property_positions: &self.property_positions,
            constructors: &self.constructors,
            classes: &self.class_slots,
            owner_is_class: true,
        };
        match encode_primary_constructor(scope, decl, syntax, class_span, owner) {
            Ok(primary) => {
                for (declaration, property) in primary.properties {
                    let Some(position) = self.property_positions.get(&declaration) else {
                        self.refuse(Refusal {
                            source: observed.source,
                            span: syntax.span,
                            what: format!("the property `{}`", property.name),
                        });
                        return;
                    };
                    self.files[file as usize].classes[class as usize].properties
                        [position.property as usize]
                        .2 = Some(property);
                }
                self.files[file as usize].classes[class as usize].constructor =
                    Some(primary.constructor);
            }
            Err(refusal) => self.refuse(refusal),
        }
    }
}

impl ModuleIrEncoder<'_> {
    fn observe_secondary_constructor(
        &mut self,
        observed: ObservedBody<'_>,
        position: ConstructorPosition,
        secondary: u32,
    ) {
        let declaration = DeclarationId::from_raw(observed.owner.raw());
        let state = &self.files[position.file as usize];
        let class = &state.classes[position.class as usize];
        let (Some(syntax), Some(header)) = (
            observed
                .declarations
                .constructor(observed.file, declaration),
            &class.header,
        ) else {
            self.refuse(Refusal {
                source: observed.source,
                span: Span::new(0, 0),
                what: "a constructor whose enclosing class was not observed".into(),
            });
            return;
        };
        let (_, _, Some(syntax)) = syntax else {
            unreachable!("a secondary position names a secondary constructor")
        };
        let calls = CallSpans::new(observed.file);
        let scope = BodyScope {
            observed: &observed,
            raw_text: &state.raw_text,
            offsets: &state.offsets,
            calls: &calls,
            positions: &self.positions,
            property_positions: &self.property_positions,
            constructors: &self.constructors,
            classes: &self.class_slots,
            owner_is_class: true,
        };
        match encode_secondary_constructor(scope, syntax, &header.name) {
            Ok(encoded) => {
                self.files[position.file as usize].classes[position.class as usize]
                    .secondary_constructors[secondary as usize]
                    .1 = Some(encoded)
            }
            Err(refusal) => self.refuse(refusal),
        }
    }
}

impl CheckedBodyObserver for ModuleIrEncoder<'_> {
    fn begin_module(&mut self, module: ObservedModule<'_>) {
        for source in module.sources {
            let file = self.files.len() as u32;
            let mut functions = Vec::new();
            let mut properties = Vec::new();
            let mut classes = Vec::new();
            let inventory = module.index.source_inventory(source.id);
            for &declaration in inventory {
                let Some(anchor) = module.index.declaration_anchor(declaration) else {
                    continue;
                };
                if anchor.owner.is_some() {
                    continue;
                }
                let name = module.index.declaration_name(declaration).unwrap_or("");
                match anchor.kind {
                    DeclarationKind::Function => {
                        self.positions.insert(
                            declaration,
                            ModuleFunctionPosition::TopLevel {
                                file,
                                function: functions.len() as u32,
                            },
                        );
                        let callable = module
                            .index
                            .callable_for_declaration(declaration)
                            .map(|header| header.id);
                        functions.push((name.to_string(), None, callable));
                    }
                    DeclarationKind::Property => {
                        self.property_positions.insert(
                            declaration,
                            PropertyPosition {
                                file,
                                class: None,
                                property: properties.len() as u32,
                            },
                        );
                        properties.push((
                            name.to_string(),
                            PropertyId::from_raw(declaration.raw()),
                            None,
                        ));
                    }
                    // Registered below, with the classes nested in them.
                    DeclarationKind::Classifier => {}
                    _ => {
                        self.refuse(Refusal {
                            source: source.id,
                            span: Span::new(0, 0),
                            what: format!("the {:?} declaration `{name}`", anchor.kind),
                        });
                    }
                }
            }
            for (declaration, outer) in classes_in_pre_order(module.index, inventory) {
                let Some(classifier_header) = module.index.classifier_header(declaration) else {
                    let name = module.index.declaration_name(declaration).unwrap_or("");
                    self.refuse(Refusal {
                        source: source.id,
                        span: Span::new(0, 0),
                        what: format!("the class `{name}` without a classifier header"),
                    });
                    continue;
                };
                let outer = outer.and_then(|outer| self.class_slots.get(&outer));
                let outer = outer.map(|&(_, class)| class);
                self.class_slots
                    .insert(declaration, (file, classes.len() as u32));
                classes.push(ClassState {
                    declaration,
                    classifier: classifier_header.classifier,
                    outer,
                    header: None,
                    constructor: None,
                    constructor_declaration: None,
                    secondary_constructors: Vec::new(),
                    initializers: Vec::new(),
                    functions: Vec::new(),
                    properties: Vec::new(),
                });
            }
            for &declaration in inventory {
                let Some(anchor) = module.index.declaration_anchor(declaration) else {
                    continue;
                };
                let Some(owner) = anchor.owner else {
                    continue;
                };
                let Some(&(owner_file, class_idx)) = self.class_slots.get(&owner) else {
                    continue;
                };
                if owner_file != file {
                    continue;
                }
                let name = module.index.declaration_name(declaration).unwrap_or("");
                match anchor.kind {
                    DeclarationKind::Function => {
                        let fn_idx = classes[class_idx as usize].functions.len() as u32;
                        self.positions.insert(
                            declaration,
                            ModuleFunctionPosition::Member {
                                file,
                                class: class_idx,
                                function: fn_idx,
                            },
                        );
                        let callable = module
                            .index
                            .callable_for_declaration(declaration)
                            .map(|header| header.id);
                        classes[class_idx as usize].functions.push((
                            name.to_string(),
                            None,
                            callable,
                        ));
                    }
                    DeclarationKind::Property => {
                        let class = &mut classes[class_idx as usize];
                        self.property_positions.insert(
                            declaration,
                            PropertyPosition {
                                file,
                                class: Some(class_idx),
                                property: class.properties.len() as u32,
                            },
                        );
                        class.properties.push((
                            name.to_string(),
                            PropertyId::from_raw(declaration.raw()),
                            None,
                        ));
                    }
                    DeclarationKind::Constructor => {
                        let secondary = (anchor.sibling != 0).then(|| {
                            let class = &mut classes[class_idx as usize];
                            class.secondary_constructors.push((declaration, None));
                            class.secondary_constructors.len() as u32 - 1
                        });
                        self.constructors.insert(
                            declaration,
                            ConstructorPosition {
                                file,
                                class: class_idx,
                                secondary,
                            },
                        );
                    }
                    DeclarationKind::Initializer => {
                        let initializers = &mut classes[class_idx as usize].initializers;
                        self.initializers.insert(
                            declaration,
                            InitializerPosition {
                                file,
                                class: class_idx,
                                initializer: initializers.len() as u32,
                            },
                        );
                        initializers.push(None);
                    }
                    // Registered above.
                    DeclarationKind::Classifier => {}
                    other => {
                        self.refuse(Refusal {
                            source: source.id,
                            span: Span::new(0, 0),
                            what: format!("the {other:?} member `{name}`"),
                        });
                    }
                }
            }
            let package = module
                .source_map
                .get(source.id)
                .map(|file| package_name(file.package))
                .unwrap_or_default();
            self.files.push(FileState {
                source: source.id,
                ir: FileIr {
                    path: self.paths[source.id.raw() as usize].clone(),
                    package,
                    text: kotlinc_text(source.text),
                    functions: Vec::new(),
                    properties: Vec::new(),
                    classes: Vec::new(),
                },
                raw_text: source.text.to_string(),
                offsets: Utf16Offsets::new(source.text),
                functions,
                properties,
                classes,
            });
        }
        self.require_defaults(module.index);
    }

    fn observe_declaration_unit(&mut self, unit: ObservedDeclarationUnit<'_>) {
        if self.refusal.is_some() {
            return;
        }
        let Some(file_state) = self
            .files
            .iter_mut()
            .find(|state| state.source == unit.source)
        else {
            return;
        };
        for class in 0..file_state.classes.len() {
            let class_state = &file_state.classes[class];
            let Some((id, syntax)) = unit.declarations.class(unit.file, class_state.declaration)
            else {
                continue;
            };
            // The enclosing class is in the same declaration unit as the classes nested in it.
            let companion = class_state.outer.is_some_and(|outer| {
                let outer = file_state.classes[outer as usize].declaration;
                unit.declarations
                    .class(unit.file, outer)
                    .is_some_and(|(_, outer)| outer.companion == Some(id))
            });
            match encode_class_header(
                unit.source,
                unit.file,
                unit.index,
                (class_state.declaration, class_state.classifier),
                syntax,
                &file_state.offsets,
            ) {
                Ok(header) => {
                    file_state.classes[class].header = Some(ClassHeaderData {
                        companion,
                        ..header
                    })
                }
                Err(refusal) => {
                    self.refusal = Some(refusal);
                    return;
                }
            }
        }
        self.encode_bodiless_functions(&unit);
        self.encode_bodiless_properties(&unit);
    }

    fn observe(&mut self, observed: ObservedBody<'_>) {
        if self.refusal.is_some() {
            return;
        }
        let declaration = DeclarationId::from_raw(observed.owner.raw());
        if let Some(&position) = self.constructors.get(&declaration) {
            let ConstructorPosition {
                file,
                class,
                secondary,
            } = position;
            if observed.body.is_default_fragment() {
                self.observe_defaults(observed, declaration, file, true);
            } else if let Some(secondary) = secondary {
                self.observe_secondary_constructor(observed, position, secondary);
            } else {
                self.files[file as usize].classes[class as usize].constructor_declaration =
                    Some(declaration);
                self.observe_primary_constructor(observed, file, class);
            }
            return;
        }
        if let Some(&position) = self.initializers.get(&declaration) {
            self.observe_initializer(observed, declaration, position);
            return;
        }
        if let Some(&position) = self.property_positions.get(&declaration) {
            self.observe_property(observed, declaration, position);
            return;
        }
        let Some(&position) = self.positions.get(&declaration) else {
            let name = observed.index.declaration_name(declaration).unwrap_or("");
            self.refuse(Refusal {
                source: observed.source,
                span: Span::new(0, 0),
                what: format!("the body of `{name}`"),
            });
            return;
        };
        if observed.body.is_default_fragment() {
            let (file, is_member) = match position {
                ModuleFunctionPosition::TopLevel { file, .. } => (file, false),
                ModuleFunctionPosition::Member { file, .. } => (file, true),
            };
            self.observe_defaults(observed, declaration, file, is_member);
            return;
        }
        let (file, owner_class_kind) = match position {
            ModuleFunctionPosition::TopLevel { file, .. } => (file, None),
            ModuleFunctionPosition::Member { file, class, .. } => {
                let class_state = &self.files[file as usize].classes[class as usize];
                let Some(header) = &class_state.header else {
                    let name = observed.index.declaration_name(declaration).unwrap_or("");
                    self.refuse(Refusal {
                        source: observed.source,
                        span: Span::new(0, 0),
                        what: format!("the member `{name}` whose enclosing class was not observed"),
                    });
                    return;
                };
                let owner = OwnerClass {
                    kind: header.kind,
                    modality: header.modality,
                };
                (file, Some((class_state.classifier, owner)))
            }
        };
        let state = &self.files[file as usize];
        // Each body's syntax is parsed for it alone.
        let calls = CallSpans::new(observed.file);
        let scope = BodyScope {
            observed: &observed,
            raw_text: &state.raw_text,
            offsets: &state.offsets,
            calls: &calls,
            positions: &self.positions,
            property_positions: &self.property_positions,
            constructors: &self.constructors,
            classes: &self.class_slots,
            owner_is_class: owner_class_kind.is_some(),
        };
        match encode_function(scope, declaration, owner_class_kind) {
            Ok(function) => match position {
                ModuleFunctionPosition::TopLevel {
                    file,
                    function: idx,
                } => {
                    self.files[file as usize].functions[idx as usize].1 = Some(function);
                }
                ModuleFunctionPosition::Member {
                    file,
                    class,
                    function: idx,
                } => {
                    self.files[file as usize].classes[class as usize].functions[idx as usize].1 =
                        Some(function);
                }
            },
            Err(refusal) => self.refuse(refusal),
        }
    }
}

fn encode_class_header(
    source: SourceFileId,
    file: &crate::ast::File,
    index: &crate::fir::ResolvedModuleIndex,
    (declaration, classifier): (DeclarationId, TypeName),
    syntax: &ClassDecl,
    offsets: &Utf16Offsets,
) -> Result<ClassHeaderData, Refusal> {
    let name = &syntax.name;
    let refuse = |what: String| Refusal {
        source,
        span: syntax.span,
        what,
    };
    if !syntax.type_parameters.type_params.is_empty() {
        return Err(refuse(format!("the type parameters of `{name}`")));
    }
    if !syntax.context_params.is_empty() {
        return Err(refuse(format!("the context parameters of `{name}`")));
    }
    if !syntax.companion_block_members.is_empty() {
        return Err(refuse(format!("the `companion` block of `{name}`")));
    }
    if syntax.is_data
        || syntax.is_value
        || syntax.inner_of.is_some()
        || !syntax.interface_delegations.is_empty()
        || !syntax.enum_entries.is_empty()
        || !syntax.type_aliases.is_empty()
    {
        return Err(refuse(format!("the modifier or members of `{name}`")));
    }
    let kind = if syntax.singleton && syntax.kind == AstClassKind::Class {
        ClassKind::Object
    } else if !syntax.singleton && syntax.kind == AstClassKind::Interface {
        if syntax.is_fun_interface {
            ClassKind::FunInterface
        } else {
            ClassKind::Interface
        }
    } else if !syntax.singleton && syntax.kind == AstClassKind::Class {
        ClassKind::Class
    } else {
        return Err(refuse(format!("the kind of `{name}`")));
    };
    let modality = if kind.is_interface() {
        Modality::Abstract
    } else {
        match syntax.modality {
            AstModality::Final => Modality::Final,
            AstModality::Open => Modality::Open,
            AstModality::Abstract => Modality::Abstract,
            AstModality::Sealed => {
                return Err(refuse(format!("the `sealed` modifier of `{name}`")))
            }
        }
    };
    let visibility = match index
        .declaration_header(declaration)
        .map(|header| header.visibility)
    {
        Some(crate::types::Visibility::Public) => Visibility::Public,
        Some(crate::types::Visibility::Internal) => Visibility::Internal,
        Some(crate::types::Visibility::Private) => Visibility::Private,
        other => return Err(refuse(format!("the visibility {other:?} of `{name}`"))),
    };
    let start_lo = file
        .declaration_prefixes
        .at(syntax.name_span.lo)
        .map_or(syntax.span.lo, |prefix| prefix.start.lo);
    // kotlinc starts an annotated class at its first annotation.
    let start_lo = syntax
        .annotations
        .iter()
        .fold(start_lo.min(syntax.span.lo), |lo, annotation| {
            lo.min(annotation.at)
        });
    let class_span = Span::new(start_lo, syntax.span.hi);
    let span = plugin_span(offsets, class_span);
    let annotations =
        super::annotations::encode_annotations(index, declaration, syntax.annotations.len(), span)
            .map_err(refuse)?;
    let super_types = encode_supertypes(index, declaration, name).map_err(refuse)?;
    Ok(ClassHeaderData {
        span,
        annotations,
        name: super::types::class_name(classifier)
            .classes
            .pop()
            .unwrap_or_default(),
        // The caller knows the enclosing class.
        companion: false,
        kind,
        visibility,
        modality,
        super_types,
    })
}

/// The interfaces `declaration` lists, or `Any` when it lists none. A superclass is refused: the
/// class's constructor calls its constructor, which the plugin IR does not carry.
fn encode_supertypes(
    index: &crate::fir::ResolvedModuleIndex,
    declaration: DeclarationId,
    name: &str,
) -> Result<Vec<TypeIdentity>, String> {
    let Some(header) = index.classifier_header(declaration) else {
        return Err(format!("the supertypes of `{name}`"));
    };
    if header.superclass.is_some() {
        return Err(format!("the superclass of `{name}`"));
    }
    if header.interfaces.is_empty() {
        return Ok(vec![kotlin_any_type_identity()]);
    }
    header
        .interfaces
        .iter()
        .map(|interface| {
            super::types::identity(interface.get(), super::types::TypeParameters::NONE)
        })
        .collect()
}

fn kotlin_any_type_identity() -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec!["Any".into()],
            },
            arguments: Vec::new(),
        },
        nullable: false,
        annotations: Vec::new(),
    }
}
