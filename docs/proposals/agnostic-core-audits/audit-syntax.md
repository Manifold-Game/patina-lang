# Audit: the surface language (patina-syntax, docs/grammar.md, patina-host)

Repository: `E:/manifold-worktrees/patina-combined` (HEAD bb24861f). Read only. Paths below are
relative to it unless they start with `E:/`. Counts were taken with a regex scan over `*.pta`,
with `//` comments stripped. Each count is written as occurrences/files.

| Group | Files | Note |
|---|---|---|
| `examples/` | 375 | 195 of them are `examples/decisions/**/*.rejected.pta` design alternatives, which never need to compile. 114 are `*.decided.pta`. 62 are under `examples/scripts`. |
| `e2e/` | 6 | |
| `tests/` | 132 | all under `tests/mods` |
| `conformance/` | 179 | |
| base | 22 | `E:/manifold-worktrees/base-combined-r2/**/scripts/*.pta`. The generated `.patina/interface.pta` files are excluded. |

The Manifold prelude `crates/patina-manifold/prelude/manifold.pta` holds 374 `host` items: 70 type, 136 fn,
117 let, 3 set and 48 event.

## 0. How the front end is built today (facts the proposal rests on)

- **The lexers know no words.** Every word is an `Ident` token, and the parser decides which words are
  keywords (`crates/patina-syntax/src/tree.rs:72-74`; `lexer.rs:11-12`). There are two lexer exceptions:
  - the unit table (`lex.rs:24-27`);
  - the rate rule, which needs the time units to read `2/min(a,b)` as a division (`lex.rs:211-223`).
- **Two parsers exist.**
  - The tree parser `grammar.rs` is what the compiler uses.
  - The legacy recogniser (`parser.rs` with `lexer.rs`) carries its own hard-coded game lists:
    `ITEM_WORDS` (`parser.rs:41-55`), `RESERVED` with `predicted gizmo brush upgrade` (`parser.rs:58-86`)
    and `PRIMS` (`parser.rs:87-100`).
  - Its only users are `crates/patina-corpus/src/main.rs:28`, `crates/patina-fuzz/src/stages.rs:39-40` and
    `crates/patina-fuzz/tests/regressions.rs:109`. `lib.rs:7-9` already says it goes. **Delete it rather than
    port it.**
- **Item dispatch is a chain of word tests** (`grammar.rs:795-893`): component 795, block 797, item 801,
  brush 808, gizmo 815, struct and unique 820, trait 822, extend 824, enum 826, host 828, fn 830, let 838,
  data 840, type 859, import 863, amount 877.
- **Member dispatch is also word tests** (`grammar.rs:1189-1241`).
- **Statements:** `server {` is at `grammar.rs:1934`.
- **Reserved words** (`is_reserved`, `grammar.rs:2795-2822`) include `component`, `sync`, `needs`, `event`,
  `emit` and `on`.
  - Reserved words are never a `NameRef` (`grammar.rs:2448`) or a closure parameter (`grammar.rs:2106,2117`).
  - Recovery anchors (`grammar.rs:119-142`) add `predicted` and `host`.
  - Outside syntax, `is_reserved` is used by `patina-lsp/src/rename.rs:361` and
    `patina-sema/src/items.rs:8376`.
- **The CST is lossless, and the formatter is almost kind-agnostic.** Its only kind-specific reference is
  `format/print.rs:219` (`K::SyncModifier`).
- **Typed views hard-code the kinds.**
  - `ast.rs:126-160` has `components() blocks() item_kinds() brushes() gizmos() amounts() data_kinds()`.
  - Accessors look for literal words: `Component::client` (`ast.rs:841`), `Handler::predicted` (1152),
    `Handler::request` (1117) and `chance` (1138), `Param::look` and `sum` (1182, 1187), `VarMember::sync`
    and `merge_rule` (1023, 1042), `FieldMember::any` (275), `ServerStmt` (1835).
  - `has_pub` and `deprecation` skip the literal words `unique` and `client` (`ast.rs:87,107`).
- **Cross-crate consumers of the kind-specific views** (outside patina-syntax):

  | View | Hits | Files |
  |---|---|---|
  | component | 37 | 18 |
  | block | 20 | 11 |
  | `item_kinds()` | 9 | 6 |
  | brush | 7 | 6 |
  | gizmo | 7 | 6 |
  | amount | 12 | 6 |
  | data | 9 | 4 |

  They are in sema, db, lsp, interp and corpus. Eight patina-syntax test files assert the kind-specific
  trees: `blocks_syntax.rs`, `brushes_syntax.rs`, `items_syntax.rs`, `quests_syntax.rs`, `gaps_parser.rs`,
  and others.
