//! The shared tables of one KLIB IR file: strings, identity signatures, types, bodies and file
//! entries, with the symbol, table and container encodings every IR component uses.
//!
//! Kotlin's serialized IR is a set of parallel tables addressed by index. Nothing here knows which
//! declarations or expressions a component holds; the component writers ([`super::inline_ir`]) own
//! that and call into these tables for identities and encodings.

use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::protobuf::Pb;
use crate::types::{Ty, TyKind, TypeName};

pub(super) const FUNCTION_SYMBOL: u64 = 0;
pub(super) const CONSTRUCTOR_SYMBOL: u64 = 1;
pub(super) const ENUM_ENTRY_SYMBOL: u64 = 2;
pub(super) const FIELD_SYMBOL: u64 = 3;
pub(super) const VALUE_PARAMETER_SYMBOL: u64 = 4;
pub(super) const RETURNABLE_BLOCK_SYMBOL: u64 = 5;
pub(super) const CLASS_SYMBOL: u64 = 6;
pub(super) const TYPE_PARAMETER_SYMBOL: u64 = 7;
pub(super) const ANONYMOUS_INITIALIZER_SYMBOL: u64 = 9;
pub(super) const RECEIVER_PARAMETER_SYMBOL: u64 = 11;
pub(super) const PROPERTY_SYMBOL: u64 = 12;

/// The tables of one IR file under construction.
#[derive(Default)]
pub(super) struct IrTables {
    /// What the module's files publish for the calls between them.
    pub(super) module: std::rc::Rc<super::body_tree::ModuleFunctions>,
    pub(super) strings: Vec<String>,
    pub(super) signatures: Vec<Vec<u8>>,
    pub(super) types: Vec<Vec<u8>>,
    pub(super) bodies: Vec<Vec<u8>>,
    pub(super) file_entries: Vec<Vec<u8>>,
    /// Loops written so far. Kotlin IR identifies a loop, the target of its jumps, within its whole
    /// file.
    loops: u32,
    file_local_ids: u32,
    /// The package owning the 2.5 prepared declarations in this file, when writing that format.
    pub(super) prepared_package: Option<u32>,
    /// The type parameters a prepared inline copy erases, each with the type it writes instead.
    /// Empty outside such a copy.
    pub(super) erasures: Vec<(String, Ty)>,
    /// The type parameters of the class whose members are being written, each with its symbol.
    /// A member's types name them beside the member's own type parameters.
    pub(super) class_parameters: Vec<(Ty, u64)>,
    /// Whether a callable reference's adapter parameters are written with kotlinc's
    /// `ADAPTER_PARAMETER_FOR_CALLABLE_REFERENCE` origin, which Kotlin 2.5 introduced.
    pub(super) marks_reference_adapter_parameters: bool,
}

impl IrTables {
    /// `parameters` pairs each type parameter in scope with its symbol.
    pub(super) fn ty(&mut self, ty: Ty, parameters: &[(Ty, u64)]) -> u32 {
        self.ty_named(ty, parameters, &ParameterNames::default())
    }

    /// [`Self::ty`] of a function-class type whose arguments carry the `@ParameterName` of the
    /// declaration parameter each stands for, and whose own occurrence may carry one too.
    /// The symbol of the type parameter `ty` of the declaration being written or of its class.
    pub(super) fn type_parameter_symbol(&self, ty: Ty, parameters: &[(Ty, u64)]) -> u64 {
        let name = ty
            .non_null()
            .ty_param_name()
            .expect("a type parameter class literal names a type parameter");
        parameters
            .iter()
            .chain(&self.class_parameters)
            .find(|(parameter, _)| parameter.ty_param_name() == Some(name))
            .map(|(_, symbol)| *symbol)
            .expect("a reified type parameter is declared by the function being written")
    }

