//! Static properties a classifier or package publishes from compiled classes.
//!
//! A Java static field, a `companion object` property hoisted onto its outer class, a top-level
//! `const val` on a package facade, and a `companion { … }` block property all read as a property
//! with no receiver. This module finds the classfile realization of each, joins it with the
//! declaration's Kotlin metadata when there is one, and normalizes it into the common
//! [`PropertyInfo`] with receiver-less accessors. The provider facade only asks for the property.

use super::*;
use crate::libraries::LibConst;

/// Read stability of a member property accessor, keyed by accessor owner, name and JVM descriptor.
pub(super) type PropertyStabilityByAccessor =
    crate::fx_hash::HashMap<(TypeName, String, String), PropertyStabilityByModule>;

pub(super) struct PropertyStabilityByModule {
    pub(super) within_module: crate::libraries::PropertyReadStability,
    pub(super) across_modules: crate::libraries::PropertyReadStability,
}

impl JvmLibraries {
    fn metadata_static_companion_consts_for_class(
        &self,
        ci: &crate::jvm::classreader::ClassInfo,
    ) -> crate::fx_hash::HashMap<String, LibraryConst> {
        let Some(companion) = self
            .cp
            .find_nested_class(ci.this_class, crate::names::COMPANION_OBJECT_NAME)
        else {
            return crate::fx_hash::HashMap::default();
        };
        let prop_rets: crate::fx_hash::HashMap<_, _> = self
            .cp
            .class_members(&companion)
            .class_properties
            .iter()
            .filter_map(|p| p.ret_class.map(|ret| (p.name.clone(), ret)))
            .collect();
        Self::const_fields(&ci.fields, |f| {
            prop_rets
                .get(&f.name)
                .map(|&ret| kotlin_type_name_to_ty(ret))
        })
    }

    pub(super) fn constants_for_class(
        &self,
        semantic: TypeName,
        ci: &crate::jvm::classreader::ClassInfo,
    ) -> crate::fx_hash::HashMap<String, LibraryConst> {
        if let Some(owner) = semantic.nested_owner() {
            if self
                .cp
                .builtin_companion_object(owner)
                .is_some_and(|(_, companion)| companion == semantic)
            {
                return Self::const_fields(&ci.fields, |field| {
                    Some(declared_desc_to_ty(&field.descriptor))
                });
            }
            if let Some(outer) = self.cp.find_name(owner) {
                let is_companion = super::metadata::class_companion_name(&outer)
                    .and_then(|name| crate::types::existing_type_name_nested_child(owner, &name))
                    == Some(semantic);
                if is_companion {
                    return self.metadata_static_companion_consts_for_class(&outer);
                }
            }
        }
        let declared: crate::fx_hash::HashMap<_, _> = self
            .cp
            .class_members(ci)
            .class_properties
            .iter()
            .filter(|property| property.is_const)
            .filter_map(|property| {
                property
                    .ret_class
                    .map(|ty| (property.name.as_str(), kotlin_type_name_to_ty(ty)))
            })
            .collect();
        Self::const_fields(&ci.fields, |field| {
            declared.get(field.name.as_str()).copied()
        })
    }

    /// Metadata declaration realized by one exact JVM field. The field name and descriptor are a
    /// single provider-boundary identity; source spelling alone is not enough because companion and
    /// facade storage may share a class with unrelated fields.
    pub(super) fn metadata_property_for_field(
        &self,
        internal: TypeName,
        field_name: &str,
        field_descriptor: &str,
    ) -> Option<super::metadata::MetaProp> {
        let realizes_field = |property: &super::metadata::MetaProp| {
            property
                .field
                .as_ref()
                .is_some_and(|field| field.name == field_name && field.desc == field_descriptor)
        };
        let ci = self.cp.find_name(internal)?;
        if let Some(property) = self
            .cp
            .class_members(&ci)
            .class_properties
            .iter()
            .find(|property| realizes_field(property))
            .cloned()
        {
            return Some(property);
        }
        // A top-level const lives in package-facade metadata; an outer class may instead hold the
        // physical storage of its companion's declaration. In both cases metadata names the field.
        if let Some(property) = self
            .cp
            .meta_properties_name(internal)
            .iter()
            .find(|property| realizes_field(property))
            .cloned()
        {
            return Some(property);
        }
        let companion_name = super::metadata::class_companion_name(&ci)?;
        let companion = crate::types::existing_type_name_nested_child(internal, &companion_name)?;
        let companion = self.cp.find_name(companion)?;
        self.cp
            .class_members(&companion)
            .class_properties
            .iter()
            .find(|property| realizes_field(property))
            .cloned()
    }

