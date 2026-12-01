//! Index function and method signatures, trait declarations and implementations.

use alloc::{
    boxed::Box,
    collections::{
        BTreeSet,
        btree_map::Entry, //
    },
    sync::Arc,
    vec::Vec, //
};
use quote::quote;
use syn::{
    Attribute,
    Block,
    FnArg,
    GenericParam,
    Generics,
    ImplItem,
    ItemImpl,
    ItemTrait,
    ReceiverKind,
    Result,
    ReturnType,
    Safety,
    Signature,
    TraitItem,
    Type,
    WhereClause,
    WherePredicate, //
};

use crate::{
    expand::policy::FeatureBundle,
    text::Text, //
};

use super::{
    super::{
        FromTarget,
        FunctionIndex,
        FunctionSite,
        FunctionSites,
        MethodOwner,
        Names,
        ReceiverBorrow,
        SourceFile,
        Symbol,
        TraitImplementation,
        TraitInfo,
        methods::{
            path_names,
            trait_bound_path,
            trait_key, //
        },
        source_position, //
    }, //
    RegistryBuilder,
    conditional,
};

struct MethodDeclaration<'a> {
    signature: &'a Signature,
    body: Option<&'a Block>,
    owner: Box<str>,
    owner_path: Option<Names>,
    module: &'a Names,
    file: &'a SourceFile,
    generics: &'a Generics,
    has_helper: bool,
    bundle: Option<FeatureBundle>,
    neutral_inherent_source: bool,
    authored_safe: bool,
}

fn insert_syntax_site(index: &mut FunctionIndex, key: Arc<str>, site: FunctionSite) {
    match index.entry(key) {
        Entry::Vacant(entry) => {
            entry.insert(FunctionSites::One(site));
        }
        Entry::Occupied(mut entry) => entry.get_mut().insert(site),
    }
}

pub(in crate::registry) fn insert_syntax(
    index: &mut FunctionIndex,
    spelling: &str,
    site: FunctionSite,
) -> Arc<str> {
    let key: Arc<str> = index
        .get_key_value(spelling)
        .map_or_else(|| Arc::from(spelling), |(key, _)| Arc::clone(key));
    insert_syntax_site(index, Arc::clone(&key), site);
    key
}

impl RegistryBuilder {
    pub(super) fn scan_trait(
        &mut self,
        item: &ItemTrait,
        module: &Names,
        file: &SourceFile,
    ) -> Result<()> {
        let block_dispatch: bool = self.is_dispatch(module, &item.attrs);
        let owner: Box<str> = Box::from(Text::new(&item.ident).as_str());
        let mut path: Vec<Box<str>> = module.to_vec();
        path.push(owner.clone());
        let canonical: Box<str> = trait_key(&path);

        self.module_scope(module)?
            .names
            .entry(owner.clone())
            .or_insert(Symbol::Other);

        let mut methods: BTreeSet<Box<str>> = BTreeSet::new();

        for member in &item.items {
            if let TraitItem::Fn(method) = member {
                let marked: bool = !conditional(&item.attrs)
                    && !conditional(&method.attrs)
                    && (block_dispatch || self.is_dispatch(module, &method.attrs));
                let bundle: Option<FeatureBundle> = if marked && method.default.is_some() {
                    self.dispatch_metadata(module, &method.attrs, Some(&item.attrs))
                        .0
                } else {
                    None
                };

                self.record_method(MethodDeclaration {
                    signature: &method.sig,
                    body: method.default.as_ref(),
                    owner: canonical.clone(),
                    owner_path: None,
                    module,
                    file,
                    generics: &item.generics,
                    has_helper: marked,
                    bundle,
                    neutral_inherent_source: false,
                    authored_safe: authored_call_safe(&method.sig, &method.attrs),
                });

                if marked {
                    let name: Box<str> = Box::from(Text::new(&method.sig.ident).as_str());
                    methods.insert(name);
                }
            }
        }

        let mut supertraits: Vec<Names> = item
            .supertraits
            .iter()
            .filter_map(trait_bound_path)
            .collect();

        if let Some(predicates) = &item.generics.where_clause {
            for predicate in &predicates.predicates {
                let WherePredicate::Type(predicate) = predicate else {
                    continue;
                };
                let Type::Path(owner) = &predicate.bounded_ty else {
                    continue;
                };

                if owner.qself.is_none() && owner.path.is_ident("Self") {
                    supertraits.extend(predicate.bounds.iter().filter_map(trait_bound_path));
                }
            }
        }

        self.traits.insert(
            canonical,
            TraitInfo {
                module: module.clone(),
                methods,
                supertraits,
            },
        );

        Ok(())
    }

