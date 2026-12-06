//! What a cached result is keyed by: wide hashes, and the two hashes of what a mod
//! declares.
//!
//! A body's check reads the whole mod's signatures, so its key holds a hash of them.
//! That hash must leave nothing out, or a save reuses a stale check and writes a
//! component that does not match the source. So every signature struct is taken apart
//! here with a **full pattern**, with no `..`: a field added to one of them stops this
//! file compiling until it is put on one of two sides.
//!
//! - **what**: everything but source positions. A change here checks every body again.
//! - **places**: the source positions. A change here matters only to a cached check
//!   that kept a position outside its own body's text (a label on a setting, say),
//!   and only such a check is keyed by it.
//!
//! There is no third side: nothing is ignored.

use std::hash::{DefaultHasher, Hash, Hasher};

use patina_sema::HostPrelude;
use patina_sema::items::{
    ComponentSig, EventDecl, FnSig, HandlerParam, HandlerSig, NeedSig, SettingSig, UpgradeSig,
    VarSig,
};
use patina_sema::prelude::{DataKindSig, EnumSig, StructSig, TraitFn, TraitSig};

/// A cache key: 128 bits, so two different inputs sharing one is not a thing that
/// happens.
pub type Key = u128;

/// Two hashers fed the same bytes, the second after a byte of its own.
#[derive(Clone)]
pub struct Wide(DefaultHasher, DefaultHasher);

impl Wide {
    pub fn new() -> Self {
        let mut second = DefaultHasher::new();
        second.write_u8(0x9e);
        Wide(DefaultHasher::new(), second)
    }

    pub fn key(&self) -> Key {
        (u128::from(self.0.finish()) << 64) | u128::from(self.1.finish())
    }
}

impl Default for Wide {
    fn default() -> Self {
        Wide::new()
    }
}

impl Hasher for Wide {
    fn write(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
        self.1.write(bytes);
    }

    fn finish(&self) -> u64 {
        self.0.finish()
    }
}

pub fn key<T: Hash + ?Sized>(t: &T) -> Key {
    let mut h = Wide::new();
    t.hash(&mut h);
    h.key()
}

/// The two sides of what a mod declares.
#[derive(Default)]
pub struct Sides {
    what: Wide,
    places: Wide,
}

impl Sides {
    fn what(&mut self, t: &impl Hash) {
        t.hash(&mut self.what);
    }

    fn place(&mut self, t: &impl Hash) {
        t.hash(&mut self.places);
    }

    /// (what, places).
    pub fn keys(&self) -> (Key, Key) {
        (self.what.key(), self.places.key())
    }
}

fn param(p: &HandlerParam, s: &mut Sides) {
    let HandlerParam {
        name,
        name_range,
        label,
        ty,
        filter,
        with,
        with_at,
        with_ranges,
        default,
        held,
    } = p;
    s.what(&(name, label, ty, filter, with, default));
    s.place(&(name_range, with_at, with_ranges));
    // The component a parameter takes (`d: Door`) [the owner's decision,
    // 2026-12-05].
    if let Some((c, at)) = held {
        s.what(c);
        s.place(at);
    }
}

fn var(v: &VarSig, s: &mut Sides) {
    let VarSig {
        name,
        name_range,
        ty,
        audience,
        init,
        was,
        public,
        held,
    } = v;
    s.what(&(name, ty, audience, init, was, public));
    s.place(name_range);
    // The component a var keeps (`var hill: Zone?`) [M1].
    if let Some((c, at)) = held {
        s.what(c);
        s.place(at);
    }
}

fn setting(x: &SettingSig, s: &mut Sides) {
    let SettingSig {
        name,
        name_range,
        ty,
        init,
        init_range,
        init_text,
        plain_number,
        tooltip,
        with,
        named,
        carries,
        range,
        public,
        placed,
        was,
    } = x;
    s.what(&(
        name,
        ty,
        init,
        init_text,
        plain_number,
        tooltip,
        public,
        placed,
        was,
    ));
    s.what(&range.as_ref().map(|r| (&r.low, &r.high, &r.step, &r.text)));
    s.what(&(
        with.iter().map(|w| &w.0).collect::<Vec<_>>(),
        named.as_ref().map(|n| &n.0),
        carries,
    ));
    s.place(&(name_range, init_range));
    s.place(&(
        with.iter().map(|w| w.1).collect::<Vec<_>>(),
        named.as_ref().map(|n| n.1),
    ));
    s.place(&range.as_ref().map(|r| r.at));
}