    pub(super) fn library_const(value: &crate::jvm::classreader::ConstVal) -> LibConst {
        use crate::jvm::classreader::ConstVal;

        match value {
            ConstVal::Int(value) => LibConst::Int(*value),
            ConstVal::Long(value) => LibConst::Long(*value),
            ConstVal::Float(value) => LibConst::Float(*value),
            ConstVal::Double(value) => LibConst::Double(*value),
            ConstVal::Str(value) => LibConst::Str(value.clone()),
        }
    }

    pub(super) fn const_fields<F>(
        fields: &[crate::jvm::classreader::FieldSig],
        mut ty: F,
    ) -> crate::fx_hash::HashMap<String, LibraryConst>
    where
        F: FnMut(&crate::jvm::classreader::FieldSig) -> Option<Ty>,
    {
        fields
            .iter()
            .filter_map(|field| {
                let ty = ty(field)?;
                let value = Self::library_const(field.const_value.as_ref()?);
                Some((field.name.clone(), LibraryConst { ty, value }))
            })
            .collect()
    }

    /// The receiver-less property `internal.name` names, published in `internal`'s namespace: a
    /// `companion { … }` block property, or a static field (a Java static, or the outer-class
    /// storage of a companion `@JvmField`).
    pub(super) fn classifier_associated_property(
        &self,
        internal: TypeName,
        name: &str,
    ) -> Option<PropertyInfo> {
        let mut property = self.companion_block_property(internal, name).or_else(|| {
            self.associated_property_for_static_field(
                self.classifier_static_field_name(internal, name)?,
            )
        })?;
        property.associated_classifier = Some(internal);
        Some(property)
    }

    /// A `companion { … }` block property of `internal`, declared by its class `@Metadata`: a static
    /// member of the class read and written with no receiver. It is normalized like a top-level
    /// property with the class in the facade's place: its public static accessors take only its
    /// context parameters, and a `const val` is the public static final field its
    /// `JvmPropertySignature` names, whose `ConstantValue` is the declaration's constant.
    fn companion_block_property(&self, internal: TypeName, name: &str) -> Option<PropertyInfo> {
        let class = self.cp.find_name(internal)?;
        let declaration = self
            .cp
            .class_members(&class)
            .class_properties
            .iter()
            .find(|property| property.is_companion_block_member && property.name == name)?;
        let accessor = |jvm_name: &str, descriptor: &str| {
            class
                .methods
                .iter()
                .find(|method| {
                    method.is_static() && method.name == jvm_name && method.descriptor == descriptor
                })
                .map(|method| StaticAccessor {
                    owner: internal,
                    public: method.is_public(),
                })
        };
        let mut properties = self
            .static_metadata_property(declaration, internal, None, accessor)
            .into_iter()
            .collect::<Vec<_>>();
        if let Some(field) = self.declared_static_field(&class, internal, declaration) {
            super::super::top_level_properties::merge_metadata_const(
                name,
                declaration,
                &field,
                field.deprecated_hidden,
                &mut properties,
            );
        }
        let mut property = properties.pop()?;
        property.associated_classifier = Some(internal);
        property.associated_access_owner = Some(internal);
        property.companion_associated = true;
        self.register_external_property(
            &mut property,
            Some(SemanticCallableOwner::Classifier(internal)),
        );
        Some(property)
    }

    /// The public static final field of `class` that `declaration`'s `JvmPropertySignature` names,
    /// typed by the declaration and carrying the field's `ConstantValue`.
    fn declared_static_field(
        &self,
        class: &crate::jvm::classreader::ClassInfo,
        internal: TypeName,
        declaration: &super::metadata::MetaProp,
    ) -> Option<JvmStaticField> {
        let signature = declaration.field.as_ref()?;
        let field = class.fields.iter().find(|field| {
            field.name == signature.name
                && field.descriptor == signature.desc
                && field.access & 0x0019 == 0x0019 // PUBLIC | STATIC | FINAL
        })?;
        let ty = declared_property_ty(declaration, Some(declared_desc_to_ty(&field.descriptor)))?;
        let constant = field.const_value.as_ref().map(|value| LibraryConst {
            ty,
            value: Self::library_const(value),
        });
        let mut field = JvmStaticField {
            external_identity: None,
            owner: internal,
            name: field.name.clone(),
            descriptor: field.descriptor.clone(),
            ty,
            constant,
            visibility: declaration.visibility,
            is_final: true,
            deprecated_hidden: self.property_hidden_at_api(declaration),
        };
        self.register_external_static_field(&mut field);
        Some(field)
    }