    pub(super) fn scan_impl(&mut self, item: &ItemImpl, module: &Names, file: &SourceFile) {
        let implementation_generics: &Generics = &item.generics;
        let unconditional: bool = !conditional(&item.attrs);

        if let (Some((trait_path, _)), Type::Path(owner)) = (&item.trait_, &*item.self_ty) {
            if owner.qself.is_none() && unconditional {
                self.trait_implementations.push(TraitImplementation {
                    module: module.clone(),
                    target: path_names(&owner.path),
                    trait_path: path_names(trait_path),
                });
            }
        }

        let block_dispatch: bool = self.is_dispatch(module, &item.attrs);

        if let (Some((path, _)), Type::Path(target)) = (&item.trait_, &*item.self_ty) {
            if block_dispatch
                && target.qself.is_none()
                && item.items.iter().any(|member: &ImplItem| {
                    matches!(member, ImplItem::Fn(method) if method.sig.ident == "from")
                })
            {
                let trait_path: Names = path_names(path);
                let target: Names = path_names(&target.path);
                self.from_targets.push(FromTarget {
                    module: module.clone(),
                    trait_path,
                    target,
                });
            }
        }

        let Type::Path(owner) = &*item.self_ty else {
            return;
        };
        let Some(segment) = owner.path.segments.last() else {
            return;
        };

        let owner_path: Option<Names> = owner.qself.is_none().then(|| path_names(&owner.path));
        let owner: Box<str> = Box::from(Text::new(&segment.ident).as_str());

        for member in &item.items {
            let ImplItem::Fn(method) = member else {
                continue;
            };

            let marked: bool = unconditional
                && !conditional(&method.attrs)
                && (block_dispatch || self.is_dispatch(module, &method.attrs));
            let (bundle, neutral): (Option<FeatureBundle>, bool) = if marked {
                self.dispatch_metadata(module, &method.attrs, Some(&item.attrs))
            } else {
                (None, false)
            };
            let neutral_inherent_source: bool =
                neutral && !self.inside_template && item.trait_.is_none();

            self.record_method(MethodDeclaration {
                signature: &method.sig,
                body: Some(&method.block),
                owner: owner.clone(),
                owner_path: owner_path.clone(),
                module,
                file,
                generics: implementation_generics,
                has_helper: marked,
                bundle,
                neutral_inherent_source,
                authored_safe: authored_call_safe(&method.sig, &method.attrs),
            });
        }
    }

    pub(super) fn record_syntax(
        &mut self,
        signature: &Signature,
        body: Option<&Block>,
        module: &Names,
        file: &SourceFile,
    ) -> (Arc<str>, Arc<str>) {
        let site: FunctionSite = (Arc::clone(file), Arc::clone(module));
        self.syntax_key.clear();
        self.syntax_key.append(quote!(#signature));
        let signature_key: Arc<str> = insert_syntax(
            &mut self.data.signatures,
            self.syntax_key.as_str(),
            site.clone(),
        );

        let syntax: Arc<str> = if let Some(body) = body {
            self.syntax_key.append(quote!(#body));
            insert_syntax(&mut self.data.syntax, self.syntax_key.as_str(), site)
        } else {
            insert_syntax_site(&mut self.data.syntax, Arc::clone(&signature_key), site);
            Arc::clone(&signature_key)
        };

        (syntax, signature_key)
    }

    fn record_method(&mut self, declaration: MethodDeclaration<'_>) {
        let MethodDeclaration {
            signature,
            body,
            owner,
            owner_path,
            module,
            file,
            generics,
            has_helper,
            bundle,
            neutral_inherent_source,
            authored_safe,
        } = declaration;
        let (syntax, signature_key): (Arc<str>, Arc<str>) =
            self.record_syntax(signature, body, module, file);

        let context: Option<Box<str>> =
            if generics.params.is_empty() && generics.where_clause.is_none() {
                None
            } else {
                let predicates: &Option<WhereClause> = &generics.where_clause;
                Some(
                    quote!(fn __isa_context #generics () #predicates {})
                        .to_string()
                        .into_boxed_str(),
                )
            };

        let returns_self: bool = if let ReturnType::Type(_, ty) = &signature.output {
            let mut target: &Type = ty;

            while let Type::Reference(reference) = target {
                target = &reference.elem;
            }

            matches!(target, Type::Path(path) if path.qself.is_none() && path.path.is_ident("Self"))
        } else {
            false
        };

        let receiver_borrow: Option<ReceiverBorrow> = match signature.inputs.first() {
            Some(FnArg::Receiver(receiver)) => match &receiver.kind {
                ReceiverKind::Reference(_, _, Some(_)) => Some(ReceiverBorrow::Mutable),
                ReceiverKind::Reference(_, _, None) => Some(ReceiverBorrow::Shared),
                _ => None,
            },
            _ => None,
        };

        self.has_bundles |= bundle.is_some();
        self.method_owners.push(MethodOwner {
            file: file.clone(),
            module: module.clone(),
            first: source_position(signature.fn_token.span.start()),
            last: body.map_or_else(
                || source_position(signature.ident.span().end()),
                |body| source_position(body.brace_token.span.close().end()),
            ),
            owner,
            owner_path,
            syntax,
            signature: signature_key,
            name: Box::from(Text::new(&signature.ident).as_str()),
            parameter_count: signature
                .generics
                .params
                .iter()
                .filter(|parameter| !matches!(parameter, GenericParam::Lifetime(_)))
                .count(),
            has_helper,
            neutral_inherent_source,
            bundle: bundle.map(Box::new),
            authored_safe,
            receiver_owned: matches!(signature.inputs.first(), Some(FnArg::Receiver(receiver)) if matches!(receiver.kind, ReceiverKind::Value)),
            returns_self,
            receiver_borrow,
            generics: context,
        });
    }
}

pub(super) fn authored_call_safe(signature: &Signature, attrs: &[Attribute]) -> bool {
    !matches!(signature.safety, Safety::Unsafe(_))
        && !attrs
            .iter()
            .any(|attribute: &Attribute| attribute.path().is_ident("target_feature"))
}