    pub(super) fn ty_named(
        &mut self,
        ty: Ty,
        parameters: &[(Ty, u64)],
        names: &ParameterNames<'_>,
    ) -> u32 {
        let erased = super::prepared_inline::erase(ty, &self.erasures);
        if erased != ty {
            return self.ty_named(erased, parameters, names);
        }
        // kotlinc writes `T & Any` as the type parameter's own type marked definitely non-null.
        let (inner, nullability) =
            match (self.definitely_not_null_original(ty, parameters), ty.kind()) {
                (Some(original), _) => (original, 2),
                (None, TyKind::DefinitelyNotNull(inner)) => (inner, 2),
                (None, TyKind::Nullable(inner)) => (inner, 0),
                (None, _) => (ty, 1),
            };
        // Kotlin IR writes a function type as its function class, marked
        // `@ExtensionFunctionType` when its first argument is the receiver.
        let extension = matches!(inner.kind(), TyKind::Fun(shape) if shape.has_receiver);
        let inner = super::body_tree::function_type_class(inner).unwrap_or(inner);
        let (classifier, arguments) = match inner.kind() {
            TyKind::Unit => (self.class_symbol(TypeName::from("kotlin/Unit")), &[][..]),
            TyKind::Nothing => (self.class_symbol(TypeName::from("kotlin/Nothing")), &[][..]),
            TyKind::BOOLEAN => (self.class_symbol(TypeName::from("kotlin/Boolean")), &[][..]),
            TyKind::Obj(classifier, arguments) => {
                (self.class_symbol(classifier), arguments.as_slice())
            }
            TyKind::TyParam(name, _) => {
                let (_, symbol) = parameters
                    .iter()
                    .chain(&self.class_parameters)
                    .find(|(parameter, _)| parameter.ty_param_name() == Some(name.as_str()))
                    .expect("supported type parameter is declared by the function or its class");
                (*symbol, &[][..])
            }
            _ => unreachable!("unsupported types are filtered before serialization"),
        };
        let mut simple = Pb::new();
        if extension {
            let annotation = self.marker_annotation(&["kotlin"], "ExtensionFunctionType");
            simple.repeated_message(1, &annotation);
        }
        if let Some(name) = names.own {
            let annotation = self.parameter_name_annotation(name);
            simple.repeated_message(1, &annotation);
        }
        simple.field_varint(2, classifier);
        // `MARKED_NULLABLE` is protobuf zero, so omission does not mean non-null. Kotlin writes
        // `NOT_SPECIFIED` explicitly for an ordinary type-parameter occurrence.
        simple.field_varint(3, nullability);
        let arguments = arguments
            .iter()
            .enumerate()
            .map(|(position, argument)| {
                let (variance, ty) = match argument.kind() {
                    TyKind::InProjection(inner) => (2, inner),
                    TyKind::OutProjection(inner) => (3, inner),
                    TyKind::StarProjection(_) => return 0,
                    _ => (1, *argument),
                };
                let argument_names = ParameterNames {
                    own: names.arguments.get(position).copied().flatten(),
                    arguments: &[],
                };
                (u64::from(self.ty_named(ty, parameters, &argument_names)) << 2) | variance
            })
            .collect::<Vec<_>>();
        simple.field_packed_varints(4, &arguments);
        let mut encoded = Pb::new();
        encoded.field_message(5, &simple);
        let bytes = encoded.canonical().into_bytes();
        if let Some(index) = self.types.iter().position(|existing| existing == &bytes) {
            return u32::try_from(index).expect("type table fits u32");
        }
        let index = u32::try_from(self.types.len()).expect("type table fits u32");
        self.types.push(bytes);
        index
    }

    /// The type parameter `ty` is the definitely non-null view of (`T & Any`): an occurrence of a
    /// declared parameter whose bound admits null, narrowed to a bound that does not.
    fn definitely_not_null_original(&self, ty: Ty, parameters: &[(Ty, u64)]) -> Option<Ty> {
        let name = ty.ty_param_name()?;
        let bound = ty.ty_param_bound()?;
        let (declared, _) = parameters
            .iter()
            .chain(&self.class_parameters)
            .find(|(parameter, _)| parameter.ty_param_name() == Some(name))?;
        (*declared != ty && !bound.is_nullable() && declared.ty_param_bound()?.is_nullable())
            .then_some(*declared)
    }