    pub(super) fn top_level_static_field(
        &self,
        package: TypeName,
        name: &str,
    ) -> Option<JvmStaticField> {
        // A top-level `const val` is a `public static final` field on the package facade that carries
        // it. This classfile scan stays entirely inside the JVM provider.
        self.cp
            .package_facades_name(package)
            .into_iter()
            .find_map(|facade| self.static_field_name(facade, name))
    }

    pub(super) fn static_field_name(
        &self,
        internal: TypeName,
        name: &str,
    ) -> Option<JvmStaticField> {
        let mut stack = vec![internal];
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur) {
                continue;
            }
            let Some(ci) = self.cp.find_name(cur) else {
                continue;
            };
            if let Some(f) = ci.fields.iter().find(|f| {
                f.name == name
                    && f.access & 0x0008 != 0
                    // Publish every non-private associated declaration. Kotlin visibility is
                    // enforced by the resolver at the lexical use site; dropping `protected`
                    // here made a valid subclass read indistinguishable from a missing property.
                    && f.access & 0x0002 == 0
            }) {
                let erased_ty = declared_desc_to_ty(&f.descriptor);
                let metadata = self.metadata_property_for_field(cur, &f.name, &f.descriptor);
                let ty = if ci.meta.is_present() {
                    let semantic = f
                        .signature
                        .as_deref()
                        .and_then(|signature| parse_concrete_field_gsig(signature, &f.descriptor))
                        .map(|ty| self.semanticize_jvm_type(ty))
                        .unwrap_or(erased_ty);
                    metadata
                        .as_ref()
                        .and_then(|property| declared_property_ty(property, None))
                        .unwrap_or(semantic)
                } else {
                    self.java_field_declared_type(
                        f.signature.as_deref().and_then(|signature| {
                            parse_declared_concrete_field_gsig(signature, &f.descriptor)
                        }),
                        erased_ty,
                        f,
                        self.java_nullness_scope(&ci),
                    )
                };
                // A Java field with a constant value loses its platform nullability, like
                // kotlinc's FIR Java enhancement: the value is a literal, never `null`. An explicit
                // `@Nullable` declaration stays nullable.
                let constant = f
                    .const_value
                    .as_ref()
                    .map(|value| LibraryConst {
                        ty,
                        value: Self::library_const(value),
                    })
                    .or_else(|| self.source_field_constant(cur, &f.name, &f.descriptor, ty));
                let ty = if constant.is_some() && ty.is_platform_nullable() {
                    ty.non_null()
                } else {
                    ty
                };
                let constant = constant.map(|constant| LibraryConst { ty, ..constant });
                let mut field = JvmStaticField {
                    external_identity: None,
                    owner: cur,
                    name: name.to_string(),
                    descriptor: f.descriptor.clone(),
                    ty,
                    constant,
                    visibility: if f.access & 0x0001 != 0 {
                        Visibility::Public
                    } else if f.access & 0x0004 != 0 {
                        Visibility::Protected
                    } else {
                        Visibility::PackagePrivate
                    },
                    is_final: f.access & 0x0010 != 0,
                    deprecated_hidden: metadata
                        .as_ref()
                        .is_some_and(|property| self.property_hidden_at_api(property)),
                };
                self.register_external_static_field(&mut field);
                return Some(field);
            }
            if let Some(superclass) = ci.super_class {
                stack.push(superclass);
            }
            stack.extend(ci.interfaces.iter_ids());
        }
        None
    }

    /// The companion of `outer` whose metadata declares the property the static field
    /// `field_name` of `outer` realizes: the outer-class storage of a companion `const` or
    /// `@JvmField` property.
    fn companion_declaring_field(
        &self,
        outer: TypeName,
        field_name: &str,
        field_descriptor: &str,
    ) -> Option<TypeName> {
        let outer_class = self.cp.find_name(outer)?;
        let companion_name = super::metadata::class_companion_name(&outer_class)?;
        let companion = crate::types::existing_type_name_nested_child(outer, &companion_name)?;
        let companion_class = self.cp.find_name(companion)?;
        self.cp
            .class_members(&companion_class)
            .class_properties
            .iter()
            .any(|property| {
                property
                    .field
                    .as_ref()
                    .is_some_and(|field| field.name == field_name && field.desc == field_descriptor)
            })
            .then_some(companion)
    }

    /// Physical storage for a companion-declared `@JvmField` property lives on the outer class.
    /// Keep that placement inside the JVM provider: the semantic owner remains the companion and
    /// callers receive an ordinary associated property with an opaque external accessor identity.
    fn classifier_static_field_name(
        &self,
        internal: TypeName,
        name: &str,
    ) -> Option<JvmStaticField> {
        self.static_field_name(internal, name).or_else(|| {
            let outer = internal.nested_owner()?;
            let outer_class = self.cp.find_name(outer)?;
            let is_companion =
                super::metadata::class_companion_name(&outer_class).and_then(|companion| {
                    crate::types::existing_type_name_nested_child(outer, &companion)
                }) == Some(internal);
            if !is_companion {
                return None;
            }
            let companion = self.cp.find_name(internal)?;
            let field = self.static_field_name(outer, name)?;
            self.cp
                .class_members(&companion)
                .class_properties
                .iter()
                .any(|property| {
                    property.field.as_ref().is_some_and(|signature| {
                        signature.name == field.name && signature.desc == field.descriptor
                    })
                })
                .then_some(field)
        })
    }

    fn register_external_static_field(&self, field: &mut JvmStaticField) {
        let descriptor = field.descriptor.clone();
        let source_name = field.name.clone();
        let mut declaration = LibraryCallable::library(
            field.owner,
            source_name.clone(),
            Vec::new(),
            field.ty,
            field.ty.platform_lower_bound(),
            descriptor,
        );
        declaration.declaration_owner = Some(SemanticCallableOwner::Classifier(field.owner));
        declaration.physical_name = (field.name != source_name).then(|| field.name.clone());
        declaration.external_identity = Some(self.cp.intern_external_callable(
            &declaration,
            crate::libraries::ExternalCallableKind::StaticFieldRead,
            Some(SemanticCallableOwner::Classifier(field.owner)),
        ));
        field.external_identity = declaration.external_identity;
    }

    /// Join a package facade's static field with the metadata property it realizes. A `const val`
    /// keeps its metadata declaration and gains the field's constant. A top-level `@JvmField`
    /// property has no getter: the field is its only accessor, so it is published as the
    /// field-backed property a qualified read selects.
    pub(super) fn merge_top_level_field_property(
        &self,
        name: &str,
        field: &JvmStaticField,
        properties: &mut Vec<PropertyInfo>,
    ) {
        let Some(metadata) =
            self.metadata_property_for_field(field.owner, &field.name, &field.descriptor)
        else {
            return;
        };
        let deprecated_hidden = field.deprecated_hidden;
        super::super::top_level_properties::merge_metadata_const(
            name,
            &metadata,
            field,
            deprecated_hidden,
            properties,
        );
        if metadata.name == name
            && metadata.getter.is_none()
            && !metadata.is_const
            && !metadata.is_extension
            && metadata.context_params.is_empty()
        {
            // The field's access flags are the JVM realization; an `internal` property's field is
            // public. Kotlin visibility comes from the declaration's metadata.
            let field = JvmStaticField {
                visibility: metadata.visibility,
                ..field.clone()
            };
            properties.extend(self.associated_property_for_static_field(field));
        }
    }

    pub(super) fn associated_property_for_static_field(
        &self,
        field: JvmStaticField,
    ) -> Option<PropertyInfo> {
        let (getter, setter) = self.static_field_accessors(&field);
        let companion_storage =
            self.companion_declaring_field(field.owner, &field.name, &field.descriptor);
        let mut property = PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: field.name,
            kind: PropKind::TopLevel,
            receiver: None,
            associated_classifier: None,
            // The outer-class storage of a companion `const` or `@JvmField` property is accessed as
            // the companion's member, which declares it.
            associated_access_owner: companion_storage,
            companion_associated: false,
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            ty: field.ty,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: setter.map(Box::new),
            setter_visibility: field.visibility,
            setter_parameter_name: None,
            is_const: field.constant.is_some() && field.is_final,
            implicit_integer_coercion: false,
            compile_time_constant: field.constant,
            metadata_constant_read: false,
            deprecated_hidden: field.deprecated_hidden,
            accessor_availability: Default::default(),
            is_final: field.is_final,
            visibility: field.visibility,
            owner: field.owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: crate::libraries::PropertyProducer::Field,
            read_stability: crate::libraries::PropertyReadStability::Unstable,
        };
        self.register_external_property(
            &mut property,
            Some(SemanticCallableOwner::Classifier(field.owner)),
        );
        Some(property)
    }

    /// The field read, and for a non-final field the field write, that realize a static field as a
    /// property's accessors.
    fn static_field_accessors(
        &self,
        field: &JvmStaticField,
    ) -> (LibraryCallable, Option<LibraryCallable>) {
        let descriptor = field.descriptor.clone();
        let getter_source_name = field.name.clone();
        let mut getter = LibraryCallable::library(
            field.owner,
            getter_source_name.clone(),
            Vec::new(),
            field.ty,
            field.ty.platform_lower_bound(),
            descriptor.clone(),
        );
        getter.declaration_owner = Some(SemanticCallableOwner::Classifier(field.owner));
        getter.physical_name = (field.name != getter_source_name).then(|| field.name.clone());
        getter.external_identity = field.external_identity;
        let setter = (!field.is_final).then(|| {
            let setter_source_name = field.name.clone();
            let setter_physical_name =
                (field.name != setter_source_name).then(|| field.name.clone());
            let mut setter = LibraryCallable::library(
                field.owner,
                setter_source_name,
                vec![field.ty.platform_lower_bound()],
                Ty::Unit,
                Ty::Unit,
                descriptor,
            );
            setter.declaration_owner = Some(SemanticCallableOwner::Classifier(field.owner));
            setter.physical_name = setter_physical_name;
            setter.params = vec![field.ty];
            setter.external_identity = Some(self.cp.intern_external_callable(
                &setter,
                crate::libraries::ExternalCallableKind::StaticFieldWrite,
                Some(SemanticCallableOwner::Classifier(field.owner)),
            ));
            setter
        });
        (getter, setter)
    }
}

