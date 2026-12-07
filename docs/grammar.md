# Grammar

Patina's grammar as the compiler reads it. The authority is the tree parser,
`crates/patina-syntax/src/grammar.rs`; this page is written from it, and says where the
checker narrows what the grammar allows. What each construct means is in the
[language reference](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/reference/README.md). Syntax that is decided and not yet in the
parser is listed at the end, with the questions still open.

Notation: `X?` optional, `X*` zero or more, `X+` one or more, `( … )` grouping, `|`
choice, `'text'` a literal token, `NL` a statement-ending newline.

## Lexical structure

```ebnf
comment      = '//' { any character except newline } ;
name         = ( letter | '_' ) { letter | digit | '_' } ;          (* ASCII *)
int_lit      = digit { digit | '_' } ;
float_lit    = digit { digit | '_' } '.' digit { digit | '_' } ;
unit         = 'ms' | 's' | 'min' | 'h' | 'd' | 't'                (* time *)
             | 'deg' | 'rad' | 'turn'                              (* angle *)
             | 'm' | 'cm' ;                                        (* distance *)
quantity     = ( int_lit | float_lit ) unit [ '/' unit ]           (* 8min, 18m/s *)
             | ( int_lit | float_lit ) '/' time_unit ;             (* a rate: 2/s, 30/min *)
clock        = digit digit ':' digit digit ;                       (* 20:00 *)
text_lit     = '"' { char | escape | '{' expr '}' } '"' ;
escape       = '\' ( 'n' | 't' | '"' | '\' | '{' | '}' | 'u' '{' hex { hex } '}' ) ;
asset        = '@' word ':' path ;                                 (* @base:door_creak *)
word         = ( letter | digit | '_' | '-' )+ ;
path         = word { ( '/' | '.' ) word } ;
```

- **Units are glued** to their number (`8min`, never `8 min`). A number glued to a word that
  is no unit (`5x`) is one error. A rate is glued too, and over a time unit only; `2/t` is
  refused by the checker. `2/min(a, b)` divides by a call: a rate's unit (other than `s`)
  is not followed by `(`.
- **Case.** The checker requires types, components, blocks, brushes, structs, enums,
  traits, amounts and data kinds to be Capitalized, and settings, vars, locals, parameters,
  functions, fields, cases, `needs` names and events to be lowercase.
- **Reserved words** are never a name: `break component continue defer else emit event
  fail fn for if in let match needs on pub return sync try var wait while`, and `true` and
  `false` as a declared name. Every other word of the grammar is a word only where the
  grammar expects it. A parameter, a field and a case may be any word (they are labels).
- **Text.** An escape not in the list is an error at the escape. A literal ends on its
  line: a backslash never continues it, and one that never closes on its line is one
  error. A `}` with nothing to close is text, and text inside `{…}` is a literal of its own
  with the same rules. A leading U+FEFF in a file is ignored.
- **Newlines end statements**, and `;` separates statements on one line. A line break is
  not a statement's end inside `(` or `[`, after any of `+ - * / % == != < <= > >= && ||
  ?? .. = += -= *= /= => -> , . ?.`, before a line starting with `&&`, `||` or `??`, before
  a line starting with `.` or `?.` (a chain) unless that line has a `=>` outside brackets
  (a match arm), or after a word the parser has read as an operator (`div`, `until`,
  `down_to`, `step`, `in`).
- **Nesting.** Code nests at most 256 levels; a list type at most 4 lists deep.

## Files and items

```ebnf
file         = { import | item } ;
import       = 'import' name '.' Name [ 'as' Name ] NL ;           (* D6, X1 *)
item         = prefixes ( component | block | item_kind | brush | gizmo | struct
             | enum | trait | extend | data_kind | amount | type_alias | function
             | constant ) ;
