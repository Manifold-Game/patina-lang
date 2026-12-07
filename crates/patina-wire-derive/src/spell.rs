//! `#[derive(Spell)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields, GenericParam, parse_quote};

use crate::names::{plain, renamed, snake};

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let spelled = renamed(&input.attrs)?.unwrap_or_else(|| plain(name));
    let mut generics = input.generics.clone();
    for p in &mut generics.params {
        if let GenericParam::Type(t) = p {
            t.bounds.push(parse_quote!(::patina_wire::Spell));
        }
    }
    let (impl_g, ty_g, where_g) = generics.split_for_impl();
    let body = match &input.data {
        Data::Struct(s) => {
            let fields = field_list(&s.fields)?;
            quote! { ::patina_wire::spell::structure(#spelled, &#fields) }
        }
        Data::Enum(e) if e.variants.iter().all(|v| v.fields.is_empty()) => {
            let cases = e
                .variants
                .iter()
                .map(|v| variant_name(v))
                .collect::<syn::Result<Vec<_>>>()?;
            quote! { ::patina_wire::spell::plain_enum(#spelled, &[#(#cases),*]) }
        }
        Data::Enum(e) => {
            let mut cases = Vec::new();
            for v in &e.variants {
                let case = variant_name(v)?;
                let fields = field_list(&v.fields)?;
                cases.push(quote! { (#case, #fields) });
            }
            quote! { ::patina_wire::spell::payload_enum(#spelled, &[#(#cases),*]) }
        }
        Data::Union(u) => {
            return Err(syn::Error::new(
                u.union_token.span,
                "a union is no Patina type",
            ));
        }
    };
    Ok(quote! {
        impl #impl_g ::patina_wire::Spell for #name #ty_g #where_g {
            fn spelling() -> ::patina_wire::__private::String {
                #body
            }
        }
    })
}

fn variant_name(v: &syn::Variant) -> syn::Result<String> {
    Ok(renamed(&v.attrs)?.unwrap_or_else(|| snake(&plain(&v.ident))))
}

/// `vec![("field", <T as Spell>::spelling()), …]`: named fields only, as Patina's
/// are.
fn field_list(fields: &Fields) -> syn::Result<TokenStream> {
    let named = match fields {
        Fields::Named(named) => named.named.iter().collect::<Vec<_>>(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(u) => {
            return Err(syn::Error::new_spanned(
                u,
                "a Patina struct's fields and an enum case's values are named: name these \
                 fields to derive `Spell`",
            ));
        }
    };
    let mut out = Vec::new();
    for f in named {
        let Some(ident) = &f.ident else { continue };
        let field = renamed(&f.attrs)?.unwrap_or_else(|| plain(ident));
        let ty = &f.ty;
        out.push(quote! { (#field, <#ty as ::patina_wire::Spell>::spelling()) });
    }
    Ok(quote! { ::patina_wire::__private::vec![#(#out),*] })
}