    /// A use of the annotation class `class` of `package` with no arguments, by its constructor.
    pub(super) fn marker_annotation(&mut self, package: &[&str], class: &str) -> Pb {
        self.annotation(package, class, None)
    }

    /// `@ParameterName(name = "…")`, kotlinc's mark of a function-type parameter's name.
    fn parameter_name_annotation(&mut self, name: &str) -> Pb {
        self.annotation(&["kotlin"], "ParameterName", Some(name))
    }

    /// A use of the annotation class `class` of `package` by its constructor, with the string
    /// `argument` as its one value argument when it takes one.
    fn annotation(&mut self, package: &[&str], class: &str, argument: Option<&str>) -> Pb {
        use crate::metadata::id_signature::{
            callable_signature, CallableShape, ClassScope, DeclarationContainer, Placement,
        };
        use crate::metadata::semantic::KotlinType;

        let package = package
            .iter()
            .map(|segment| (*segment).to_owned())
            .collect::<Vec<_>>();
        let string = KotlinType::class("kotlin/String");
        let classes = [ClassScope::<KotlinType> {
            name: class,
            type_parameters: Vec::new(),
            expect: false,
        }];
        let signature = callable_signature(
            DeclarationContainer {
                package: &package,
                classes: &classes,
                native_interop_library: false,
            },
            &CallableShape::<KotlinType> {
                name: "<init>",
                contexts: Vec::new(),
                receiver: None,
                params: argument.iter().map(|_| &string).collect(),
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            },
        )
        .expect("an annotation constructor over a string is signable");
        let constructor = symbol(self.public_signature(&signature), CONSTRUCTOR_SYMBOL);
        let mut annotation = Pb::new();
        annotation.field_varint(1, constructor);
        annotation.field_varint(2, 0);
        if let Some(argument) = argument {
            let ty = self.ty(Ty::obj_args_name(TypeName::from("kotlin/String"), &[]), &[]);
            let value = self.string(argument);
            let mut constant = Pb::new();
            constant.field_varint(10, u64::from(value));
            let mut operation = Pb::new();
            operation.field_varint(2, u64::from(ty));
            operation.field_message(5, &constant);
            annotation.repeated_message(5, &operation);
        }
        annotation
    }

    pub(super) fn class_symbol(&mut self, classifier: TypeName) -> u64 {
        let signature = KlibPublicIdSignature::classifier(classifier);
        let slot = self.public_signature(&signature);
        symbol(slot, CLASS_SYMBOL)
    }

    pub(super) fn enum_entry_symbol(&mut self, classifier: TypeName, name: &str) -> u64 {
        let signature = KlibPublicIdSignature::enum_entry(classifier, name);
        let slot = self.public_signature(&signature);
        symbol(slot, ENUM_ENTRY_SYMBOL)
    }

    pub(super) fn public_signature(&mut self, signature: &KlibPublicIdSignature) -> u32 {
        let package = signature
            .package()
            .segments()
            .iter()
            .map(|segment| u64::from(self.string(segment)))
            .collect::<Vec<_>>();
        let declaration = signature
            .declaration()
            .segments()
            .iter()
            .map(|segment| u64::from(self.string(segment)))
            .collect::<Vec<_>>();
        let mut common = Pb::new();
        common.field_packed_varints(1, &package);
        common.field_packed_varints(2, &declaration);
        if let Some(member) = signature.member_id() {
            common.field_fixed64(6, member);
        }
        if signature.mask() != 0 {
            common.field_varint(4, signature.mask());
        }
        let mut encoded = Pb::new();
        encoded.field_message(1, &common);
        self.signature(encoded.canonical().into_bytes())
    }

    /// A package container has no declaration name or member id. The wire encodes its absent
    /// name as one empty segment, including for the root package.
    pub(super) fn package_signature(&mut self, package: &[String]) -> u32 {
        let empty = u64::from(self.string(""));
        let package = if package.is_empty() {
            vec![empty]
        } else {
            package
                .iter()
                .map(|segment| u64::from(self.string(segment)))
                .collect()
        };
        let mut common = Pb::new();
        common.field_packed_varints(1, &package);
        common.field_packed_varints(2, &[empty]);
        let mut encoded = Pb::new();
        encoded.field_message(1, &common);
        self.signature(encoded.canonical().into_bytes())
    }