- **The host's surface comes from two places.**
  - The host bundle (host.json, WIT, contract and signatures) is read by `patina-host`.
  - The prelude `.pta` of `host` items is read by `patina-sema/src/prelude.rs:1-10`. It is shipped by the
    backend today (`docs/compiler-architecture.md:348-383`).
  - The prelude is Patina source parsed by the same `parse_file`, and its item grammar is
    `grammar.rs:1361-1490`.

## 1. Every game-specific keyword or construct

Columns: where the parser reads it, then the AST/tree sites, what it means, and the use count. The count
cells read **ex / e2e / tests / conf / base**, each as occurrences/files.

### 1a. Top-level declaration forms

| Construct | Parser | Tree / AST | Meaning | ex / e2e / tests / conf / base |
|---|---|---|---|---|
| `component Name : T { members }` (`pub`, `client`) | `grammar.rs:795`, body `component()` 939-957 | `K::Component` tree.rs:98, `ast::Component` ast.rs:833-860 | ECS behaviour attached to an entity: state, settings, handlers | 59/58, 16/5, 204/107, 175/147, 17/15 (471 in 332 files) |
| `client component` | `grammar.rs:792-793`, eaten at 941 | `Component::client` ast.rs:841 | runs on every machine and only changes looks [P6] | 4/4, 0, 7/7, 2/2, 0 (13/13) |
| `block Name { … }` | `grammar.rs:797-800` (comment: "`block` is no keyword") | `K::BlockItem` tree.rs:101, ast.rs:878-905 | behaviour of a block type; no vars; receiver `block` | 11/10, 0, 45/23, 14/12, 0 (70/45) |
| `item Name { … }` | `grammar.rs:801-807` | `K::ItemItem` tree.rs:104, ast.rs:907-934 | behaviour of an item kind; vars per stack; receiver `item`, `holder` | 0, 0, 7/7, 0, 0 (7/7) |
| `brush Name { … }` | `grammar.rs:808-814` | `K::BrushItem` tree.rs:109, ast.rs:936-963 | editor painting tool: settings, `on stroke`, `fn cell` and `fn mask` | 5/5, 0, 0, 11/9, 0 (16/14) |
| `gizmo for Type { … }` | `grammar.rs:815-819`, `gizmo_item` 961-981 | `K::GizmoItem` tree.rs:112, ast.rs:965-985 | editor handles drawn for a component; `on draw` | 4/4, 0, 0, 3/3, 1/1 (8/8) |
| `amount Name` | `grammar.rs:877-884` | `K::AmountItem` tree.rs:177 | conserved quantity type, e.g. coins [O7] | 1/1, 0, 5/5, 2/2, 1/1 (9/9) |
| `data Name in "folder/"` | `grammar.rs:840-858`, `at_data_item` 900-904 | `K::DataItem` tree.rs:183 | a folder of RON records of struct `Name` [Q2] | 2/2, 0, 1/1, 5/5, 1/1 (9/9) |
| `unique struct` | `grammar.rs:1012-1022` | `StructItem::is_unique` ast.rs:235 | affine value, never copied (anti-dupe, held like coins) [A6] | 1/1, 0, 0, 1/1, 0 (2/2) |
| `host type/fn/let/set/event` (prelude only) | `grammar.rs:828`, `host_item` 1361-1490 | `K::HostItem` tree.rs:175, `HostKind` ast.rs:575-586 | the host surface language | 0 in programs; 374 in manifold.pta |
| `host type X: <repr>(arg)` repr words | parsed generically (`grammar.rs:1390-1398`) | sema maps the words at `patina-sema/src/prelude.rs:1215-1224` (`asset entity part unit placed point hit stack blockpos handle`) | how a host type's values are carried | prelude only (70 types) |

For contrast, these are general forms: `struct` 100/48, `trait` 18/18, `extend` 4/4, `enum` 43/41,
`type` alias 10/6, `import` 7/6, top-level `fn` 29/24 and top-level `let` 71/42 (all in examples).

### 1b. Member forms and modifiers inside a kind body

