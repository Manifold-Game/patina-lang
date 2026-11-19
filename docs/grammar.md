# Grammar (draft)

A first grammar for Patina, written from the [decisions](decisions.md) and the
[example corpus](../examples/README.md). It is a draft: its job is to be run against the
corpus so that whatever fails to parse shows what is still undecided. Decision IDs in
brackets say where a rule comes from. Items marked **open** are listed again at the end.

Notation: `X?` optional, `X*` zero or more, `X+` one or more, `( … )` grouping, `|`
choice, `'text'` a literal token, `NL` a statement-ending newline.

## Lexical structure

```ebnf
comment      = '//' { any character except newline } ;
ident        = lower { letter | digit | '_' } ;          (* values, fields, functions [C8] *)
Type         = upper { letter | digit } ;                (* types, components, enum names [C8] *)
int_lit      = digit { digit | '_' } ;
float_lit    = digit { digit | '_' } '.' digit { digit | '_' } ;
unit         = 'ms' | 's' | 'min' | 'h' | 'd' | 't'      (* time [D10, A8] *)
             | 'deg' | 'rad' | 'turn'                    (* angle *)
             | 'm' | 'cm' ;                              (* distance *)
quantity     = ( int_lit | float_lit ) unit [ '/' unit ] ;   (* glued: 8min, 18m/s, 180deg/s *)
string_lit   = '"' { char | escape | '{' expr '}' } '"' ;  (* {expr} interpolates [C11] *)
escape       = '\' ( 'n' | 't' | '"' | '\' | '{' | '}' | 'u' '{' hex { hex } '}' ) ;
asset        = '@' ident ':' path ;                       (* @base:door_creak, @game:nightbloom [D11] *)
path         = ident { ( '.' | '/' ) ident } ;
clock_time   = digit digit ':' digit digit ;              (* 20:00, a point on the clock face [D10] *)
```

- **Newlines end statements**, and `;` separates statements written on one line
  (`{ spread(); return }`). A line continues when it ends with an operator (a word such
  as `div` only where it is used as one), a comma or an open bracket, when the next line
  starts with `&&`, `||` or `??`, or when the next line starts with `.` or `?.` (a method
  chain: `handle.arc(…)` then `.drag(…)`, E5) **unless that line has a `=>` outside
  brackets**, which makes it a match arm (`.waiting => …`). Confirmed by the owner,
  2026-11-11.
- **Escapes.** Any escape not in the list is an error at the escape; a backslash never
  continues a string onto the next line. A `}` with nothing to close is text, and text
  inside `{…}` is a literal of its own with the same rules. A leading U+FEFF in a file is
  ignored.
- **`start`** is the keyword unless the next word is a binary operator, so
  `start div(2)` is a division.
- **`sync`** needs its audience when it has brackets.
- **Nesting.** Code may nest 256 levels (an expression, a block or an `else` branch each
  count); deeper code is one error where it goes too deep.
- **Units are glued to number literals** (`8min`, never `8 min`). A bare `0` takes any
  unit [D18]. There is no percent unit; `%` is the remainder [B8].
- **Text and strings share one literal.** Whether a literal is player-facing `text` or
  internal `string` comes from where it is used [C11].
- **Contextual words.** `amount` (O7), `data` (Q2), `on`'s event names and labels are
  keywords only where the grammar expects them; elsewhere they are ordinary names. Any
  word can be an argument label [F5].

## Files and items

```ebnf
file         = { import | item } ;
import       = 'import' mod_path [ 'as' ( Type | ident ) ] NL ;   (* renaming only [X1] *)
mod_path     = ident '.' ( Type | ident ) ;

item         = modifiers? ( component | block | item_kind | brush | gizmo
                          | trait | struct | enum | amount | data_decl | extend
                          | type_alias | function ) ;
modifiers    = { 'pub' | 'unique' | 'client' | 'deprecated' '(' string_lit ')' } ;

component    = 'component' Type traits? '{' { member } '}' ;            (* [D13] *)
block        = 'block' Type traits? '{' { member } '}' ;                (* [B1] *)
item_kind    = 'item' Type traits? '{' { member } '}' ;                 (* [O6] *)
brush        = 'brush' Type '{' { member } '}' ;                        (* [E1] *)
gizmo        = 'gizmo' 'for' Type '{' { member } '}' ;                  (* [E5] *)
traits       = ':' Type { ',' Type } ;                                  (* [X3] *)

trait        = 'trait' Type '{' { fn_sig [ '=>' expr ] NL | event_decl } '}' ;
struct       = 'struct' Type traits? '{' { field | function } '}' ;     (* [A4] *)
field        = ident ':' type [ '=' expr ] NL ;                         (* defaults [Q2] *)
enum         = 'enum' Type '{' case { ( ',' | NL ) case } '}' ;         (* [M5, A3] *)
case         = ident [ '(' param_list ')' ] ;
amount       = 'amount' Type NL ;                                       (* [O7] *)
type_alias   = 'type' Type '=' type NL ;                                (* [F12] *)
data_decl    = 'data' Type 'in' string_lit NL ;                         (* [Q2] *)
extend       = 'extend' mod_path traits '{' { function } '}' ;          (* glue mods [X3] *)
```