    /// The next file-local declaration or type parameter beneath `container`.
    pub(super) fn file_local_signature(&mut self, container: u32) -> u32 {
        self.file_local_ids += 1;
        let mut local = Pb::new();
        local.field_varint(1, u64::from(container));
        local.field_varint(2, u64::from(self.file_local_ids));
        let mut encoded = Pb::new();
        encoded.field_message(2, &local);
        self.signature(encoded.canonical().into_bytes())
    }

    /// The signature a call or reference of `target` names.
    pub(super) fn target_signature(&mut self, target: &super::body_tree::CallTarget) -> u32 {
        match target {
            super::body_tree::CallTarget::Public(signature) => self.public_signature(signature),
            super::body_tree::CallTarget::FilePrivate(signature) => {
                let file = self.file_signature();
                let declaration = self.public_signature(signature);
                self.composite_signature(file, declaration)
            }
            super::body_tree::CallTarget::Accessor(signature) => self.accessor_signature(signature),
            super::body_tree::CallTarget::Module { function, receiver } => {
                let module = std::rc::Rc::clone(&self.module);
                let signature = super::body_tree::module_signature(&module, *function, *receiver)
                    .expect("only a body whose module calls link is written");
                self.public_signature(signature)
            }
            super::body_tree::CallTarget::ModuleConstructor {
                class,
                parameters,
                vararg,
            } => {
                let module = std::rc::Rc::clone(&self.module);
                let signature = module
                    .constructor_signature(*class, parameters, *vararg)
                    .expect("only a body whose module calls link is written");
                self.public_signature(&signature)
            }
        }
    }

    /// A property accessor's identity: its property's public signature, its own name, and its
    /// member hash.
    pub(super) fn accessor_signature(&mut self, signature: &KlibAccessorIdSignature) -> u32 {
        let property = self.public_signature(signature.property());
        let name = self.string(signature.name());
        let mut accessor = Pb::new();
        accessor.field_varint(1, u64::from(property));
        accessor.field_varint(2, u64::from(name));
        accessor.field_varint(3, signature.member_id());
        if signature.mask() != 0 {
            accessor.field_varint(4, signature.mask());
        }
        let mut encoded = Pb::new();
        encoded.field_message(3, &accessor);
        self.signature(encoded.canonical().into_bytes())
    }

    /// A loop id no other loop of the file has.
    pub(super) fn loop_id(&mut self) -> u32 {
        let id = self.loops;
        self.loops += 1;
        id
    }

    /// Append one body-table entry and answer its index.
    pub(super) fn body(&mut self, bytes: Vec<u8>) -> u32 {
        let index = u32::try_from(self.bodies.len()).expect("body table fits u32");
        self.bodies.push(bytes);
        index
    }

    pub(super) fn file_signature(&mut self) -> u32 {
        let mut encoded = Pb::new();
        encoded.field_message(7, &Pb::new());
        self.signature(encoded.into_bytes())
    }

    pub(super) fn composite_signature(&mut self, container: u32, inner: u32) -> u32 {
        let mut composite = Pb::new();
        composite.field_varint(1, u64::from(container));
        composite.field_varint(2, u64::from(inner));
        let mut encoded = Pb::new();
        encoded.field_message(5, &composite);
        self.signature(encoded.canonical().into_bytes())
    }

    /// The backing field of the property `property` signs: the property's identity scoped to the
    /// local `<BF>`.
    pub(super) fn field_signature(&mut self, property: &KlibPublicIdSignature) -> u32 {
        let property = self.public_signature(property);
        let name = self.string("<BF>");
        let mut local = Pb::new();
        local.field_packed_varints(1, &[u64::from(name)]);
        let mut encoded = Pb::new();
        encoded.field_message(6, &local);
        let local = self.signature(encoded.canonical().into_bytes());
        self.composite_signature(property, local)
    }