| Construct | Parser | Tree / AST | Meaning | Count (total) |
|---|---|---|---|---|
| `sync var` / `sync(x) var` | `grammar.rs:1189-1191`, `sync_modifier` 1478-1494, `var_member` 1496-1534 | `K::SyncModifier` tree.rs:121, `VarMember::sync` ast.rs:1023 | value replicated to players' machines; the audience is `owner`, `viewers` or a component (`sync(Party)`) | 464/165; with an audience 42/23 (base 11/3) |
| `sync event` | `sync_event_ahead` 1155-1165, 1213-1231 | `EventMember::sync` ast.rs:710 | event raises also reach clients [C9] | 2/2 |
| `predicted on …` | `grammar.rs:1198-1200`, eaten 1584 | `Handler::predicted` ast.rs:1152 | client-side prediction with server rollback; only before `press`, `release` and `entity.motion.ended` | 90/40 (tests 65/24) |
| `on request name(params)` | `grammar.rs:1619-1634` | `K::RequestRef` tree.rs:264, `Handler::request` ast.rs:1117 | client/screen to server RPC [A7] | 112/42 |
| `on every [~]expr [, chance: e]` | `grammar.rs:1589-1616` | `K::ChanceClause` tree.rs:106, `Handler::chance` ast.rs:1138 | timer; `~` means random spacing; `chance` is a roll per firing (random tick) [B4, T5] | `every` 93/62, `~` 13/12, `chance:` 7/5 |
| `needs name: Type` | `grammar.rs:1204-1212` | `K::NeedsMember` tree.rs:163 | requires a sibling component on the same entity | 128/98 |
| `merge .rule` after a var | `grammar.rs:1512-1517` | `K::MergeClause` tree.rs:126, ast.rs:1042-1048 | how an item var merges when stacks merge [items-1] | 1/1 |
| `on <event>` event vocabulary | parsed generically, `EventRef` `grammar.rs:1636-1656` | names checked in sema | see the note below | 705/367 handlers |
| `upgrade(old) { }` | `grammar.rs:1202`, 1536-1550 | `K::UpgradeMember` tree.rs:129 | migrate saved state [O5] | 0 in the corpora (crate tests only) |
| `var`, `let` settings, `event`, `emit`, `fn` | 1189-1241 | | general | var 380/195, event 59/45, emit 44/31 |

Note on the `on <event>` vocabulary. Handler event names are not keywords, but sema recognises several
names that are not prelude events and are tied to a kind:

- `tick` and `start` (`patina-sema/src/items.rs:8726-8814`);
- `stroke` and `draw` (`patina-sema/src/editor.rs:174,317-318`);
- `placed`, `broken` and `neighbour_changed` (`patina-sema/src/permissions.rs:65`; `check.rs:181`);
- `equipped` and `unequipped` (`patina-manifold/src/lib.rs:3429`).

Events that do not come from the prelude: `request` 112, `every` 93, `start` 13, `broken` 11, `placed` 11,
`tick` 4, `equipped` 4, plus sibling events written `x.y`.

### 1c. Parameters, fields, types and statements

| Construct | Parser | Tree / AST | Meaning | Count |
|---|---|---|---|---|
| `sum name: T` (enum case field) | `grammar.rs:1684-1686` | `Param::sum` ast.rs:1187 | the engine sums raises within a tick [E4] | 6/1 (base only) |
| `name: look T` (prelude) | `grammar.rs:1697-1699` | `Param::look` ast.rs:1182 | borrow: the host only reads it [A6] | 0 in programs (prelude) |
| `any name: [ref T]` (struct field) | `grammar.rs:1052-1056`, `at_any_field` ~243 | `FieldMember::any` ast.rs:275 | a data-graph cycle way-out [Q39] | 1/1 (base) |
| `ref T` | `grammar.rs:1736-1740` | `K::RefMark` tree.rs:188 | the id of a data record [Q6] | 7/3 |
| `server { … }` | `grammar.rs:1934-1939` | `K::ServerStmt` tree.rs:221, ast.rs:1835 | inside predicted code, runs only on the server [P2] | 17/17 |
| `T with A, B` | `grammar.rs:1791-1800` | `K::WithClause` tree.rs:193 | an entity carrying components | 96/63 |
| `x.Name` / `x.Name?` | postfix `.name ?` | grammar.md:182 | the component of that kind on an entity | 280/131 and 13/12 |
| range type `0..1 step n` | `grammar.rs:1745-1760` | `K::RangeType` tree.rs:115 | a setting's slider [E6] | 45/27 (`step` 12/5) |
| `acts` | `grammar.rs:1295-1299` | `K::ActsMark` tree.rs:191 | the function may change the world [Q5] | 65/28 |
| `internal fn` | `grammar.rs:1253-1268` | `FnMember::is_internal` ast.rs:738 | visible to the whole mod only | 1/1 |
| `if mod x { }` | `grammar.rs:2021-2033` | `K::IfMod` tree.rs:226 | an optional dependency is loaded [X5] | 1/1 |
| `needs "node" [when p]` (prelude fns, lets, sets) | `grammar.rs:1404-1460` | `K::NeedsClause` tree.rs:199 | permission node [FL C09] | prelude only |
| `wait`, `start`, `defer`, `at_most`, `first` | 2275-2338, 2264, 1940 | | general coroutines and cleanup | wait 123/66, start 51/39, defer 17/15 |