## Members

```ebnf
member       = modifiers? ( setting | state | needs | event_decl | function
                          | handler | upgrade ) ;

setting      = 'let' ident [ ':' type ] [ '=' expr ] NL ;               (* no value: a placed thing [D1, M1] *)
state        = sync? 'var' ident [ ':' type ] [ '=' expr ] [ 'was' ident { ',' ident } ] NL ;
sync         = 'sync' [ '(' ( 'owner' | 'viewers' | Type ) ')' ] ;      (* [C4, M6] *)
needs        = 'needs' ident ':' type NL ;                              (* [D14] *)
event_decl   = sync? 'event' ident [ '(' param_list ')' ] NL ;          (* [D4, C9] *)
upgrade      = 'upgrade' '(' ident ')' block_body ;                     (* [O5] *)

function     = fn_sig ( block_body | '=>' expr NL ) ;                   (* [T2, O2] *)
fn_sig       = 'fn' ident '(' param_list? ')' [ '->' type ] [ 'fails' Type ] ;
param_list   = param { ',' param } ;
param        = ident [ ident ] ':' [ '..' ] type [ '=' expr ] ;         (* `values: ..int` = any number [C12] *)
(* `for length: time`: a function's parameter whose label (what a call writes) is a *)
(* keyword no body can read, then the name its body reads (P0224 without one).      *)

handler      = [ 'predicted' ] 'on' trigger block_body ;                (* [D4, T5, A7, P2] *)
trigger      = 'every' interval
             | 'request' ident '(' param_list? ')'
             | event_ref [ '(' handler_arg { ',' handler_arg } ')' ] ;
handler_arg  = param | expr ;                             (* on press(@game:grapple), on use(player: Player) [P1] *)
interval     = [ '~' ] expr [ ',' 'chance' ':' expr ]                   (* [T5, B4] *)
             | expr '..' expr ;
event_ref    = ident { '.' ident } ;                    (* use, entity.motion.ended, hill.captured *)
```

- A handler parameter's type, when given, filters which events it runs for; there is no
  `where` on handlers [D21, O3].
- `predicted` goes only on `on press`, `on release` and `on entity.motion.ended`; the
  checker refuses it on any other event [P2].
- `client` before `component` makes a client component [P6].

## Statements

```ebnf
block_body   = '{' { statement } '}' ;
statement    = local | assign | if_stmt | match | for_stmt | while_stmt
             | 'break' NL | 'continue' NL | return | fail_stmt
             | emit | wait_stmt | start_stmt | defer | server_block | mod_block
             | expr NL ;

local        = ( 'let' | 'var' ) ident [ ':' type ] '=' expr NL ;
assign       = place ( '=' | '+=' | '-=' | '*=' | '/=' ) expr NL ;   (* no ++ or -- [C6] *)
if_stmt      = 'if' ( 'let' pattern '=' expr | expr ) block_body
               [ 'else' ( if_stmt | block_body ) ] ;                 (* [F1] *)
for_stmt     = 'for' binding [ ',' binding ] 'in' expr block_body ;  (* [M8, A5] *)
binding      = ident [ ':' type ] ;                       (* a type filters: for foe: Entity with Effects in … *)
while_stmt   = 'while' expr block_body ;
return       = 'return' [ expr ] NL ;
fail_stmt    = 'fail' expr NL ;                                       (* [A1] *)
emit         = 'emit' ident [ '(' args ')' ] NL ;
wait_stmt    = wait_expr NL ;
start_stmt   = 'start' call NL ;                                      (* [M3] *)
defer        = 'defer' block_body ;                                   (* [H5] *)
server_block = 'server' block_body ;                                  (* in predicted code [P2] *)
mod_block    = 'if' 'mod' ident block_body ;                          (* optional dependencies [X5] *)
```

## Expressions

From loosest to tightest:

| Level | Operators | Notes |
|---|---|---|
| 1 | `x => …`, `(a, b) => …` | closures; compute only [T2, T3] |
| 2 | `??` | or-else; the right side may be `return`, `continue`, `fail …` [A1, F11] |
| 3 | `\|\|` | |
| 4 | `&&` | |
| 5 | `==` `!=` `<` `<=` `>` `>=` `in` | not chainable |
| 6 | `..` `until` `down_to` `step` | ranges [T4] |
| 7 | `+` `-` | |
| 8 | `*` `/` `div` `%` | `/` is exact; `div` and `%` round down [B8] |
| 9 | `!` `-` (prefix), `~` (in `on every` only) | |
| 10 | call `f(…)`, member `.x`, optional member `?.x`, component `.Name`, `.Name?`, index `[i]` | |