fn need(n: &NeedSig, s: &mut Sides) {
    let NeedSig {
        name,
        name_range,
        component,
        component_range,
    } = n;
    s.what(&(name, component));
    s.place(&(name_range, component_range));
}

fn event(e: &EventDecl, s: &mut Sides) {
    let EventDecl {
        name,
        name_range,
        public,
        params,
        synced,
    } = e;
    s.what(&(name, public, params));
    if let Some(a) = synced {
        s.what(&format!("sync {a:?}"));
    }
    s.place(name_range);
}

fn function(f: &FnSig, s: &mut Sides) {
    let FnSig {
        name,
        name_range,
        public,
        internal,
        params,
        ret,
        fails,
        mints,
        qualified,
        member_index,
        waits,
        waits_itself,
        calls,
        of_handler,
        ret_range,
        wait_at,
        acts,
        default_of,
        timer,
        getter,
        held,
        rest,
        predictable,
    } = f;
    // An `internal fn` is said only when it is one, so every other function's
    // shape is what it was.
    if *internal {
        s.what(&"internal");
    }
    s.what(&(
        name,
        public,
        ret,
        fails,
        mints,
        qualified,
        member_index,
        acts,
    ));
    s.what(&(waits, waits_itself, calls, of_handler, params.len(), rest));
    s.what(&(default_of, timer, getter, held, predictable));
    s.place(&(name_range, ret_range, wait_at));
    for p in params {
        param(p, s);
    }
}

fn handler(h: &HandlerSig, s: &mut Sides) {
    let HandlerSig {
        event,
        event_id,
        script,
        event_range,
        params,
        qualified,
        member_index,
        predicted,
        action,
        source,
        every,
        request,
        block_timer,
    } = h;
    s.what(&(event, event_id, script, qualified, member_index, every));
    s.what(request);
    s.what(block_timer);
    s.what(source);
    s.what(&(predicted.is_some(), action, params.len()));
    s.place(&(event_range, predicted));
    for p in params {
        param(p, s);
    }
}

fn upgrade(u: &UpgradeSig, s: &mut Sides) {
    let UpgradeSig {
        old,
        old_range,
        keyword_range,
        member_index,
        old_fields,
        // What the body reads: its own text, which keys it.
        reads: _,
    } = u;
    s.what(&(old, member_index, old_fields));
    s.place(&(old_range, keyword_range));
}

