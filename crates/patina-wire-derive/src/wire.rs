//! `#[derive(Wire)]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, GenericParam, parse_quote};

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let mut generics = input.generics.clone();
    for p in &mut generics.params {
        if let GenericParam::Type(t) = p {
            t.bounds.push(parse_quote!(::patina_wire::Wire));
        }
    }
    let (impl_g, ty_g, where_g) = generics.split_for_impl();
    let body = match &input.data {
        Data::Struct(s) => structure(&s.fields),
        Data::Enum(e) => enumeration(e)?,
        Data::Union(u) => {
            return Err(syn::Error::new(
                u.union_token.span,
                "a union has no Patina encoding",
            ));
        }
    };
    Ok(quote! {
        impl #impl_g ::patina_wire::Wire for #name #ty_g #where_g {
            #body
        }
    })
}

/// A struct's fields in order.
fn structure(fields: &Fields) -> TokenStream {
    let (pattern, writes, reads) = fields_code(fields);
    quote! {
        fn encode(&self, w: &mut ::patina_wire::Writer) {
            let Self #pattern = self;
            #(#writes)*
        }
        fn decode(
            r: &mut ::patina_wire::Reader<'_>,
        ) -> ::core::result::Result<Self, ::patina_wire::Error> {
            ::core::result::Result::Ok(Self #reads)
        }
    }
}

/// An enum: its case's position, then that case's fields.
fn enumeration(e: &syn::DataEnum) -> syn::Result<TokenStream> {
    let mut encode_arms = Vec::new();
    let mut decode_arms = Vec::new();
    let mut some_arms = Vec::new();
    for (i, v) in e.variants.iter().enumerate() {
        let case = u32::try_from(i)
            .map_err(|_| syn::Error::new_spanned(v, "more cases than a u32 counts"))?;
        let ident = &v.ident;
        let (pattern, writes, reads) = fields_code(&v.fields);
        encode_arms.push(quote! {
            Self::#ident #pattern => {
                w.case(#case);
                #(#writes)*
            }
        });
        decode_arms.push(quote! { #case => Self::#ident #reads, });
        some_arms.push(quote! { #case => ::core::option::Option::Some(Self::#ident #reads), });
    }
    let unknown = quote! {
        other => return ::core::result::Result::Err(::patina_wire::Error::UnknownCase(other)),
    };
    if e.variants.is_empty() {
        return Ok(quote! {
            fn encode(&self, _: &mut ::patina_wire::Writer) {
                match *self {}
            }
            fn decode(
                r: &mut ::patina_wire::Reader<'_>,
            ) -> ::core::result::Result<Self, ::patina_wire::Error> {
                ::core::result::Result::Err(::patina_wire::Error::UnknownCase(r.case()?))
            }
        });
    }
    // An enum without values has a niche: none is a case no enum has, and some is
    // the case alone, with no tag byte (patina-wire 1, "T?").
    let plain = e.variants.iter().all(|v| v.fields.is_empty());
    let niche = if plain {
        quote! {
            fn encode_option(value: ::core::option::Option<&Self>, w: &mut ::patina_wire::Writer) {
                match value {
                    ::core::option::Option::Some(v) => ::patina_wire::Wire::encode(v, w),
                    ::core::option::Option::None => w.case(::patina_wire::NONE_CASE),
                }
            }
            fn decode_option(
                r: &mut ::patina_wire::Reader<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::patina_wire::Error> {
                ::core::result::Result::Ok(match r.case()? {
                    ::patina_wire::NONE_CASE => ::core::option::Option::None,
                    #(#some_arms)*
                    #unknown
                })
            }
        }
    } else {
        quote! {}
    };
    Ok(quote! {
        fn encode(&self, w: &mut ::patina_wire::Writer) {
            match self { #(#encode_arms)* }
        }
        fn decode(
            r: &mut ::patina_wire::Reader<'_>,
        ) -> ::core::result::Result<Self, ::patina_wire::Error> {
            ::core::result::Result::Ok(match r.case()? {
                #(#decode_arms)*
                #unknown
            })
        }
        #niche
    })
}

/// For a struct's or a variant's fields: the pattern that binds them (`{ a, b }`,
/// `(f0, f1)`, nothing), a write of each in order, and the constructor that reads
/// each in order.
fn fields_code(fields: &Fields) -> (TokenStream, Vec<TokenStream>, TokenStream) {
    let read = quote! { ::patina_wire::Wire::decode(r)? };
    match fields {
        Fields::Named(named) => {
            // Each field bound to a name of the derive's own, so a field called `w`
            // or `r` can't hide the writer or the reader.
            let fields: Vec<_> = named.named.iter().filter_map(|f| f.ident.clone()).collect();
            let names: Vec<_> = (0..fields.len()).map(|i| format_ident!("f{i}")).collect();
            let writes = names
                .iter()
                .map(|n| quote! { ::patina_wire::Wire::encode(#n, w); })
                .collect();
            let reads = fields.iter().map(|f| quote! { #f: #read });
            (
                quote! { { #(#fields: #names),* } },
                writes,
                quote! { { #(#reads),* } },
            )
        }
        Fields::Unnamed(unnamed) => {
            let names: Vec<_> = (0..unnamed.unnamed.len())
                .map(|i| format_ident!("f{i}"))
                .collect();
            let writes = names
                .iter()
                .map(|n| quote! { ::patina_wire::Wire::encode(#n, w); })
                .collect();
            let reads = names.iter().map(|_| read.clone());
            (
                quote! { ( #(#names),* ) },
                writes,
                quote! { ( #(#reads),* ) },
            )
        }
        Fields::Unit => (quote! {}, Vec::new(), quote! {}),
    }
}