    pub(super) fn type_parameter_signature(&mut self, function: u32, index: usize) -> u32 {
        let name = self.string("<TP>");
        let mut local = Pb::new();
        local.field_packed_varints(1, &[u64::from(name)]);
        local.field_varint(
            2,
            u64::try_from(index).expect("type-parameter index fits u64"),
        );
        let mut encoded = Pb::new();
        encoded.field_message(6, &local);
        let local = self.signature(encoded.canonical().into_bytes());
        self.composite_signature(function, local)
    }

    pub(super) fn local_signature(&mut self) -> u32 {
        let mut encoded = Pb::new();
        encoded.field_varint(4, self.signatures.len() as u64);
        self.signature(encoded.into_bytes())
    }

    pub(super) fn signature(&mut self, bytes: Vec<u8>) -> u32 {
        if let Some(index) = self
            .signatures
            .iter()
            .position(|existing| existing == &bytes)
        {
            return u32::try_from(index).expect("signature table fits u32");
        }
        let index = u32::try_from(self.signatures.len()).expect("signature table fits u32");
        self.signatures.push(bytes);
        index
    }

    pub(super) fn string(&mut self, value: &str) -> u32 {
        if let Some(index) = self.strings.iter().position(|existing| existing == value) {
            return u32::try_from(index).expect("string table fits u32");
        }
        let index = u32::try_from(self.strings.len()).expect("string table fits u32");
        self.strings.push(value.to_owned());
        index
    }

    pub(super) fn file_entry(&mut self, name: &str) -> u32 {
        self.file_entry_with_lines(name, &[], 0)
    }

    pub(super) fn source_file_entry(
        &mut self,
        file: &crate::metadata::klib_ir::tree::KlibIrFileEntry,
    ) -> u32 {
        self.file_entry_with_lines(
            &file.name,
            &file.line_start_offsets,
            file.first_relevant_line_index,
        )
    }

    fn file_entry_with_lines(&mut self, name: &str, offsets: &[i32], first_line: i32) -> u32 {
        let name = self.string(name);
        let mut entry = Pb::new();
        let offsets = offsets
            .iter()
            .map(|&offset| offset as u64)
            .collect::<Vec<_>>();
        entry.field_packed_varints(2, &offsets);
        if first_line != 0 {
            entry.field_varint(3, first_line as u64);
        }
        entry.field_varint(4, u64::from(name));
        let bytes = entry.into_bytes();
        if let Some(index) = self
            .file_entries
            .iter()
            .position(|existing| existing == &bytes)
        {
            return u32::try_from(index).expect("file-entry table fits u32");
        }
        let index = u32::try_from(self.file_entries.len()).expect("file-entry table fits u32");
        self.file_entries.push(bytes);
        index
    }
}

pub(super) fn symbol(signature: u32, kind: u64) -> u64 {
    (u64::from(signature) << 8) | kind
}

