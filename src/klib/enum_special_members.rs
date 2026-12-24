//! The members the compiler gives every enum class: `values()`, `valueOf(value)` and the
//! `entries` property. Kotlin's IR serializer writes each with a synthetic body the backend
//! realizes, so a dependent module that calls one finds its declaration among the class's.

use super::inline_ir::FileWriter;
use super::ir_tables::{lattice, symbol, FUNCTION_SYMBOL, PROPERTY_SYMBOL, VALUE_PARAMETER_SYMBOL};
use crate::metadata::id_signature::EnumClassMemberSignatures;
use crate::metadata::protobuf::Pb;
use crate::types::{Ty, Visibility};

/// What the backend generates for one enum member, as `IrSyntheticBody` numbers it.
#[derive(Clone, Copy)]
enum SyntheticBody {
    Values = 1,
    ValueOf = 2,
    Entries = 3,
}

const ORIGIN: &str = "ENUM_CLASS_SPECIAL_MEMBER";
/// The `IrSyntheticBody` statement of an `IrBody`.
const SYNTHETIC_BODY_STATEMENT: u32 = 7;

/// The implicit members of the enum `enum_ty`, as the class's declarations.
pub(super) struct PreparedEnumMembers {
    enum_ty: Ty,
    signatures: EnumClassMemberSignatures,
}

impl PreparedEnumMembers {
    pub(super) fn new(enum_ty: Ty, signatures: &EnumClassMemberSignatures) -> Self {
        Self {
            enum_ty,
            signatures: signatures.clone(),
        }
    }

    /// The `IrDeclaration`s of `values`, `valueOf` and, when the enum has them, `entries`.
    pub(super) fn declarations(&self, writer: &mut FileWriter) -> Vec<Vec<u8>> {
        let mut declarations = vec![
            self.function(
                writer,
                "values",
                &self.signatures.values,
                None,
                Ty::array(self.enum_ty),
                SyntheticBody::Values,
            ),
            self.function(
                writer,
                "valueOf",
                &self.signatures.value_of,
                Some(("value", Ty::String)),
                self.enum_ty,
                SyntheticBody::ValueOf,
            ),
        ];
        if let (Some(property), Some(getter)) =
            (&self.signatures.entries, &self.signatures.entries_getter)
        {
            declarations.push(self.entries(writer, property, getter));
        }
        declarations
    }

    fn function(
        &self,
        writer: &mut FileWriter,
        name: &str,
        signature: &crate::metadata::id_signature::KlibPublicIdSignature,
        parameter: Option<(&str, Ty)>,
        result: Ty,
        body: SyntheticBody,
    ) -> Vec<u8> {
        let declaration_symbol = symbol(writer.tables.public_signature(signature), FUNCTION_SYMBOL);
        let function = function_message(writer, declaration_symbol, name, parameter, result, body);
        let mut wrapper = Pb::new();
        wrapper.field_message(1, &function);
        let mut declaration = Pb::new();
        declaration.field_message(6, &wrapper);
        declaration.canonical().into_bytes()
    }

    /// `entries` as an `IrProperty` with no backing field, whose getter is the synthetic body.
    fn entries(
        &self,
        writer: &mut FileWriter,
        property: &crate::metadata::id_signature::KlibPublicIdSignature,
        getter: &crate::metadata::id_signature::KlibAccessorIdSignature,
    ) -> Vec<u8> {
        let result = Ty::obj_args("kotlin/enums/EnumEntries", &[self.enum_ty]);
        let property_signature = writer.tables.public_signature(property);
        let getter_symbol = symbol(writer.tables.accessor_signature(getter), FUNCTION_SYMBOL);
        let getter = function_message(
            writer,
            getter_symbol,
            "<get-entries>",
            None,
            result,
            SyntheticBody::Entries,
        );
        let mut getter_wrapper = Pb::new();
        getter_wrapper.field_message(1, &getter);
        let mut base = Pb::new();
        base.field_varint(1, symbol(property_signature, PROPERTY_SYMBOL));
        base.field_varint(2, u64::from(writer.tables.string(ORIGIN)));
        // Public, final, with a getter and no setter (`hasGetter` is bit 9).
        base.field_varint(4, public() | (1 << 9));
        let name = writer.tables.string("entries");
        let mut encoded = Pb::new();
        encoded.field_message(1, &base);
        encoded.field_varint(2, u64::from(name));
        encoded.field_message(4, &getter_wrapper);
        let mut declaration = Pb::new();
        declaration.field_message(7, &encoded);
        declaration.canonical().into_bytes()
    }
}

fn public() -> u64 {
    crate::metadata::declaration_flags::declaration_visibility_bits(Visibility::Public) << 1
}

/// An `IrFunction` of an enum's implicit member: public and final, with no receiver and at most
/// the one `value` parameter, whose body is the synthetic `body`.
fn function_message(
    writer: &mut FileWriter,
    declaration_symbol: u64,
    name: &str,
    parameter: Option<(&str, Ty)>,
    result: Ty,
    body: SyntheticBody,
) -> Pb {
    let tables = &mut writer.tables;
    let mut base = Pb::new();
    base.field_varint(1, declaration_symbol);
    base.field_varint(2, u64::from(tables.string(ORIGIN)));
    base.field_varint(4, public());
    let name = tables.string(name);
    let result = tables.ty(result, &[]);
    let mut function = Pb::new();
    function.field_message(1, &base);
    function.field_varint(2, lattice(name, result));
    if let Some((name, ty)) = parameter {
        let parameter_symbol = symbol(tables.local_signature(), VALUE_PARAMETER_SYMBOL);
        let mut parameter_base = Pb::new();
        parameter_base.field_varint(1, parameter_symbol);
        parameter_base.field_varint(2, u64::from(tables.string("DEFINED")));
        parameter_base.field_varint(4, 0);
        let ty = tables.ty(ty, &[]);
        let name = tables.string(name);
        let mut encoded = Pb::new();
        encoded.field_message(1, &parameter_base);
        encoded.field_varint(2, lattice(name, ty));
        function.repeated_message(6, &encoded);
    }
    let mut synthetic = Pb::new();
    synthetic.field_varint(1, body as u64);
    let mut statement = Pb::new();
    statement.field_message(SYNTHETIC_BODY_STATEMENT, &synthetic);
    function.field_varint(
        7,
        u64::from(tables.body(statement.canonical().into_bytes())),
    );
    function
}