fn component(c: &ComponentSig, s: &mut Sides) {
    let ComponentSig {
        name,
        name_range,
        file,
        vars,
        settings,
        needs,
        events,
        fns,
        handlers,
        upgrade: up,
        holder,
        client,
        offers,
        // Read only by the mod's own check, which its file's text reruns.
        unknown_offers: _,
        block,
        item,
        brains,
        hooks,
        brain_events,
        public,
        foreign,
        internal_fns,
        gizmo_for,
        glue_for,
        consts,
    } = c;
    // An item's merge rules and `Carried` [items-1]: said only for an item.
    if let Some(item) = item {
        s.what(&(item.carried, &item.merge));
        s.place(&item.keyword);
    }
    s.what(&(name, file, holder, client.is_some(), up.is_some(), foreign));
    // A dependency's `internal fn`s: said only when it has some.
    if !internal_fns.is_empty() {
        s.what(internal_fns);
    }
    // A gizmo's component [E5]: said only for a gizmo, so every other shape is what
    // it was.
    if let Some((target, at)) = gizmo_for {
        s.what(target);
        s.place(at);
    }
    // A glue mod's dependency component and the traits it offers for it
    // [crossmod-1 G]: said only for a glue.
    if let Some(g) = glue_for {
        s.what(&(
            &g.name,
            &g.module,
            g.traits.iter().map(|(t, _)| t).collect::<Vec<_>>(),
        ));
        s.place(&(g.at, g.traits.iter().map(|(_, at)| *at).collect::<Vec<_>>()));
    }
    // What brain files name of it: which brains are its, and each hook's place
    // and shape [H2].
    s.what(&(brains, hooks, public));
    // The events a brain hears [H6]: said only when there are some, so every
    // other shape is what it was.
    if !brain_events.is_empty() {
        s.what(brain_events);
    }
    // A block's definition: what it declares, and where each part is written.
    if let Some(b) = block {
        s.place(&b.keyword);
        if let Some(d) = &b.def {
            s.what(&(&d.key, &d.file, &d.traits, d.has_properties, d.needs_comma));
            s.place(&(d.key_range, d.add_at));
            for p in &d.properties {
                s.what(&(&p.name, &p.kind, &p.default));
                s.place(&p.range);
            }
            for v in &d.settings {
                s.what(&(&v.name, &v.value));
                s.place(&(v.name_range, v.value_range));
            }
        }
    }
    s.what(&offers.iter().map(|(t, _)| *t).collect::<Vec<_>>());
    s.place(&offers.iter().map(|(_, at)| *at).collect::<Vec<_>>());
    s.what(&(vars.len(), settings.len(), needs.len(), events.len()));
    s.what(&(fns.len(), handlers.len()));
    s.place(&(name_range, client));
    vars.iter().for_each(|v| var(v, s));
    settings.iter().for_each(|x| setting(x, s));
    // A file's top-level constants [D4]: said only when there are some, so every
    // other shape is what it was.
    if !consts.is_empty() {
        s.what(&consts.len());
        consts.iter().for_each(|x| setting(x, s));
    }
    needs.iter().for_each(|n| need(n, s));
    events.iter().for_each(|e| event(e, s));
    fns.iter().for_each(|f| function(f, s));
    handlers.iter().for_each(|h| handler(h, s));
    if let Some(u) = up {
        upgrade(u, s);
    }
}

fn strukt(x: &StructSig, s: &mut Sides) {
    let StructSig {
        name,
        ty,
        defaults,
        broken,
        field_ranges,
        traits,
        public,
        file,
        name_range,
        refs,
        scripts,
        any_of,
    } = x;
    s.what(&(
        name, ty, defaults, broken, traits, public, file, refs, scripts, any_of,
    ));
    s.place(&(field_ranges, name_range));
}

fn trait_sig(t: &TraitSig, s: &mut Sides) {
    let TraitSig {
        name,
        fns,
        events,
        public,
        file,
        name_range,
        data_held,
    } = t;
    s.what(&(name, events, public, file, fns.len(), data_held));
    s.place(name_range);
    for f in fns {
        let TraitFn {
            name,
            params,
            ret,
            fails,
            has_default,
            acts,
            doc,
        } = f;
        s.what(&(name, params, ret, fails, has_default, acts, doc));
    }
}

/// The host's own surface, hashed once for a backend: what a mod's files never add to.
pub fn host(prelude: &HostPrelude) -> Key {
    let HostPrelude {
        types,
        enums: _,
        payloads: _,
        structs: _,
        traits: _,
        members,
        events,
        globals,
        server_assets,
        surface,
        // What a mod's build adds: none of the host's own.
        module: _,
        deps: _,
        optional: _,
        amount_names: _,
        case_were: _,
        struct_were: _,
        origins: _,
        publics: _,
        deprecated: _,
        clashes: _,
        held_types: _,
        type_files: _,
        shadowed: _,
        host_enums: _,
        host_payloads: _,
        host_structs: _,
        host_traits: _,
        // Hashed with the payloads they belong to ([`types`]).
        case_defaults: _,
        case_sums: _,
        // A mod's own and its dependencies' ([`types`]).
        data_kinds: _,
        dep_data_kinds: _,
        component_keys: _,
        screens: _,
        key_namespaces: _,
        aliases: _,
        text_per_reader,
        imports: _,
        dep_components: _,
        dep_viewers: _,
        data_scripts: _,
        scripts_offered: _,
    } = prelude;
    // These hold no source positions of the mod, and their `Debug` text names every
    // field they have.
    key(&format!(
        "{types:?}{members:?}{events:?}{globals:?}{server_assets:?}{text_per_reader}{surface:?}"
    ))
}

