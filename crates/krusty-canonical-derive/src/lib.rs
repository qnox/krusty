//! `#[derive(Canonical)]` for `krusty_core::canonical::Canonical`: every field, in declaration
//! order, after the variant's index for an enum. It reads the declaration as `#[derive(Debug)]`
//! does, so a field added to a derived type is encoded without further change.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{parse_macro_input, parse_quote, Data, DeriveInput, Fields, Index, Member};

#[proc_macro_derive(Canonical)]
pub fn derive_canonical(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let mut input = parse_macro_input!(input as DeriveInput);
    for parameter in input.generics.type_params_mut() {
        parameter
            .bounds
            .push(parse_quote!(::krusty_core::canonical::Canonical));
    }
    let name = &input.ident;
    let (implementation, types, predicates) = input.generics.split_for_impl();
    let body = match &input.data {
        Data::Struct(data) => {
            let (pattern, encodes) = fields(&data.fields);
            quote! {
                let Self #pattern = self;
                #encodes
            }
        }
        Data::Enum(data) if data.variants.is_empty() => quote!(match *self {}),
        Data::Enum(data) => {
            let arms = data.variants.iter().enumerate().map(|(index, variant)| {
                let variant_name = &variant.ident;
                let index = u32::try_from(index).expect("fewer than 2^32 variants");
                let (pattern, encodes) = fields(&variant.fields);
                quote! {
                    Self::#variant_name #pattern => {
                        ::krusty_core::canonical::Canonical::encode(&#index, out);
                        #encodes
                    }
                }
            });
            quote!(match self { #(#arms)* })
        }
        Data::Union(data) => {
            return syn::Error::new(data.union_token.span, "a union has no one encoding")
                .to_compile_error()
                .into()
        }
    };
    quote! {
        impl #implementation ::krusty_core::canonical::Canonical for #name #types #predicates {
            fn encode(&self, out: &mut ::std::vec::Vec<u8>) {
                #body
            }
        }
    }
    .into()
}

/// The pattern binding every field of `fields`, and the statements encoding the bindings.
fn fields(fields: &Fields) -> (TokenStream, TokenStream) {
    let bindings = (0..fields.len())
        .map(|index| format_ident!("field_{index}"))
        .collect::<Vec<_>>();
    let members = fields
        .iter()
        .enumerate()
        .map(|(index, field)| match &field.ident {
            Some(ident) => Member::Named(ident.clone()),
            None => Member::Unnamed(Index::from(index)),
        });
    let pattern = quote!({ #(#members: #bindings),* });
    let encodes = quote!(#(::krusty_core::canonical::Canonical::encode(#bindings, out);)*);
    (pattern, encodes)
}