```ebnf
expr         = closure | wait_expr | 'start' call | 'try' unary
             | if_expr | match | binary ;
closure      = ( ident | '(' ident { ',' ident } ')' ) '=>' expr ;
if_expr      = 'if' expr '{' expr '}' 'else' ( if_expr | '{' expr '}' ) ;   (* last expression [O2] *)
match        = 'match' expr '{' { arm } '}' ;                                (* every case [O1] *)
arm          = pattern [ 'where' expr ] '=>' ( expr | block_body ) NL ;
wait_expr    = 'wait' ( 'until' or_expr | 'first' '{' { race_arm } '}' | or_expr )
               [ ',' 'at_most' ':' or_expr ] ;                                (* [M2, T6, O4] *)
(* `or_expr`: an expression of the levels above `??`; `unary`: one of level 9 or 10. *)
(* A `??` after a wait, or after `try x`, is what it gives: `wait arrow.landed ??    *)
(* return` waits, then handles `none`; `wait (a ?? b)` writes the other. *)
race_arm     = ( 'until' expr | expr ) '=>' ( expr | block_body ) NL ;

primary      = literal | ident | Type | asset | '.' ident [ '(' args ')' ]    (* enum shorthand [M5] *)
             | list | map | '(' expr ')' | 'none' | 'true' | 'false' | 'self' | 'me' ;
list         = '[' [ expr { ',' expr } ] ']' ;
map          = '[' ':' ']' | '[' expr ':' expr { ',' expr ':' expr } ']' ;   (* [A5] *)
call         = postfix '(' args? ')' ;
args         = arg { ',' arg } ;
arg          = [ label ':' ] expr | ident ;          (* first bare, the rest labelled [C12]; shorthand field *)
index        = postfix '[' args ']' ;                 (* scores[team, or: 0] [A5] *)
label        = any word ;                             (* [F5] *)
```

`?? return` and `?? continue` are allowed because `return`, `continue` and `fail` can
stand where a value is expected after `??`.

## Patterns

```ebnf
pattern      = 'none' | 'else' | '_' | literal
             | '.' ident [ '(' pattern { ',' pattern } ')' ]     (* enum case, values by position [A3] *)
             | ident ':' type                                    (* narrows: hit: Player [F2] *)
             | Type [ 'with' Type { ',' Type } ]                 (* a type alone: Entity with Effects => [F2] *)
             | ident ':' pattern                                 (* a labelled value: .item(kind, count: _) [A3] *)
             | ident ;
```

## Types

```ebnf
type         = base_type [ '?' ] ;                               (* maybe-nothing [F7] *)
base_type    = Type [ '<' type { ',' type } '>' ]                (* generics come from the host only *)
               [ 'with' Type { ',' Type } ]                      (* [C2, T8] *)
             | prim
             | '[' type ']'                                      (* list [T3] *)
             | '[' type ':' type ']'                             (* map [A5] *)
             | range_type
             | mod_path ;
prim         = 'int' | 'float' | 'bool' | 'string' | 'text'
             | 'time' | 'angle' | 'distance' | 'speed' ;
range_type   = expr '..' expr [ 'step' expr ] ;                  (* 0..4, 0.0..0.2, 0..100 step 5 [B2, E6] *)
```

## Data files

Data files (`.ron`) aren't Patina, but the compiler reads them and checks two forms
inside them against the scripts:

- `Script("name")` names a function, setting or event on the thing's own components,
  or `Script("world.Name.member")` on a world component [H2].
- `TypeName(field: value, …)` builds a pub struct where the field's type expects one,
  for example a trait-typed field [Q2].

## Open

Found while writing this draft and by running it over the corpus (`docs/gap-report.md`,
regenerated with `cargo run -p patina-corpus`). The first run found seven rules this
draft had missed, all from decisions already made: type aliases [F12], synced events
[C9], `..` before the type for "any number" [C12], a type alone as a pattern [F2],
labelled values in patterns [A3], labelled arguments in an index [A5], and `;` between
statements on one line. They are in the rules above.

The parser only recognises source so far, and is lenient in places (any word can be a
value or a label), so "it parses" means "it fits the shape", not "it is right". The
checker will be stricter.

- **`??` precedence:** this draft puts it below `||`, so `a ?? b || c` is `a ?? (b || c)`.
  Swift puts it above comparisons. The corpus only uses it at the end of a line.
- **Number literals:** `_` separators are assumed; hexadecimal, exponents and character
  literals are undecided.
- **Strings:** multi-line strings.
- **Doc comments:** whether `///` exists. A setting's end-of-line comment is already its
  tooltip [E6].
- **Constants:** whether files can declare top-level constants (`const`), or settings
  cover it.
- **Vector maths:** the corpus adds and scales vectors (`pivot + 1.2m * .up`) and uses
  direction shorthand (`.up`). Operators on host types need a rule.
- **`try`:** decided in A1 for passing a failure on. It takes a unary expression, so
  `try f() ?? y` is `(try f()) ?? y`, as with a wait.
- **Generics:** only the host's types are generic (`Memory<T>`, `[T]`); whether creators
  can write generic functions or structs is undecided. As far as traits need them
  (rung 7): a parameter whose type is a trait takes any struct offering it, and the
  call is made for the struct's type; only host functions take one so far (decisions,
  "Mods working together").
- **Tests:** a scripting language needs a way to write tests (`test "…" { }`), not yet
  designed.
- **Visibility of top-level functions** inside a mod, and helper functions shared between
  components.