/// Kotlin IR's `BinaryLattice`: even bits carry the name, odd bits the type index.
pub(super) fn lattice(name: u32, ty: u32) -> u64 {
    fn spread(mut value: u64) -> u64 {
        value &= 0xffff_ffff;
        value = (value | (value << 16)) & 0x0000_ffff_0000_ffff;
        value = (value | (value << 8)) & 0x00ff_00ff_00ff_00ff;
        value = (value | (value << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
        value = (value | (value << 2)) & 0x3333_3333_3333_3333;
        (value | (value << 1)) & 0x5555_5555_5555_5555
    }
    spread(u64::from(name)) | (spread(u64::from(ty)) << 1)
}

pub(super) fn entry_table(entries: &[Vec<u8>]) -> Vec<u8> {
    let count = i32::try_from(entries.len()).expect("entry count fits i32");
    let mut bytes = (-count).to_be_bytes().to_vec();
    for entry in entries {
        leb128(
            u64::try_from(entry.len()).expect("entry length fits u64"),
            &mut bytes,
        );
    }
    for entry in entries {
        bytes.extend_from_slice(entry);
    }
    bytes
}

pub(super) fn declaration_table(declarations: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(
        &u32::try_from(declarations.len())
            .expect("declaration count fits u32")
            .to_be_bytes(),
    );
    let mut offset = 4 + declarations.len() * 12;
    for (signature, declaration) in declarations {
        bytes.extend_from_slice(&signature.to_be_bytes());
        bytes.extend_from_slice(
            &u32::try_from(offset)
                .expect("declaration offset fits u32")
                .to_be_bytes(),
        );
        bytes.extend_from_slice(
            &u32::try_from(declaration.len())
                .expect("declaration length fits u32")
                .to_be_bytes(),
        );
        offset += declaration.len();
    }
    for (_, declaration) in declarations {
        bytes.extend_from_slice(declaration);
    }
    bytes
}

/// One IR table of several files: their count, each file's size, then each file's data, in the
/// order the component lists its files.
pub(super) fn per_files(files: Vec<Vec<u8>>) -> Vec<u8> {
    let data = files.iter().map(Vec::len).sum::<usize>();
    let mut bytes = Vec::with_capacity(4 + 4 * files.len() + data);
    bytes.extend_from_slice(
        &u32::try_from(files.len())
            .expect("file count fits u32")
            .to_be_bytes(),
    );
    for file in &files {
        bytes.extend_from_slice(
            &u32::try_from(file.len())
                .expect("per-file data fits u32")
                .to_be_bytes(),
        );
    }
    for file in files {
        bytes.extend(file);
    }
    bytes
}

pub(super) fn leb128(mut value: u64, bytes: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        bytes.push(byte | if value == 0 { 0 } else { 0x80 });
        if value == 0 {
            return;
        }
    }
}

/// The `@ParameterName` a type carries: on its own occurrence, and on each argument position.
#[derive(Clone, Copy, Default)]
pub(super) struct ParameterNames<'a> {
    pub(super) own: Option<&'a str>,
    pub(super) arguments: &'a [Option<&'a str>],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrTypeParameter;
    use crate::types::TypeVariance;

    #[test]
    fn definitely_not_null_type_parameter_is_supported_encoded_and_erased() {
        let param_ty = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let dnn_ty = param_ty.marked_definitely_not_null();
        let kclass_dnn = Ty::obj_args("kotlin/reflect/KClass", &[dnn_ty]);
        let declared = [IrTypeParameter {
            name: "T".to_owned(),
            semantic_name: "T".to_owned(),
            bounds: vec![(Ty::nullable(Ty::obj("kotlin/Any")), false)],
            erased_upper_bound: Some(Ty::nullable(Ty::obj("kotlin/Any"))),
            variance: TypeVariance::Invariant,
            reified: true,
            captured_from_enclosing: false,
        }];
        assert!(super::super::body_tree::supported_type(dnn_ty, &declared));
        assert!(super::super::body_tree::supported_type(
            kclass_dnn, &declared
        ));

        let erased = super::super::prepared_inline::erase(
            dnn_ty,
            &[("T".to_owned(), Ty::nullable(Ty::obj("kotlin/Any")))],
        );
        assert_eq!(erased, Ty::obj("kotlin/Any"));

        let mut tables = IrTables::default();
        let param_symbol = symbol(0, TYPE_PARAMETER_SYMBOL);
        let dnn_index = tables.ty(dnn_ty, &[(param_ty, param_symbol)]);
        let plain_index = tables.ty(param_ty, &[(param_ty, param_symbol)]);
        assert_ne!(dnn_index, plain_index);

        let dnn_bytes = &tables.types[dnn_index as usize];
        // IrSimpleType field 5 -> classifier (field 2 = param_symbol), nullability (field 3 = 2).
        let mut expected_simple = Pb::new();
        expected_simple.field_varint(2, param_symbol);
        expected_simple.field_varint(3, 2);
        let mut expected = Pb::new();
        expected.field_message(5, &expected_simple);
        assert_eq!(dnn_bytes, &expected.canonical().into_bytes());
    }
}