/// A metadata property's declared Kotlin type, using the physical field/accessor type only when
/// metadata has no return classifier. The optional fallback lets metadata-only consumers reject an
/// absent semantic type instead of silently publishing the JVM representation.
pub(super) fn declared_property_ty(
    declaration: &super::metadata::MetaProp,
    physical: Option<Ty>,
) -> Option<Ty> {
    if let Some(signature) = &declaration.generic_sig {
        return Some(signature.ret);
    }
    let ty = declaration
        .ret_class
        .map(kotlin_type_name_to_ty)
        .or(physical)?;
    Some(if declaration.ret_nullable {
        Ty::nullable(ty)
    } else {
        ty
    })
}

/// A static accessor that realizes a metadata property: the class holding it, and whether it is
/// public.
pub(super) struct StaticAccessor {
    pub(super) owner: TypeName,
    pub(super) public: bool,
}

impl JvmLibraries {
    /// Normalize a receiver-less or extension metadata property that `owner` publishes through static
    /// accessors (a package facade's top-level property, or a class's `companion { … }` block
    /// property) into a [`PropertyInfo`]. `accessor` finds the static method realizing a JVM
    /// signature; `package` names the package of a top-level property, which may have a compiler
    /// realization. Context parameters come first in every accessor, then the extension receiver.
    pub(super) fn static_metadata_property(
        &self,
        mp: &super::metadata::MetaProp,
        owner: TypeName,
        package: Option<TypeName>,
        accessor: impl Fn(&str, &str) -> Option<StaticAccessor>,
    ) -> Option<PropertyInfo> {
        // Accessors carry context parameters first, then the extension receiver when one
        // exists. These are declaration roles from metadata; the descriptor only verifies
        // that the selected physical accessor realizes the same arity.
        let context_count = mp.context_params.len();
        let receiver_params = usize::from(mp.is_extension);
        let property_gsig = mp.generic_sig.clone();
        let name = mp.name.as_str();
        let context_parameter_identities = mp.context_parameter_identities();
        let Some(getter_sig) = mp.getter.clone() else {
            crate::trace_compiler!(
                "metadata_properties",
                "property {}.{name} rejected: metadata has no getter realization",
                owner.render(),
            );
            return None;
        };
        let Some(getter_method) = accessor(&getter_sig.name, &getter_sig.desc) else {
            crate::trace_compiler!(
                "metadata_properties",
                "property {}.{name} rejected: getter {}{} is absent from {}",
                owner.render(),
                getter_sig.name,
                getter_sig.desc,
                owner.render()
            );
            return None;
        };
        let Some((mut gparams, gret)) = parse_method_desc(&getter_sig.desc) else {
            crate::trace_compiler!(
                "metadata_properties",
                "property {}.{name} rejected: malformed getter descriptor {}",
                owner.render(),
                getter_sig.desc
            );
            return None;
        };
        let physical_count = gparams.len();
        if !super::parameter_plans::declared_prefix(&mut gparams, context_count + receiver_params) {
            crate::trace_compiler!(
                "metadata_properties",
                "property {}.{name} rejected: getter parameter count {physical_count} < metadata context/receiver count {}",
                owner.render(),
                context_count + receiver_params,
            );
            return None;
        }
        let generic_receiver = property_gsig.as_ref().and_then(|gsig| gsig.receiver);
        let receiver = mp.is_extension.then(|| {
            generic_receiver.unwrap_or_else(|| {
                mp.receiver_class
                    .map_or(Ty::obj("kotlin/Any"), Ty::obj_name)
            })
        });
        let semantic_context = property_gsig
            .as_ref()
            .map(|signature| signature.params.clone())
            .unwrap_or_else(|| gparams[..context_count].to_vec());
        let property_ty = declared_property_ty(mp, Some(gret))?;
        let property_kind = if mp.is_extension {
            PropKind::Extension
        } else {
            PropKind::TopLevel
        };
        let property_intrinsic = match package {
            Some(package) => crate::libraries::builtin_top_level_realization::property_realization(
                crate::libraries::builtin_declaration::BuiltinPropertyDeclaration {
                    package,
                    name,
                    kind: property_kind,
                    receiver,
                    ty: property_ty,
                    context_count,
                    type_parameter_count: property_gsig
                        .as_ref()
                        .map_or(0, |signature| signature.formals.len()),
                    mutable: mp.setter.is_some(),
                },
            ),
            None => None,
        };
        // A public Kotlin property whose JVM accessor is private is an inline body, not a
        // callable. The property stays visible and the getter is `MustInline`, so a read splices
        // that body. A non-public declaration with no compiler realization stays hidden. An exact
        // compiler intrinsic may also have no callable public accessor (`coroutineContext`'s
        // private getter throws); the provider still publishes the semantic declaration and the
        // checker uses the realization.
        let getter_inline = super::inline_capability::property_getter_inline(
            mp.getter_inline,
            getter_method.public,
        );
        if !getter_method.public && property_intrinsic.is_none() && !mp.visibility.is_public() {
            return None;
        }
        let getter_source_name = crate::names::property_getter_name(name);
        let mut getter = LibraryCallable::library(
            getter_method.owner,
            getter_source_name.clone(),
            gparams,
            property_ty,
            gret,
            getter_sig.desc,
        );
        getter.physical_name =
            (getter_sig.name != getter_source_name).then(|| getter_sig.name.clone());
        getter.params = semantic_context.iter().copied().chain(receiver).collect();
        getter.declared_params = Some(getter.params.clone().into_boxed_slice());
        getter.source_receiver = receiver;
        getter.context_count = context_count;
        getter.inline = getter_inline;
        getter.result_alias = mp.ret_alias;
        getter.generic_sig = property_gsig.clone().map(Box::new);
        getter.compiler_intrinsic = property_intrinsic;
        let setter = mp.setter.clone().and_then(|setter_sig| {
            let (sparams, sret) = parse_method_desc(&setter_sig.desc)?;
            if sparams.len() != context_count + receiver_params + 1 || sret != Ty::Unit {
                return None;
            }
            let setter_method = accessor(&setter_sig.name, &setter_sig.desc)?;
            if !setter_method.public {
                return None;
            }
            let setter_source_name = crate::names::property_setter_name(name);
            let mut setter = LibraryCallable::library(
                setter_method.owner,
                setter_source_name.clone(),
                sparams,
                Ty::Unit,
                sret,
                setter_sig.desc,
            );
            setter.physical_name =
                (setter_sig.name != setter_source_name).then(|| setter_sig.name.clone());
            setter.params = semantic_context
                .iter()
                .copied()
                .chain(receiver)
                .chain(std::iter::once(property_ty))
                .collect();
            setter.declared_params = Some(setter.params.clone().into_boxed_slice());
            setter.source_receiver = receiver;
            setter.context_count = context_count;
            setter.generic_sig = property_gsig
                .as_ref()
                .map(|gsig| Box::new(gsig.for_property_setter(property_ty)));
            Some(setter)
        });
        let read_stability = self.module_read_stability(mp, owner, &getter);
        let (formals, formal_bounds) = property_gsig
            .as_ref()
            .map(GenericSig::cloned_type_parameters)
            .unwrap_or_default();
        let mut property = PropertyInfo {
            stores_backing_field: false,
            return_value_status: Some(mp.return_value_status),
            name: name.to_string(),
            kind: property_kind,
            receiver,
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals,
            formal_bounds,
            ty: property_ty,
            context_count,
            context_param_names: mp
                .context_params
                .iter()
                .map(|parameter| parameter.name.clone())
                .collect(),
            context_parameter_identities,
            getter: mp.with_intrinsic_getter_annotation(getter),
            setter: setter.map(Box::new),
            setter_visibility: mp.visibility,
            setter_parameter_name: mp.setter_parameter_name.clone(),
            is_const: mp.is_const,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: self.property_hidden_at_api(mp),
            accessor_availability: Default::default(),
            is_final: mp.is_final,
            visibility: mp.visibility,
            owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: crate::libraries::PropertyProducer::KotlinAccessor,
            read_stability,
        };
        self.publish_kotlin_property_deprecation(Some(&mut property), mp);
        Some(property)
    }