### 1d. Lexical items and built-in names

| Item | Where | Meaning | Count |
|---|---|---|---|
| time units `ms s min h d t` | `lex.rs:24-27`, rate rule 211-223 | durations; `t` is a simulation tick | 320/187 |
| angle units `deg rad turn` | same | angle | 50/31 |
| distance units `m cm`, and speeds or rates `18m/s`, `2/s` | same | | 162/98 and 46/27 |
| clock literal `20:00` | `lex.rs` `Clock`, tree.rs:83 | a time of day (day cycle) | 3/3 |
| asset literal `@ns:path` | tree.rs:81 | a registry key; its kind comes from the context (`host type X: asset(k)`) | 472/207 |
| built-in types `Entity Player Moment TimeOfDay Task time angle distance speed rate` | grammar.md:226-228; sema built-ins | | Player 454/214, Entity 94/56, Moment 28/17, Task 26/22, TimeOfDay 0 |
| `Script("…")` in data files | grammar.md:245-247; `HostDescription::brain_hooks` | brain hook slots | 7/2 in `.pta` comments and strings, otherwise RON |

Also: `patina-host/src/binding.rs:15-16` hard-codes `SurfaceTy::Entity` and `SurfaceTy::Player`.
`grammar.md:36-38` hard-codes the case rule for "components, blocks, brushes … amounts".

## 2. Classification

### (a) Genuinely general: stays core under the same spelling

- **Item forms:** `struct`, `enum`, `trait`, `extend`, `type`, `import`, top-level `fn` and `let`, and
  `deprecated(…)`.