/// The types the mod's files see: the prelude's and the mod's own enums, structs,
/// traits and enums with values. `host` is [`host`] of the backend's prelude.
pub fn types(prelude: &HostPrelude, host: Key, s: &mut Sides) {
    let HostPrelude {
        types,
        enums,
        payloads,
        structs,
        traits,
        members,
        events,
        globals,
        server_assets: _,
        // The host's words: hashed in [`host`].
        surface: _,
        module,
        deps,
        optional,
        amount_names,
        case_were,
        struct_were,
        origins,
        publics,
        deprecated,
        clashes,
        held_types,
        type_files,
        shadowed,
        host_enums: _,
        host_payloads: _,
        host_structs: _,
        host_traits: _,
        case_defaults,
        case_sums,
        data_kinds,
        dep_data_kinds,
        component_keys,
        screens,
        key_namespaces,
        aliases,
        text_per_reader: _,
        imports,
        dep_components,
        dep_viewers,
        data_scripts,
        scripts_offered,
    } = prelude;
    // Whose the mod is, what it depends on, and whose each type is: a body's check
    // names them and resolves by them. And the screens it knows: where a close is
    // heard [items-screens-1]. Where each keys what it declares is in every key a
    // body's code holds [K1]. What a dependency deprecates: a body's call of it
    // is a warning [X6].
    s.what(&(
        module,
        (deps, optional),
        amount_names,
        origins,
        publics,
        deprecated,
        clashes,
        shadowed,
        component_keys,
        screens,
        key_namespaces,
        // And a dependency's `sync(viewers)` vars: which screens client code opens
        // [A5].
        (
            imports,
            dep_components,
            data_scripts,
            scripts_offered,
            dep_viewers,
        ),
    ));
    // The mod's table of its dependencies' types held by their mod's name, and which
    // file is whose surface [X1].
    s.what(&(held_types, type_files));
    // A mod's files add only enums, structs, traits and enums with values; the rest
    // is the host's, hashed once. Their lengths say so if that ever changes.
    s.what(&(
        host,
        types.len(),
        members.len(),
        events.len(),
        globals.len(),
    ));
    s.what(&(
        enums.len(),
        structs.len(),
        traits.len(),
        payloads,
        case_defaults,
        case_sums,
    ));
    // The old names of cases and structs: how saved values are read [O5, Q7].
    s.what(&(case_were, struct_were));
    for k in data_kinds {
        let DataKindSig {
            name,
            dir,
            registry,
            root,
            public,
            file,
            range,
            origin,
        } = k;
        s.what(&(name, dir, registry, root, public, file, origin));
        s.place(range);
    }
    // A dependency's kinds come from its surface, which holds no place of the mod's.
    for k in dep_data_kinds {
        let DataKindSig {
            name,
            dir,
            registry,
            root,
            public,
            file,
            range: _,
            origin,
        } = k;
        s.what(&(name, dir, registry, root, public, file, origin));
    }
    for e in enums {
        let EnumSig {
            name,
            cases,
            public,
        } = e;
        s.what(&(name, cases, public));
    }
    structs.iter().for_each(|x| strukt(x, s));
    // Type aliases, spelled out: a file's code reads them as their types [F12].
    for a in aliases {
        let patina_sema::prelude::AliasSig {
            name,
            ty,
            base,
            with,
            own_with,
            public,
            file,
            name_range,
            origin,
            written,
        } = a;
        let own: Vec<&String> = own_with.iter().map(|(w, _)| w).collect();
        s.what(&(name, ty, base, with, own, public, file, origin, written));
        let ranges: Vec<&patina_syntax::TextRange> = own_with.iter().map(|(_, r)| r).collect();
        s.place(&(name_range, ranges));
    }
    traits.iter().for_each(|t| trait_sig(t, s));
}

/// Everything a body's check reads of the mod besides its own text.
pub fn components(all: &[ComponentSig], s: &mut Sides) {
    s.what(&all.len());
    all.iter().for_each(|c| component(c, s));
}
