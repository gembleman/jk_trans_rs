use proc_macro::TokenStream;
use proc_macro2::{Literal, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Fields, GenericParam, Path, parse_macro_input, parse_quote};

#[proc_macro_derive(Wire)]
pub fn derive_wire(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input).unwrap_or_else(Error::into_compile_error).into()
}

fn expand(input: &DeriveInput) -> Result<Tokens, Error> {
    let lifetimes = input.generics.params.len();
    let typed = input.generics.params.iter().any(|param| !matches!(param, GenericParam::Lifetime(_)));
    if lifetimes > 1 || typed {
        return Err(Error::new(input.generics.span(), "Wire takes at most the lifetime 'a"));
    }
    let name = &input.ident;
    let (_, types, _) = input.generics.split_for_impl();
    let (puts, takes) = match &input.data {
        Data::Struct(data) => {
            let Shape { pattern, put, take } = shape(&parse_quote!(Self), &data.fields);
            (quote! { let #pattern = *self; #put }, take)
        }
        Data::Enum(data) => {
            let one_byte_tag = data.variants.len() <= usize::from(u8::MAX) + 1;
            let mut put_arms = Vec::new();
            let mut take_arms = Vec::new();
            for (tag, variant) in (0..=u16::MAX).zip(&data.variants) {
                let tag = Literal::u16_unsuffixed(tag);
                let put_tag = if one_byte_tag {
                    quote! { out.byte(#tag); }
                } else {
                    quote! { crate::wire::Wire::put(&(#tag as u16), out); }
                };
                let ident = &variant.ident;
                let path = parse_quote!(Self::#ident);
                let Shape { pattern, put, take } = shape(&path, &variant.fields);
                put_arms.push(quote! { #pattern => { #put_tag #put } });
                take_arms.push(quote! { #tag => #take, });
            }
            let label = name.to_string();
            let take_tag = if one_byte_tag {
                quote! { input.byte() }
            } else {
                quote! { <u16 as crate::wire::Wire>::take(input) }
            };
            (
                quote! { match *self { #(#put_arms)* } },
                quote! { match #take_tag { #(#take_arms)* _ => input.fail(#label) } },
            )
        }
        Data::Union(_) => return Err(Error::new(name.span(), "Wire does not take unions")),
    };
    Ok(quote! {
        impl<'a> crate::wire::Wire<'a> for #name #types {
            fn put(&self, out: &mut crate::wire::WireWriter<'_>) {
                #puts
            }

            fn take(input: &mut crate::wire::WireReader<'a>) -> Self {
                #takes
            }
        }
    })
}

struct Shape {
    pattern: Tokens,
    put: Tokens,
    take: Tokens,
}

fn shape(path: &Path, fields: &Fields) -> Shape {
    let members: Vec<_> = fields.members().collect();
    let binds: Vec<_> = (0..members.len()).map(|index| format_ident!("field{index}")).collect();
    Shape {
        pattern: quote! { #path { #(#members: ref #binds),* } },
        put: quote! { #(crate::wire::Wire::put(#binds, out);)* },
        take: quote! { #path { #(#members: crate::wire::Wire::take(input)),* } },
    }
}
