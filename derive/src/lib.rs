//! `#[derive(ConfigMapping)]`: counterpart of SmallRye Config's `@ConfigMapping` interfaces.
//!
//! Type attributes: `#[config_mapping(prefix = "a.b", naming = "kebab" | "snake" | "verbatim")]`.
//! Field attributes: `#[config(name = "x")]` (`@WithName`), `#[config(default = "v")]`
//! (`@WithDefault`), `#[config(parent_name)]` (`@WithParentName`) and `#[config(group)]` to mark a
//! field whose type (or the inner type of `Option`/`Vec`/map) is another group with this derive.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Ts;
use quote::quote;
use syn::spanned::Spanned;
use syn::{
    parse_macro_input, Data, DeriveInput, Error, Expr, Fields, GenericArgument, Lit, PathArguments,
    Type,
};

#[derive(Clone, Copy, PartialEq)]
enum Naming {
    Kebab,
    Snake,
    Verbatim,
}

enum Kind {
    Leaf,
    OptLeaf,
    LeafList,
    OptLeafList,
    LeafMap,
    LeafMapList,
    Group,
    OptGroup,
    GroupList,
    GroupMap,
}

struct Field {
    ident: syn::Ident,
    ty: Type,
    name: String,
    default: Option<String>,
    kind: Kind,
    /// Inner types: leaf/group (`inner`) and map key (`key`).
    inner: Type,
    key: Option<Type>,
    is_hash_map: bool,
}