deprecated   = 'deprecated' '(' text_lit ')' ;                     (* X6: its line or the one before *)
prefixes     = { deprecated | mark } ;
mark         = '@' name [ '(' { any token except ')' } ')' ] ;     (* an interface's; P0234 in a script *)
constant     = ( 'pub' | 'internal' )? 'let' name [ ':' type ] '=' expr NL ;  (* D4 *)
(* `pub` or `internal` on a constant or a function at the top of a file is read, and   *)
(* refused by the checker (P0419): neither is offered to other mods yet.              *)

component    = 'pub'? 'client'? 'component' Name traits? '{' { member } '}' ;
block        = 'pub'? 'block' Name traits? '{' { member } '}' ;
item_kind    = 'pub'? 'item' Name traits? '{' { member } '}' ;     (* O6 *)
brush        = 'pub'? 'brush' Name '{' { member } '}' ;
gizmo        = 'gizmo' 'for' type '{' { member } '}' ;
traits       = ':' Name { ',' Name } ;

struct       = 'pub'? 'unique'? 'struct' Name traits? [ 'was' Name { ',' Name } ]
               '{' { field | function } '}' ;                       (* unique: A6 *)
field        = deprecated? 'any'? name ':' type [ '=' expr ] ( ',' | NL ) ;
                                         (* A4; any: a one-of list of refs, Q39 *)
enum         = 'pub'? 'enum' Name '{' { case ( ',' | NL ) } '}' ;
case         = name [ '(' params ')' ] ;
trait        = 'pub'? 'trait' Name '{' { deprecated? ( function | event ) } '}' ;
extend       = 'extend' Name { '.' Name } traits? '{' { function } '}' ;
data_kind    = 'pub'? 'data' Name 'in' text_lit NL ;
amount       = 'pub'? 'amount' Name NL ;
type_alias   = 'pub'? 'type' Name '=' type NL ;                     (* F6, F12 *)
```

The checker says which members each item takes: a block has no `var` (its state is its
properties) and no `on tick`; a brush has settings, `on stroke` and `fn cell`; a gizmo has
`on draw`; a trait's functions may have no body (the offerer writes it) or a default.

## Members

```ebnf
member       = prefixes ( setting | state | needs | event | function | handler | upgrade ) ;

setting      = 'pub'? 'let' name [ ':' type ] [ '=' expr ] [ 'was' name { ',' name } ] NL ;
state        = 'pub'? sync? 'var' name [ ':' type ] [ '=' expr ] [ 'was' name { ',' name } ] NL ;
sync         = 'sync' [ '(' name ')' ] ;                          (* owner, viewers *)
needs        = 'needs' name ':' type NL ;
event        = 'pub'? sync? 'event' name [ '(' params ')' ] NL ;
upgrade      = 'upgrade' '(' name ')' block ;

function     = ( 'pub' | 'internal' )? 'fn' name '(' params? ')' [ '->' type ] [ 'fails' type ]
               [ 'acts' ] ( block | '=>' expr NL | NL ) ;
(* `internal`: a keyword only before `fn`; every component of the mod calls it, no    *)
(* other mod does, and the published surface names it only.                            *)
params       = param { ',' param } [ ',' ] ;
param        = [ 'sum' ] name [ name ] ':' [ '..' ] type [ '=' expr ] ;
(* `for length: time`: a label that is a reserved word, then the name the body reads. *)
(* `..T`: any number of arguments, given bare, as a list. `sum`: a raise the engine    *)
(* merges within a tick (an enum case's field). A body-less function is a trait's.     *)

handler      = 'predicted'? 'on' trigger block ;
trigger      = 'every' '~'? expr [ ',' 'chance' ':' expr ]        (* timers *)
             | 'request' name [ '(' params ')' ]
             | name { '.' name } [ '(' ( param | expr ) { ',' ( param | expr ) } ')' ] ;
```

- A handler's values are matched by position; a type on one filters. A value written
  in place of a parameter names what the handler is for: `on press(@game:grapple)`.
- `predicted` goes only before `on press`, `on release` and `on entity.motion.ended`.
- A var's starting value is a literal. A setting without a value points at a placed thing.

## Statements

```ebnf
block        = '{' { statement } '}' ;
statement    = local | assign | if_stmt | mod_block | for | while
             | 'break' NL | 'continue' NL | return | fail | emit | defer | server
             | expr NL ;

local        = ( 'let' | 'var' ) name [ ':' type ] '=' expr NL ;
assign       = expr ( '=' | '+=' | '-=' | '*=' | '/=' ) expr NL ;
if_stmt      = 'if' ( 'let' name [ ':' type ] '=' expr | expr ) block
               [ 'else' ( if_stmt | block ) ] ;
mod_block    = 'if' 'mod' name block ;                             (* X5: `mod` is no keyword *)
for          = 'for' name [ ',' name | ':' type ] 'in' expr block ;  (* a type filters: M8 *)
while        = 'while' expr block ;
return       = 'return' [ expr ] NL ;
fail         = 'fail' expr NL ;
emit         = 'emit' name [ args ] NL ;
defer        = 'defer' block ;
server       = 'server' block ;
```

The checker says what a place is (a local `var`, a var of the component, `xs[i]`, `m[k]`,
`m[k, or: d]`, a block's property), that a `wait` stands only as a statement or as the
value of a `let`, an assignment or a `return`, and that `server` stands only in predicted
code.

## Expressions

From loosest to tightest; binary operators of one level group to the left:

| Level | Form |
|---|---|
| 0 | `x => e`, `(a, b) => e` (closures) |
| 1 | `a ?? b`, where `b` may be `return [e]`, `fail e`, `continue` or `break`; a bare `return` ends at a closing bracket too (`f(x ?? return)`) |
| 2 | `\|\|` |
| 3 | `&&` |
| 4 | `==` `!=` `<` `<=` `>` `>=` `in` (not chained: a second is an error) |
| 5 | `..` `until` `down_to` `step` |
| 6 | `+` `-` |
| 7 | `*` `/` `%` `div` |
| 8 | prefix `!`, `-`, `try`; `start` before a call; `wait …` |
| 9 | postfix: call `(…)`, member `.name`, optional member `?.name`, index `[…]` (glued) |

```ebnf
expr         = closure | binary ;
closure      = ( name | '(' name { ',' name } ')' ) '=>' expr ;
prefix       = 'try' prefix | 'start' postfix | wait | ( '!' | '-' ) prefix | postfix ;
wait         = 'wait' ( 'until' binary1 | 'first' '{' { race_arm } '}' | binary1 )
               [ ',' 'at_most' ':' binary1 ] ;
race_arm     = 'until'? expr '=>' ( expr | block ) ( ',' | NL ) ;
(* binary1: an expression of levels 2 to 9. A `??` after a wait, or after `try x`, *)
(* applies to what it gives: `wait arrow.landed ?? return`; `wait (x ?? y)` is the *)
(* other reading. The checker says what a plain `wait e` or a race arm waits for: *)
(* a time (`wait 7s`), an event (`wait door.opened`) or a call (`wait ring()`).    *)

postfix      = primary { args | '.' name [ '?' ] | '?.' name | '[' index_args ']' } ;
(* `.Name?`, glued: the component of that kind on the entity, or none (C2). *)
primary      = literal | name | '.' name | if_expr | match
             | '[' [ expr { ',' expr } ] ']'                        (* list *)
             | '[' ':' ']' | '[' expr ':' expr { ',' expr ':' expr } ']'   (* map *)
             | '(' expr ')' ;
literal      = int_lit | float_lit | quantity | clock | text_lit | asset | 'true' | 'false' ;
args         = '(' [ arg { ',' arg } ] ')' ;
arg          = [ name ':' ] expr ;
index_args   = arg { ',' arg } ;                                   (* m[k, or: 0] *)

if_expr      = 'if' expr block 'else' ( if_expr | block ) ;        (* each branch's last expression *)
match        = 'match' expr '{' { arm } '}' ;
arm          = pattern [ 'where' expr ] '=>' ( block | exit | expr ) ( ',' | NL ) ;
exit         = 'return' [ expr ] | 'fail' expr | 'continue' | 'break' ;
```

- `.name` alone is an enum case where the type is known; `.name(…)` one with values.
- A struct is built like a call, every field labelled: `Listing(seller: p, price)`; a bare
  name stands for the field of that name.
- A call's first argument is bare and the rest are labelled; the checker enforces it, and
  allows the first to carry its parameter's name.

## Patterns

```ebnf
pattern      = '.' name [ '(' case_value { ',' case_value } ')' ]   (* a case *)
             | name ':' type                                       (* a value of that type, named *)
             | Name 'with' Name { ',' Name }                       (* a type with components *)
             | '-'? ( int_lit | float_lit ) | text_lit             (* a literal *)
             | name ;                                              (* none, else, true, false, a type, a name *)
case_value   = [ name ':' ] ( '_' | name | pattern ) ;             (* by position; a label picks one *)
```

## Types

```ebnf
type         = [ 'ref' ] base [ '?' ] ;
base         = [ name '.' ] Name [ 'with' Name { ',' Name } ]      (* beltworks.Conveyor; Entity with Health *)
             | '[' type ']'                                        (* list *)
             | '[' type ':' type ']'                               (* map *)
             | range_type ;
range_type   = '-'? number '..' '-'? number [ 'step' number ] ;    (* a setting's slider: 0.0..0.2, 0..100 step 5 *)
```

- The built-in types are `int float bool string text time angle distance speed rate
  Moment TimeOfDay Entity Player Task`; the host's types come from its prelude; the rest
  are the mod's and its dependencies'.
- `ref T` is a data field naming a record of `T` by its id. A range type is a setting's or
  an option's only.
- `Entity? with Counter` is an error that says where the `?` goes (`Entity with Counter?`).
- A `with` list ends before a comma followed by what starts a parameter (`name:` or `label
  name:`): `fn chill(target: Entity with Effects, for length: time)` has two parameters.
- `type` is a keyword only at the start of a top-level line followed by a name; `where` in
  a type alias is an error (a value filter goes on a match arm or in an `if`).

## Data files

Data files (`.ron`) aren't Patina; the compiler reads them as RON (a comment or the inside
of a string is never data) and checks them against the scripts:

- a file in a data kind's folder (`pub data Chapter in "quests/"`) is a record of that
  struct: `Name( field: value, … )` or `( field: value, … )`; a trait-typed field takes
  `StructName(…)`; a `ref` field an id;
- a brain file's `Script("name")` names code of the creature's own components
  (`Script("Magpie.shininess")` when two have it), of a world component
  (`Script("world.Name.member")`), or of another mod (`Script("mod:name")`);
- a screen's bindings name a component and a var (`me/game:quest_progress.open`).

## Decided, not in the grammar yet

None today: every construct decided in [decisions.md](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/decisions.md) is in the grammar
above.

## Open

- **Number literals:** hexadecimal, exponents and character literals.
- **Strings:** multi-line literals.
- **Generics:** only the host's types are generic, and a parameter whose type is a trait
  takes any struct offering it; whether creators write generic functions or structs.
- **Tests:** a way to write tests in Patina (`test "…" { }`).