    /// A compiled property's read stability as this compilation may rely on it. kotlinc treats a
    /// property of another module as unstable for smart casts; a friend module (a test compilation's
    /// main) shares the declaring module's stability.
    pub(super) fn module_read_stability(
        &self,
        mp: &super::metadata::MetaProp,
        owner: TypeName,
        getter: &LibraryCallable,
    ) -> crate::libraries::PropertyReadStability {
        let inside = mp.read_stability;
        let outside = inside.across_modules(mp.is_value_class_component);
        if self.cp.has_source_friend_scopes() {
            self.scoped_property_stability.borrow_mut().insert(
                (owner, getter.name.clone(), getter.descriptor.clone()),
                PropertyStabilityByModule {
                    within_module: inside,
                    across_modules: outside,
                },
            );
        }
        if self.cp.grants_internal_access(owner) {
            inside
        } else {
            outside
        }
    }
}

pub(super) fn kotlin_property_setter(
    cp: &Classpath,
    owner: TypeName,
    owner_is_interface: bool,
    mp: &metadata::MetaProp,
    setter: &metadata::MetaJvmMethodSig,
    (physical_params, semantic_params): (Vec<Ty>, Vec<Ty>),
    ty: Ty,
) -> LibraryCallable {
    let source_name = crate::names::property_setter_name(&mp.name);
    let mut callable = LibraryCallable::library(
        owner,
        source_name.clone(),
        physical_params,
        Ty::Unit,
        Ty::Unit,
        setter.desc.clone(),
    );
    callable.physical_name = (setter.name != source_name).then(|| setter.name.clone());
    callable.params = semantic_params;
    callable.declared_params = Some(callable.params.clone().into_boxed_slice());
    callable.context_count = mp.context_params.len();
    callable.owner_is_interface = owner_is_interface;
    callable.is_abstract = mp.is_abstract;
    attach_interface_holder(cp, owner, &mut callable);
    callable.generic_sig = mp
        .generic_sig
        .as_ref()
        .map(|sig| Box::new(sig.for_property_setter(ty)));
    callable
}

pub(super) fn kotlin_property_semantic_role(
    owner: TypeName,
    name: &str,
    params: &[Ty],
    ret: Ty,
) -> Option<crate::types::SemanticCallRole> {
    crate::libraries::builtin_declaration::semantic_call_role(
        crate::libraries::builtin_declaration::BuiltinMemberDeclaration {
            owner,
            name,
            params,
            ret,
            is_property: true,
            is_operator: false,
            is_infix: false,
            annotations: &[],
        },
    )
}