fn generic_args(seg: &syn::PathSegment) -> Vec<Type> {
    match &seg.arguments {
        PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .filter_map(|g| match g {
                GenericArgument::Type(t) => Some(t.clone()),
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}

/// `Some((name, arguments))` if the type is a path whose last segment has arguments.
fn wrapper(ty: &Type) -> Option<(String, Vec<Type>)> {
    if let Type::Path(p) = ty {
        let seg = p.path.segments.last()?;
        let args = generic_args(seg);
        if !args.is_empty() {
            return Some((seg.ident.to_string(), args));
        }
    }
    None
}

fn classify(f: &syn::Field, group: bool) -> Result<(Kind, Type, Option<Type>, bool), Error> {
    let err = |msg: &str| Err(Error::new(f.ty.span(), msg));
    let mut ty = f.ty.clone();
    let mut optional = false;
    if let Some((n, mut a)) = wrapper(&ty) {
        if n == "Option" {
            optional = true;
            ty = a.remove(0);
        }
    }
    match wrapper(&ty) {
        Some((n, mut a)) if n == "Vec" => {
            let inner = a.remove(0);
            if wrapper(&inner).is_some_and(|(w, _)| matches!(w.as_str(), "Vec" | "Option")) {
                return err("nested Vec or Option inside Vec is not supported");
            }
            match (group, optional) {
                (false, false) => Ok((Kind::LeafList, inner, None, false)),
                (false, true) => Ok((Kind::OptLeafList, inner, None, false)),
                (true, false) => Ok((Kind::GroupList, inner, None, false)),
                (true, true) => err("Option<Vec<group>> is not supported yet"),
            }
        }
        Some((n, a)) if (n == "BTreeMap" || n == "HashMap") && a.len() == 2 => {
            if optional {
                return err("Option<Map> is not supported (SmallRye does not support it either)");
            }
            let hash = n == "HashMap";
            let key = a[0].clone();
            let value = a[1].clone();
            if let Some((w, mut va)) = wrapper(&value) {
                if w == "Vec" {
                    if group {
                        return err("Map<K, Vec<group>> is not supported yet");
                    }
                    return Ok((Kind::LeafMapList, va.remove(0), Some(key), hash));
                }
                if w == "Option" {
                    return err("Option inside a Map is not supported");
                }
            }
            if group {
                Ok((Kind::GroupMap, value, Some(key), hash))
            } else {
                Ok((Kind::LeafMap, value, Some(key), hash))
            }
        }
        _ => match (group, optional) {
            (false, false) => Ok((Kind::Leaf, ty, None, false)),
            (false, true) => Ok((Kind::OptLeaf, ty, None, false)),
            (true, false) => Ok((Kind::Group, ty, None, false)),
            (true, true) => Ok((Kind::OptGroup, ty, None, false)),
        },
    }
}

fn skewer(name: &str, naming: Naming) -> String {
    let name = name.strip_prefix("r#").unwrap_or(name);
    match naming {
        Naming::Kebab => name.replace('_', "-"),
        Naming::Snake | Naming::Verbatim => name.to_string(),
    }
}

fn lit_str(e: &Expr) -> Result<String, Error> {
    if let Expr::Lit(l) = e {
        if let Lit::Str(s) = &l.lit {
            return Ok(s.value());
        }
    }
    Err(Error::new(e.span(), "expected a string literal"))
}

fn parse_container(input: &DeriveInput) -> Result<(String, Naming), Error> {
    let mut prefix = String::new();
    let mut naming = Naming::Kebab;
    for attr in &input.attrs {
        if !attr.path().is_ident("config_mapping") {
            continue;
        }
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("prefix") {
                prefix = lit_str(&m.value()?.parse::<Expr>()?)?;
            } else if m.path.is_ident("naming") {
                let v = lit_str(&m.value()?.parse::<Expr>()?)?;
                naming = match v.as_str() {
                    "kebab" => Naming::Kebab,
                    "snake" => Naming::Snake,
                    "verbatim" => Naming::Verbatim,
                    _ => return Err(m.error("naming must be kebab, snake or verbatim")),
                };
            } else {
                return Err(m.error("unknown attribute (prefix, naming)"));
            }
            Ok(())
        })?;
    }
    Ok((prefix, naming))
}

fn parse_fields(input: &DeriveInput, naming: Naming) -> Result<Vec<Field>, Error> {
    let Data::Struct(data) = &input.data else {
        return Err(Error::new(
            input.span(),
            "ConfigMapping can only be derived for structs",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(Error::new(input.span(), "named fields are required"));
    };
    let mut out = Vec::new();
    for f in &named.named {
        let ident = f.ident.clone().unwrap();
        let mut name: Option<String> = None;
        let mut default = None;
        let mut group = false;
        let mut parent = false;
        for attr in &f.attrs {
            if !attr.path().is_ident("config") {
                continue;
            }
            attr.parse_nested_meta(|m| {
                if m.path.is_ident("name") {
                    name = Some(lit_str(&m.value()?.parse::<Expr>()?)?);
                } else if m.path.is_ident("default") {
                    default = Some(lit_str(&m.value()?.parse::<Expr>()?)?);
                } else if m.path.is_ident("group") {
                    group = true;
                } else if m.path.is_ident("parent_name") {
                    parent = true;
                } else {
                    return Err(m.error("unknown attribute (name, default, group, parent_name)"));
                }
                Ok(())
            })?;
        }
        if parent && name.is_some() {
            return Err(Error::new(
                f.span(),
                "parent_name and name cannot be used together (like @WithParentName and @WithName)",
            ));
        }
        let (kind, inner, key, is_hash_map) = classify(f, group)?;
        if default.is_some()
            && !matches!(
                kind,
                Kind::Leaf | Kind::OptLeaf | Kind::LeafList | Kind::OptLeafList
            )
        {
            return Err(Error::new(
                f.span(),
                "default is only allowed on leaves and lists of leaves (maps with a default value are not supported yet)",
            ));
        }
        let name = if parent {
            String::new()
        } else {
            name.unwrap_or_else(|| skewer(&ident.to_string(), naming))
        };
        out.push(Field {
            ident,
            ty: f.ty.clone(),
            name,
            default,
            kind,
            inner,
            key,
            is_hash_map,
        });
    }
    Ok(out)
}

#[proc_macro_derive(ConfigMapping, attributes(config_mapping, config))]
pub fn derive_config_mapping(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand(&input) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn expand(input: &DeriveInput) -> Result<Ts, Error> {
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.generics.span(),
            "generics are not supported",
        ));
    }
    let (prefix, naming) = parse_container(input)?;
    let fields = parse_fields(input, naming)?;
    let ident = &input.ident;
    let rt = quote!(::configbridge);

    let mut loads = Vec::new();
    let mut ctor = Vec::new();
    let mut mapped = Vec::new();
    let mut defaults = Vec::new();

    for f in &fields {
        let fi = &f.ident;
        let var = syn::Ident::new(
            &format!("__f_{}", fi.to_string().trim_start_matches("r#")),
            fi.span(),
        );
        let name = &f.name;
        let inner = &f.inner;
        let key = f.key.as_ref();
        let path = quote!(&#rt::join(path, #name));
        let def = match &f.default {
            Some(d) => quote!(::core::option::Option::Some(#d)),
            None => quote!(::core::option::Option::None),
        };
        let load = match f.kind {
            Kind::Leaf => quote!(ctx.leaf::<#inner>(#path, #def)),
            Kind::OptLeaf => quote!(ctx.opt_leaf::<#inner>(#path, #def)),
            Kind::LeafList => quote!(ctx.leaf_list::<#inner>(#path, #def)),
            Kind::OptLeafList => quote!(ctx.opt_leaf_list::<#inner>(#path, #def)),
            Kind::LeafMap => {
                let k = key.unwrap();
                if f.is_hash_map {
                    quote!(ctx.leaf_map::<#k, #inner>(#path).map(|m| m.into_iter().collect()))
                } else {
                    quote!(ctx.leaf_map::<#k, #inner>(#path))
                }
            }
            Kind::LeafMapList => {
                let k = key.unwrap();
                if f.is_hash_map {
                    quote!(ctx.leaf_map_list::<#k, #inner>(#path).map(|m| m.into_iter().collect()))
                } else {
                    quote!(ctx.leaf_map_list::<#k, #inner>(#path))
                }
            }
            Kind::Group => quote!(ctx.group::<#inner>(#path)),
            Kind::OptGroup => quote!(ctx.opt_group::<#inner>(#path)),
            Kind::GroupList => quote!(ctx.group_list::<#inner>(#path)),
            Kind::GroupMap => {
                let k = key.unwrap();
                if f.is_hash_map {
                    quote!(ctx.group_map::<#k, #inner>(#path).map(|m| m.into_iter().collect()))
                } else {
                    quote!(ctx.group_map::<#k, #inner>(#path))
                }
            }
        };
        loads.push(quote!(let #var = #load;));
        ctor.push(quote!(#fi: #var?));

        let full = quote!(&#rt::join(prefix, #name));
        match f.kind {
            Kind::Leaf | Kind::OptLeaf => mapped.push(quote!(out.push(#rt::join(prefix, #name));)),
            Kind::LeafList | Kind::OptLeafList => mapped.push(quote!({
                let n = #rt::join(prefix, #name);
                out.push(::std::format!("{n}[*]"));
                out.push(n);
            })),
            Kind::LeafMap => mapped.push(quote!(out.push(#rt::map_path(#full));)),
            Kind::LeafMapList => mapped.push(quote!({
                let n = #rt::map_path(#full);
                out.push(::std::format!("{n}[*]"));
                out.push(n);
            })),
            Kind::Group | Kind::OptGroup => {
                mapped.push(quote!(<#inner as #rt::ConfigGroup>::mapped_properties(#full, out);))
            }
            Kind::GroupList => mapped.push(quote!(
                <#inner as #rt::ConfigGroup>::mapped_properties(&::std::format!("{}[*]", #full), out);
            )),
            Kind::GroupMap => mapped.push(quote!(
                <#inner as #rt::ConfigGroup>::mapped_properties(&#rt::map_path(#full), out);
            )),
        }
        match f.kind {
            Kind::Leaf | Kind::OptLeaf | Kind::LeafList | Kind::OptLeafList => {
                if let Some(d) = &f.default {
                    defaults.push(quote!(out.push((#rt::join(prefix, #name), ::std::string::String::from(#d)));));
                }
            }
            Kind::Group | Kind::OptGroup => {
                defaults.push(quote!(<#inner as #rt::ConfigGroup>::default_values(#full, out);))
            }
            _ => {}
        }
        let _ = &f.ty;
    }

    Ok(quote! {
        impl #rt::ConfigGroup for #ident {
            fn load(ctx: &mut #rt::MappingContext<'_>, path: &str) -> ::core::option::Option<Self> {
                #(#loads)*
                ::core::option::Option::Some(Self { #(#ctor),* })
            }
            fn mapped_properties(prefix: &str, out: &mut ::std::vec::Vec<::std::string::String>) {
                let _ = &prefix;
                #(#mapped)*
            }
            fn default_values(
                prefix: &str,
                out: &mut ::std::vec::Vec<(::std::string::String, ::std::string::String)>,
            ) {
                let _ = &prefix;
                #(#defaults)*
            }
        }
        impl #rt::ConfigMapping for #ident {
            const PREFIX: &'static str = #prefix;
        }
    })
}