- **Visibility:** `pub` and `internal`. Here "mod" means package.
- **Packaging:** `if mod x`.
- **Members:** `var`, `let` settings, `fn`, `event`, `emit` and `on <name>`.
- **Versioning:** `upgrade(old)` and `was` (saved-state migration is general to any host that keeps state).
- **Timers:** `on every [~]expr`. This is the one handler word the parser must know (see §3, A1).
- **Effects and errors:** `acts`, `fails`, `fail` and `try`.
- **Coroutines and cleanup:** `wait`, `wait first`, `until`, `at_most`, `start` and `defer`.
- **Data records:** `ref T`.
- **Settings:** range types with `step`.
- **Units and literals:** the unit table and quantity literals (SI time, angle and length; `t` is an
  abstract fixed-step tick, general to fixed-update hosts such as Bevy's `FixedUpdate`), the asset literal
  form `@ns:path` (meaning from the host), and the clock literal form (its *type* comes from the host,
  see below).
- **Built-in types:** `Task`, `Moment`, `time`, `angle`, `distance`, `speed` and `rate`.
- **The prelude surface language:** the `host type/fn/let/set/event` item grammar, including `look T`
  (borrow mode) and `needs "string" when p`. The permission strings are opaque to core and the host gives
  their meaning.
- **ECS syntax:** `T with A`, `x.Name` and `x.Name?` stay core syntax. Their meaning binds to "kinds the
  host marks `attachable`", and `Entity` becomes a host type (see (b)). `needs name: Type` stays a core
  member form, allowed only in kinds whose profile allows it. It is ECS "required components", which Bevy
  has.

### (b) Host-declared declaration kinds

Each row needs a *body shape* from core and a *semantic class* the checker implements generically.

| Word | Shape | Class (core semantic template) | Notes |
|---|---|---|---|
| `component` | `W Name traits? { members }` | `attached`: per-entity state; receiver `entity`; `needs`, `with` and `.Name` apply | The owner lists it as a game word. A Bevy host would declare the same word. |
| `block` | same | `per_handle`: per-instance code over a host handle; receiver `block: ThisBlock`; no `var` (state is the definition's properties); no `on tick` | `patina-sema/src/items.rs:837-840` |
| `item` | same | `per_handle` with per-handle vars; receivers `item` and `holder`; allows the `merge` var clause | items.rs:848-851 |
| `brush` | same | `tool`: stateless, no entity, editor context; required `fn cell`, optional `fn mask`; hears `stroke` | items.rs:841-843; editor.rs:317 |
| `gizmo` | `W for Type { members }` | `attachment_for(kind=component)`: reads the target's settings, editor context; hears `draw` | items.rs:844-847 |
| `amount` | `W Name NL` | `conserved` (a quantity type that is affine like `unique`, with a host-backed ledger) | `type_name_check("amount")` items.rs:2482 |
| `data` | `W Name in STR NL` | `records(format=ron)`: a folder of records of a struct | I put the *mechanism* in core (the compiler already checks RON against structs) and the *word* in the host, because `data` is also a host value in code (`data.all(...)`; `host type Data: unit`, prelude line 136) |

Classes the checker has as `Holder` today (`patina-sema/src/items.rs:830-855`) map one to one: `Component`,
`Block`, `Brush`, `Gizmo`, `Item` and `Free`. The migration turns `Holder::Block` and the others into
`Holder::Kind(KindId)`. `KindId` indexes the profile, and the class plus parameters drive every rule that
`is_block()` and similar checks drive today. That rewrite is sema's audit area. For syntax, the point is
that every per-kind rule in grammar.md:88-90 ("a block has no var… a brush has settings, `on stroke`…")
becomes profile data.

### (c) Host-declared sides, contexts and modifiers

| Word | Attaches to | Argument | Class |
|---|---|---|---|
| `client` | a kind declaration | none | side: kind runs in context `client` (looks only) |
| `predicted` | a handler (`on`) | none | mode: runs on client and server, rolls back. Allowed events come from the profile (`press`, `release`, `entity.motion.ended`) |
| `server { … }` | a statement (context block) | none | narrows to context `server`; only inside `predicted` code |
| `sync` / `sync(arg)` | `var`, `event` | optional: a word from {`owner`, `viewers`} or a kind name (`sync(Party)`) | replication with an audience |
| `unique` | `struct` (core item) | none | affine type. The owner lists it as a game word, so the host names it. Core keeps an `affine` class and host types can be affine too (item stacks) |
| `sum` | an enum-case field (parameter) | none | merged per tick |
| `any` | a struct field of `[ref T]` | none | data-graph way-out |
| `merge .rule` | a `var` (in an `item` kind) | a case from {keep, mean, min, max, equal} (`MergeRule`, items.rs:858-882) | var clause |
| `request` | trigger family after `on` | then name and params | client-to-server request |
| `chance:` | trigger option after `on every` | expr | a roll per firing |

### Fits neither group

- **The `host type X: <repr>` representation words** (`patina-sema/src/prelude.rs:1215-1224`). These are
  not user syntax but the host's own description vocabulary. `blockpos`, `stack`, `hit`, `part` and
  `placed` are Manifold value classes hard-coded in sema.
  - Need: the profile declares *representations* (`handle`, `key(registry)`, `payload(schema)`, `unit`).
    Manifold's `blockpos` and similar become `payload(BlockPos)` or `handle(...)` entries.
- **The clock literal's type, and `Entity`, `Player` and `TimeOfDay` as built-ins.**
  - Need: a profile `literals.clock = "<host type>"` entry and `builtin_types`. These names move into the
    prelude as `host type Player: entity` and similar. `SurfaceTy::{Entity, Player}`
    (`patina-host/src/binding.rs:15-16`) becomes `SurfaceTy::Host(name)`.
- **Kind-specific handler vocabulary** (`tick`, `start`, `stroke`, `draw`, `placed`, `broken`,
  `neighbour_changed`, `equipped`, `unequipped`).
  - Need: each kind's `hears` list, with signatures, in the profile, or as `host event` lines tagged with
    the kinds that hear them. They are not syntax but must not stay in sema.
- **Implicit receivers** (`block`, `item`, `holder`, `entity` inside a kind's code). The comments
  "`block` is no keyword: inside a block's code it is the block a run is about" are at `grammar.rs:798-799`
  and `803-804`, and `check.rs:4456,6672,9974` uses them.
  - Need: the profile kind's `receivers: [{name, type}]`.

## 3. A generic syntax mechanism that keeps every source byte-compatible

### 3.1 Is the grammar ambiguous without knowing the words? Real cases found

The proposal reads each form by shape, not by word:

```
item       = modifier* ( core_item | kind_item )
kind_item  = W Name traits? was? '{' member* '}'   -- body shape
           | W 'for' type '{' member* '}'          -- for shape
           | W Name 'in' STR NL                    -- in-folder shape
           | W Name NL                             -- bare shape
modifier   = ident ( '(' ident ')' )?
member     = modifier* core_member_kw …            -- var let fn event on needs
           | 'upgrade' '(' … ')' block
handler    = modifier* 'on' trigger
trigger    = 'every' '~'? expr ( ',' label ':' expr )*
           | ident ident params?                   -- family
           | path params?
statement  … | ident '{' block                     -- context block
```

Here `W` is a word the parser does not know.

| # | Case | Word-agnostic? | Resolution |
|---|---|---|---|
| A1 | `on every fire_rate {` vs `on request sell(…) {`: both are `on IDENT IDENT`. `every` takes an *expression* (`on every interval` is legitimate; `examples/scripts/04-tower-defense/mistakes/t1.pta:13` writes it) and `request` takes a *name*. | **No** | Keep `every` a core word. Then any other `on A B` is a generic *trigger family* (A = family, B = name), and `on every …` keeps today's tree. No host word is needed at parse time. |
| A2 | `sum amount: int` vs labelled parameter `for length: time`: the same shape `ident ident ':'` (`grammar.rs:1684-1693`). | **No** | Parse both as a generic *param prefix* (a word, then a name). Sema resolves it: in an enum-case field, a profile param-modifier word is a modifier; in a function parameter it is a label. Today `sum` in a function parameter is not valid code, so this is a strict superset. |
| A3 | `client component Foo {` and `pub unique struct`: modifiers before the kind word | Yes, by right context | `W` is the last identifier before the declared name. The name is the token before `{`, `:`, `was`, `in` or NL; for the for shape, `W` is the token before `for`. Bounded lookahead over a run of idents. This also accepts `pub client component`, which the current `modified` closure rejects (`grammar.rs:790-794` allows only one modifier); sema then decides. |
| A4 | `gizmo for Hinge` | Yes | `for` is reserved and never a name. |
| A5 | `amount Coins` (bare) vs `component Foo {` | Yes, by `NL` vs `{` | Error-path change: `component Foo` with a missing `{` becomes a bare kind item, and sema reports "a component has a body". Only broken files are affected. |
| A6 | `data Chapter in "q/"` | Yes, by `in` | |
| A7 | `server { … }` | Yes | `ident '{'` at a statement's start is an error today. There is no struct-literal or trailing-block syntax: structs are built like calls (grammar.md:199). `match`, `while`, `defer` and `wait first` are core words checked first. |
| A8 | `sync(owner) var` vs `upgrade(old) {` vs `deprecated("…")` | Yes | Decided by what follows `)`: a member keyword means a modifier, `{` means `upgrade`, and a string argument is the core `deprecated`. |
| A9 | `var x = e merge .mean` | Yes | After an initializer, `ident '.' ident` is a generic *var clause*. `was` stays core with its name list. Rule: a var-clause word may not be a binary-operator word (`div until down_to step in`, `grammar.rs:98-112`). |
| A10 | `look ItemStack` in type position | Yes | In a type, `ident ident` (the second not `.`, `with` or `?`) means a type mode word. `ref` stays core. |
| A11 | `any requires_any: [ref Quest]` | Yes | In a struct body, a field is `ident ':'`, so `ident ident ':'` is a field modifier. |
| A12 | Reserved words `component` and `sync` (`grammar.rs:2795-2822`) | Yes, with a change of errors only | Removing them from core `is_reserved` lets `sync` and `component` parse as `NameRef`s. No valid program changes. To keep today's diagnostics, the profile carries `reserved` and sema reports "`sync` is a keyword of this host" (items.rs:8376 and lsp rename.rs:361 switch to core ∪ profile). |
| A13 | Recovery anchors `component predicted sync host needs` (`grammar.rs:119-142`) | Yes, with a different error path | Anchor on any line-start identifier followed by an identifier then `{`, `:` or `(`, plus the core words. This changes only recovery in broken files. **Risk:** conformance and `mistakes/` fixtures that assert exact diagnostics must be regenerated and reviewed. |
| A14 | Units | n/a | The lexer needs the time units for the rate rule (`lex.rs:211-223`). Keep the unit table core. Optional future step: lex `<number><word>` always as `Quantity` and let sema validate it against core and host units, so hosts could add units. |

**Conclusion: parsing can and should stay word-agnostic.** The core parser keeps two kinds of words:

- the general keywords of §2(a);
- `every`, the one ambiguity (A1) that a profile would otherwise be needed for.

A2 is resolved after parsing. A host profile *could* be loaded before parsing, because the db already
takes the host bundle as an input (`docs/compiler-architecture.md:131-135`). It should not be:

- `patina fmt`, the fuzzers, the corpus runner, LSP syntax features, and parsing a dependency's generated
  `.patina/interface.pta` would all need a host;
- every bundle change would invalidate every file's parse, losing early cutoff.

### 3.2 Tree and AST changes (what moves where)

**patina-syntax (core):**

- Replace the following `SyntaxKind`s:

  | Remove | Replacement |
  |---|---|
  | `Component`, `BlockItem`, `ItemItem`, `BrushItem`, `GizmoItem`, `AmountItem`, `DataItem` | `KindItem` with child nodes `KindWord`, `Name`, `ForTarget`, `InFolder` and the body |
  | `SyncModifier` | `Modifier`, with `ModifierArg` |
  | `ServerStmt` | `ContextBlock` |
  | `RequestRef` | `TriggerFamily` |
  | `ChanceClause` | `TriggerOption` |
  | `MergeClause` | `VarClause` |

  The core keeps `HostItem`, extended (see §4). Lines affected: `tree.rs:98-126, 177, 183, 221, 264`.
- Replace `SourceFile::components/blocks/item_kinds/brushes/gizmos/amounts/data_kinds` (`ast.rs:126-160`)
  with `kind_items()`. Each item exposes `word()`, `name()`, `modifiers()`, `target()`, `folder()`,
  `members()` and `shape()`.
- Replace the word-matching accessors (`client`, `predicted`, `request`, `chance`, `look`, `sum`, `sync`,
  `merge_rule`, `any`, `has_pub` skipping `unique` and `client`) with `modifiers()` and `prefix_word()`.
- Remove `"client" | "unique"` from `ast.rs:87,107` (skip any modifier node).
- Delete `parser.rs` and `lexer.rs`, the recogniser.
- Rewrite `docs/grammar.md:60-73, 75-76, 95-101, 114-122, 144` and the reserved list at :39-40 to the
  generic forms. Move the word list to the Manifold layer's own doc.

**patina-sema (core):**

- Add a *kind resolution* pass: map each `KindItem.word` to a profile `KindId` (unknown word: "this host
  declares no `blok` kind; did you mean `block`?").
- Validate the shape, members, modifiers and contexts against the profile.
- `Holder::{Block, Item, Brush, Gizmo}` become `Holder::Kind(KindId)`. The full rule extraction is the sema
  audit's area.

**Manifold layer:** keep convenience views (`fn blocks(sf)`, filtering `kind_items()` by word) for its own
code in patina-manifold, db glue and LSP extras. About 100 call sites across sema, db, lsp, interp and
corpus switch to `kind_items()` plus the profile.

**Byte-compatibility harness:** a differential test that runs today's parser and the new parser plus the
resolver over every non-`rejected` `.pta`. That covers 517 files in this repository, the 22 base scripts,
the base `.patina/interface.pta` files and the prelude. For each file it asserts:

- zero new syntax errors;
- an identical item/holder assignment, member list, modifiers and handler triggers.

It extends `crates/patina-syntax/tests/src/grammar_corpus_test.rs:4-5`, which today walks `examples` only.
The 8 kind-specific syntax test files move with the Manifold layer or are rewritten against `KindItem`.

## 4. What patina-host's description would need

Today `HostDescription` (`crates/patina-host/src/description.rs:75-94`) carries:

- `kinds`, which here means host built-in **types** (Entity, Player) with members and events;
- `features`, `assets`, `assets_predicted` and `brain_hooks`;
- `resources`;
- per-member `sides` and `predicted` (description.rs:48-52).

It has nothing about declaration kinds, modifiers or contexts. These are Manifold specifics baked into the
"neutral" crate and must move or become generic:

| What | Where | Change |
|---|---|---|
| `Effect` (`Staged Journaled Undoable Kept`) | description.rs:12-37 | host-declared effect classes, each with a `computes_only` flag |
| `brain_hooks`, `assets_predicted`, `Member.predicted` | | generic tables keyed by the profile's modes, or a Manifold extension |
| `HostBundle::read_manifold_checkout` and `ENGINE_CONTENT_DIR = "docs/engine-content"` | lib.rs:171-188 | move to the Manifold layer. It is used by patina-web, fuzz and depth. |
| `engine_content` field | lib.rs:62 | generic `content` |
| `SurfaceTy::{Entity, Player}` | binding.rs:15-16 | generic host types |
| The prelude path `include_str!("../../patina-manifold/prelude/manifold.pta")` | `patina-interp/src/front.rs:20` | a core crate reads a Manifold file; take the prelude from the bundle |
| `"manifold.pta"` | `patina-lsp/src/server.rs:865` | same as above |

### Proposed addition: a `surface` section (the host profile)

Read by patina-host into `SurfaceProfile`. It is consumed by sema and the LSP and never by the parser.
Rename the existing `kinds` to `types`, so that "kind" means a declaration kind. Manifold's profile would
look like this:

```json
"surface": {
  "version": 1,
  "reserved": ["component", "sync", "needs"],
  "contexts": { "server": { "default": true }, "client": {}, "editor": {} },
  "modes": {
    "predicted": { "runs_in": ["client", "server"], "binding_column": "predicted",
                   "escape": "server" }
  },
  "context_blocks": { "server": { "context": "server", "only_in_mode": "predicted" } },
  "kinds": {
    "component": { "shape": "body", "class": "attached",
      "receivers": [{ "name": "entity", "type": "Entity" }],
      "members": ["var", "let", "fn", "event", "on", "needs", "upgrade"],
      "modifiers": ["pub", "client", "deprecated"], "traits": true, "attachable": true,
      "hears": ["channel:entity", "channel:host", "timer", "family:request", "sibling", "start", "tick"],
      "lowering": "component" },
    "block": { "shape": "body", "class": "per_handle",
      "receivers": [{ "name": "block", "type": "ThisBlock" }],
      "members": ["let", "fn", "event", "on"], "modifiers": ["pub"],
      "hears": ["placed", "broken", "neighbour_changed", "random_tick", "scheduled", "use", "timer"],
      "forbid": ["on tick"] },
    "item": { "shape": "body", "class": "per_handle", "state": "per_handle",
      "receivers": [{ "name": "item", "type": "ItemStack" }, { "name": "holder", "type": "Entity" }],
      "var_clauses": ["merge"], "hears": ["equipped", "unequipped", "use", "press", "release"] },
    "brush": { "shape": "body", "class": "tool", "context": "editor", "members": ["let", "fn", "on"],
      "hears": ["stroke"], "requires": [{ "fn": "cell", "sig": "…" }], "optional": [{ "fn": "mask" }] },
    "gizmo": { "shape": "for", "target_kind": "component", "class": "attachment_for",
      "context": "editor", "hears": ["draw"] },
    "amount": { "shape": "bare", "class": "conserved" },
    "data": { "shape": "in_folder", "class": "records", "format": "ron" }
  },
  "modifiers": {
    "client":    { "on": ["kind:component"], "context": "client" },
    "predicted": { "on": ["handler"], "mode": "predicted",
                   "events": ["press", "release", "entity.motion.ended"] },
    "sync":      { "on": ["var", "event"], "class": "replicate",
                   "arg": { "optional": true, "words": ["owner", "viewers"],
                            "or_kind_name": "component" } },
    "unique":    { "on": ["struct"], "class": "affine" },
    "sum":       { "on": ["case_field"], "class": "tick_sum" },
    "any":       { "on": ["field"], "class": "ref_way_out" }
  },
  "var_clauses":     { "merge": { "kinds": ["item"], "cases": ["keep", "mean", "min", "max", "equal"] } },
  "trigger_families": { "request": { "params": true, "from_context": "client" } },
  "trigger_options": { "chance": { "after": "every", "type": "float" } },
  "type_reprs":      { "blockpos": "payload:BlockPos", "stack": "handle:stack", "…": "…" },
  "literals":        { "clock": "TimeOfDay" },
  "builtin_types":   { "Entity": "entity", "Player": "entity", "TimeOfDay": "clock" }
}
```

Notes:

- **The `class` values are the only semantics core implements:** `attached`, `per_handle`, `tool`,
  `attachment_for`, `conserved`, `records`, `replicate`, `affine`, `tick_sum` and `ref_way_out`. Each must
  be phrased neutrally in core. The words, receivers, allowed members, heard events and error wording all
  come from the host.
- **The `hears` entries tie to events that already exist.** `host.json` events carry a `channel`
  (description.rs:58-66) and the prelude's `host event` lines carry the names. A per-kind `hears` list
  replaces the hard-coded names in sema (§2, "Fits neither group").
- **Where the profile lives** is a choice the integrator must make.
  - Option 1: host.json, as above. It is generated from the engine and from a Bevy plugin with no Patina
    parser, and is typed by patina-host.
  - Option 2: prelude lines (`host kind block: per_handle receiver block: ThisBlock`,
    `host modifier sync(owner|viewers) on var, event: replicate`, `host context server`). This keeps "the
    checker reads only the prelude" (`patina-sema/src/prelude.rs:1-10`). It would add `kind`, `modifier`,
    `context` and `trigger` after `host` in `grammar.rs:1372`. These are core words of the host surface
    language, not game words.
  - I recommend option 1 for the tables, with the prelude still holding the signatures. The prelude should
    then move into the bundle, as `compiler-architecture.md:381-383` already plans, so that core never
    `include_str!`s a Manifold file.
- **Acceptance check for the split.** A headless non-Manifold host whose profile declares, for example,
  only `kind system: attached` and no modifiers must parse all 517 corpus files *syntactically*. They are
  word-agnostic, so the parse succeeds, and sema reports unknown kinds. It must also compile its own small
  programs, with no Manifold word known anywhere in patina-syntax, patina-host or patina-sema.
