//! One test per rule and per choice of the formatter's spec (`specs/tools-fmt.md`):
//! input, and the output expected. Every output is checked to be formatted already.

use patina_syntax::format::{FormatError, format};

/// Format `src` and check the result is `want`, and formats to itself.
#[track_caller]
fn fmt(src: &str, want: &str) {
    let got = format(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert_eq!(got, want, "\n--- got ---\n{got}--- want ---\n{want}");
    let again = format(&got).unwrap_or_else(|e| panic!("second pass: {e}\n{got}"));
    assert_eq!(again, got, "a second pass changes it");
}

/// `body` as the statements of a handler, indented one level in.
fn in_handler(body: &str) -> String {
    let mut s = String::from("component C {\n    on use() {\n");
    for line in body.lines() {
        if line.is_empty() {
            s.push('\n');
        } else {
            s.push_str("        ");
            s.push_str(line);
            s.push('\n');
        }
    }
    s.push_str("    }\n}\n");
    s
}

#[track_caller]
fn same(src: &str) {
    fmt(src, src);
}

// ---- R1: three or more labelled arguments, in their author's form --------------------
// Decided by the owner, 2026-11-21: within the width, on one line or one argument per
// line as written; past it, one per line.

#[test]
fn r1_two_labels_stay_on_their_line() {
    same(&in_handler("pivot.turn(axis, to: target, over: duration)"));
}

#[test]
fn r1_three_labels_on_one_line_stay_there() {
    same(&in_handler(
        "pivot.turn(axis, to: target, over: duration, ease: easing)",
    ));
    // The owner's `grapple.pta:17`: 92 characters with its indentation.
    same(&in_handler(
        "entity.motion.pull(toward: hit.point, speed: speed, until: .released(@game:grapple))",
    ));
}

#[test]
fn r1_one_per_line_stays_with_a_trailing_comma() {
    // The owner's `hinge.pta:20`.
    same(&in_handler(
        "pivot.turn(\n    axis,\n    to: target,\n    over: duration,\n    ease: easing,\n)",
    ));
    fmt(
        &in_handler(
            "pivot.turn(\n    axis,\n    to: target,\n    over: duration,\n    ease: easing\n)",
        ),
        &in_handler(
            "pivot.turn(\n    axis,\n    to: target,\n    over: duration,\n    ease: easing,\n)",
        ),
    );
}

/// How the formatter reads the author's form: one argument per line once any argument
/// or the `)` starts a line of its own, a line break after the `(` included.
#[test]
fn r1_a_line_break_after_the_paren_means_one_per_line() {
    fmt(
        &in_handler("f(\n    a: 1, b: 2, c: 3)"),
        &in_handler("f(\n    a: 1,\n    b: 2,\n    c: 3,\n)"),
    );
}

#[test]
fn r1_a_call_half_broken_is_broken_all_the_way() {
    fmt(
        &in_handler("f(a: 1,\n    b: 2, c: 3)"),
        &in_handler("f(\n    a: 1,\n    b: 2,\n    c: 3,\n)"),
    );
    fmt(
        &in_handler("f(a: 1, b: 2, c: 3\n)"),
        &in_handler("f(\n    a: 1,\n    b: 2,\n    c: 3,\n)"),
    );
}

/// `f(alpha: x…, beta: 2, gamma: 3)` in a handler, `n` x's: 37 + n characters of code.
fn wide(n: usize) -> String {
    format!("f(alpha: {}, beta: 2, gamma: 3)", "x".repeat(n))
}

#[test]
fn r1_past_the_width_goes_one_per_line() {
    // 100 characters: at the width, it stays.
    same(&in_handler(&wide(63)));
    // 101: past it.
    fmt(
        &in_handler(&wide(64)),
        &in_handler(&format!(
            "f(\n    alpha: {},\n    beta: 2,\n    gamma: 3,\n)",
            "x".repeat(64)
        )),
    );
}

#[test]
fn r1_the_comment_ending_a_line_is_no_part_of_its_width() {
    same(&in_handler(&format!(
        "{}  // a comment that takes the line well past the width",
        wide(63)
    )));
}

#[test]
fn r1_fewer_labels_are_never_wrapped() {
    same(&in_handler(&format!(
        "f(alpha: {}, beta: 2, 3)",
        "x".repeat(80)
    )));
}

#[test]
fn r1_the_outermost_call_breaks_first() {
    // Broken, the outer call leaves the inner one within the width.
    let long = "y".repeat(40);
    fmt(
        &in_handler(&format!(
            "wrap(first: 1, second: inner(a: 1, b: 2, c: 3), third: {long}, fourth: 4)"
        )),
        &in_handler(&format!(
            "wrap(\n    first: 1,\n    second: inner(a: 1, b: 2, c: 3),\n    third: {long},\n    fourth: 4,\n)"
        )),
    );
    // Still past it on its own line, the inner one breaks too.
    let longer = "z".repeat(80);
    fmt(
        &in_handler(&format!(
            "wrap(first: 1, second: inner(a: {longer}, b: 2, c: 3), third: 3)"
        )),
        &in_handler(&format!(
            "wrap(\n    first: 1,\n    second: inner(\n        a: {longer},\n        b: 2,\n        c: 3,\n    ),\n    third: 3,\n)"
        )),
    );
}

#[test]
fn r1_of_two_calls_on_a_line_past_the_width_the_first_breaks() {
    let long = "w".repeat(30);
    fmt(
        &in_handler(&format!(
            "let n = f(a: {long}, b: 2, c: 3) + g(a: {long}, b: 2, c: 3)"
        )),
        &in_handler(&format!(
            "let n = f(\n    a: {long},\n    b: 2,\n    c: 3,\n) + g(a: {long}, b: 2, c: 3)"
        )),
    );
}

#[test]
fn r1_inside_a_one_line_block_the_block_opens_up() {
    fmt(
        &in_handler(&format!("if ready {{ {} }}", wide(60))),
        &in_handler(&format!(
            "if ready {{\n    f(\n        alpha: {},\n        beta: 2,\n        gamma: 3,\n    )\n}}",
            "x".repeat(60)
        )),
    );
}

#[test]
fn r1_emit_and_case_values_count_as_calls() {
    same(&in_handler("emit moved(a, b: 1, c: 2, d: 3)"));
    fmt(
        &in_handler("emit moved(\n    a, b: 1, c: 2, d: 3)"),
        &in_handler("emit moved(\n    a,\n    b: 1,\n    c: 2,\n    d: 3,\n)"),
    );
    same(&in_handler("x = .item(i, count: 3, at: p, by: q)"));
    fmt(
        &in_handler("x = .item(i,\n    count: 3, at: p, by: q)"),
        &in_handler("x = .item(\n    i,\n    count: 3,\n    at: p,\n    by: q,\n)"),
    );
}

#[test]
fn c1_a_struct_literal_s_shorthand_is_no_label() {
    same(&in_handler(
        "listings[id] = Listing(seller: player, item, price, ends_at: t)",
    ));
    // As the owner wrote it in auction_house.pta: their line breaks stay.
    same(&in_handler(
        "listings[id] = Listing(\n    seller: player,\n    item,\n    price,\n    ends_at: t,\n)",
    ));
}

#[test]
fn c2_an_index_is_no_call() {
    same(&in_handler("x = scores[team, or: 0, a: 1, b: 2]"));
}

#[test]
fn r1_keeps_the_end_of_line_comment_on_the_last_line() {
    fmt(
        "component C {\n    let shape = Shape(w: 1,\n        h: 2, d: 3)   // the box's size\n}\n",
        "component C {\n    let shape = Shape(\n        w: 1,\n        h: 2,\n        d: 3,\n    )  // the box's size\n}\n",
    );
}

// ---- R2: match arrows line up ----------------------------------------------------------

#[test]
fn r2_arrows_line_up() {
    fmt(
        &in_handler(
            "match phase {\n    .waiting => go()\n    .countdown => wait_more()\n    else => {}\n}",
        ),
        &in_handler(
            "match phase {\n    .waiting   => go()\n    .countdown => wait_more()\n    else       => {}\n}",
        ),
    );
}

#[test]
fn r2_extra_padding_is_taken_out() {
    fmt(
        &in_handler("match phase {\n    .a          => go()\n    .bb       => stop()\n}"),
        &in_handler("match phase {\n    .a  => go()\n    .bb => stop()\n}"),
    );
}

#[test]
fn r2_a_one_line_match_is_spaced_plainly() {
    fmt(
        &in_handler("let n = match p { .a   => 1, .bb => 2 }"),
        &in_handler("let n = match p { .a => 1, .bb => 2 }"),
    );
}

#[test]
fn c12_one_table_across_blank_lines_and_comments() {
    fmt(
        &in_handler("match p {\n    .a => 1\n\n    // the long one\n    .longer => 2\n}"),
        &in_handler("match p {\n    .a      => 1\n\n    // the long one\n    .longer => 2\n}"),
    );
}

#[test]
fn r2_each_match_is_its_own_table() {
    fmt(
        &in_handler(
            "match p {\n    .a => match q {\n        .long_one => 1\n        .b => 2\n    }\n    .bb => 3\n}",
        ),
        &in_handler(
            "match p {\n    .a  => match q {\n        .long_one => 1\n        .b        => 2\n    }\n    .bb => 3\n}",
        ),
    );
}

#[test]
fn c9_wait_first_arms_line_up() {
    fmt(
        &in_handler("let w = wait first {\n    hold() => 2\n    60s => 3\n}"),
        &in_handler("let w = wait first {\n    hold() => 2\n    60s    => 3\n}"),
    );
}

// R2's runs, decided by the owner, 2026-11-21: a much wider arm breaks the alignment,
// as gofmt does. Two arms next to each other both at most 20 wide align; otherwise an
// arm 2.5 times the run's width (or a 2.5th of it) starts a run.

#[test]
fn r2_a_much_wider_arm_starts_a_new_run() {
    // The owner's question: `.wall`, a long `where` arm, then `else => {}`.
    fmt(
        &in_handler(
            "match hit {\n    .wall => stop()\n    .creature(c) where c.Stats.element == Element.stone => hurt(c)\n    else => {}\n}",
        ),
        &in_handler(
            "match hit {\n    .wall => stop()\n    .creature(c) where c.Stats.element == Element.stone => hurt(c)\n    else => {}\n}",
        ),
    );
    // Padding written by hand is taken out.
    fmt(
        &in_handler(
            "match hit {\n    .wall                                               => stop()\n    .creature(c) where c.Stats.element == Element.stone => hurt(c)\n    else                                                => {}\n}",
        ),
        &in_handler(
            "match hit {\n    .wall => stop()\n    .creature(c) where c.Stats.element == Element.stone => hurt(c)\n    else => {}\n}",
        ),
    );
}

#[test]
fn r2_the_owner_s_where_arms_keep_else_close() {
    // `tasks.pta`: 43 and 40 wide over `else`.
    same(&in_handler(
        "match what {\n    .picked_up(kind, amount) where kind == item => amount\n    else => 0\n}",
    ));
    same(&in_handler(
        "match what {\n    .killed(victim) where victim == creature => 1\n    else => 0\n}",
    ));
}

#[test]
fn r2_arms_after_a_wide_one_align_among_themselves() {
    fmt(
        &in_handler(
            "match x {\n    foe: Critter where foe.Stats.element == Element.stone => 40\n    foe: Critter => 10\n    else => 0\n}",
        ),
        &in_handler(
            "match x {\n    foe: Critter where foe.Stats.element == Element.stone => 40\n    foe: Critter => 10\n    else         => 0\n}",
        ),
    );
}

#[test]
fn r2_patterns_up_to_twenty_wide_always_align() {
    // The decided F2 fragment: 19 wide over `none` and `else`.
    same(&in_handler(
        "match hit {\n    Player              => a()\n    Entity with Effects => b()\n    none                => c()\n    else                => d()\n}",
    ));
    // 20 and 4 align; 21 and 4 (more than 2.5 times) don't.
    let p20 = format!(".{}", "a".repeat(19));
    same(&in_handler(&format!(
        "match x {{\n    {p20} => 1\n    else{} => 0\n}}",
        " ".repeat(16)
    )));
    let p21 = format!(".{}", "a".repeat(20));
    same(&in_handler(&format!(
        "match x {{\n    {p21} => 1\n    else => 0\n}}"
    )));
}

#[test]
fn r2_a_wider_arm_within_the_ratio_joins_the_run() {
    // 30 wide after 22: 1.4 times, one run.
    let (a, b) = (
        format!(".{}", "a".repeat(21)),
        format!(".{}", "b".repeat(29)),
    );
    fmt(
        &in_handler(&format!("match x {{\n    {a} => 1\n    {b} => 2\n}}")),
        &in_handler(&format!(
            "match x {{\n    {a}{} => 1\n    {b} => 2\n}}",
            " ".repeat(8)
        )),
    );
}

// ---- R3: braces on every arm once one needs them ------------------------------------

#[test]
fn r3_one_arm_with_statements_braces_them_all() {
    fmt(
        &in_handler(
            "match p {\n    .a => go()\n    .bb => {\n        let n = 1\n        stop(n)\n    }\n    else => return\n}",
        ),
        &in_handler(
            "match p {\n    .a   => { go() }\n    .bb  => {\n        let n = 1\n        stop(n)\n    }\n    else => { return }\n}",
        ),
    );
}

#[test]
fn c4_an_empty_block_needs_no_braces_elsewhere() {
    same(&in_handler(
        "match p {\n    .a   => go()\n    else => {}\n}",
    ));
}

#[test]
fn c4_one_expression_in_braces_needs_none_elsewhere() {
    same(&in_handler(
        "match p {\n    .a   => { go() }\n    else => stop()\n}",
    ));
}

#[test]
fn c5_an_if_with_else_stays_bare() {
    // Braced, it would be a statement and stop giving the arm's value.
    fmt(
        &in_handler(
            "let n = match p {\n    .a => if c { 1 } else { 2 }\n    .b => {\n        log()\n        3\n    }\n}",
        ),
        &in_handler(
            "let n = match p {\n    .a => if c { 1 } else { 2 }\n    .b => {\n        log()\n        3\n    }\n}",
        ),
    );
}

#[test]
fn c5_an_if_without_else_is_braced() {
    fmt(
        &in_handler(
            "match p {\n    .a => if c { go() }\n    .b => {\n        let n = 1\n        stop(n)\n    }\n}",
        ),
        &in_handler(
            "match p {\n    .a => { if c { go() } }\n    .b => {\n        let n = 1\n        stop(n)\n    }\n}",
        ),
    );
}

#[test]
fn r3_an_arm_s_comment_stays_at_its_line_end() {
    fmt(
        &in_handler(
            "match p {\n    .a => go()   // the usual\n    .b => {\n        let n = 1\n        stop(n)\n    }\n}",
        ),
        &in_handler(
            "match p {\n    .a => { go() }  // the usual\n    .b => {\n        let n = 1\n        stop(n)\n    }\n}",
        ),
    );
}

#[test]
fn r3_an_arm_on_its_own_line_is_braced_around_it() {
    fmt(
        &in_handler(
            "match p {\n    .a =>\n        go()\n    .b => {\n        let n = 1\n        stop(n)\n    }\n}",
        ),
        &in_handler(
            "match p {\n    .a => {\n        go()\n    }\n    .b => {\n        let n = 1\n        stop(n)\n    }\n}",
        ),
    );
}

// ---- R4: indentation ------------------------------------------------------------------

#[test]
fn r4_four_spaces_a_level() {
    fmt(
        "component C {\n  let a = 1\n        on use() {\n   if a > 0 {\n  go()\n }\n  }\n}\n",
        "component C {\n    let a = 1\n    on use() {\n        if a > 0 {\n            go()\n        }\n    }\n}\n",
    );
}

#[test]
fn r4_a_chain_goes_one_level_in() {
    fmt(
        &in_handler("handle.arc(around: p)\n.drag(sets: angle)\n        .snap(to: 15deg)"),
        &in_handler("handle.arc(around: p)\n    .drag(sets: angle)\n    .snap(to: 15deg)"),
    );
}

#[test]
fn r4_a_line_after_an_operator_goes_one_level_in() {
    fmt(
        &in_handler("let ok = ready &&\nnear &&\n  awake"),
        &in_handler("let ok = ready &&\n    near &&\n    awake"),
    );
    fmt(
        &in_handler("let x = a\n?? b"),
        &in_handler("let x = a\n    ?? b"),
    );
}

#[test]
fn r4_brackets_opened_on_one_line_indent_once() {
    same(&in_handler("go(match p {\n    .a => 1\n    .b => 2\n})"));
    same(&in_handler("f(g(\n    a,\n))"));
}

#[test]
fn r4_a_bracket_opened_on_a_continued_line() {
    same(&in_handler(
        "let x = a\n    .pick(match p {\n        .a => 1\n    })\n    .count",
    ));
}

#[test]
fn c11_comment_lines_take_the_level_of_the_code_among_them() {
    fmt(
        &in_handler("if a {\ngo()\n// then nothing\n}\n      // after"),
        &in_handler("if a {\n    go()\n    // then nothing\n}\n// after"),
    );
}

// ---- R5, C3: end-of-line comments ---------------------------------------------------------

#[test]
fn r5_a_comment_keeps_its_column() {
    same("component C {\n    let hill: Zone               // click the hill\n    let n = 2\n}\n");
}

#[test]
fn c3_a_group_moves_together_when_code_reaches_it() {
    // Different columns: each comment keeps its own.
    fmt(
        "component C {\n    let a = 1     // one\n    let b    =    2 // two\n}\n",
        "component C {\n    let a = 1     // one\n    let b = 2       // two\n}\n",
    );
    // Formatted already: the group stays.
    same("component C {\n    let aa = 1  // one\n    let b = 2   // two\n}\n");
    // A group whose longest code now reaches the column moves as one.
    fmt(
        "component C {\n  let aa=1    // one\n  let b = 2   // two\n}\n",
        "component C {\n    let aa = 1  // one\n    let b = 2   // two\n}\n",
    );
    fmt(
        "component C {\nlet a_long_name = 1  // one\nlet b = 2            // two\n}\n",
        "component C {\n    let a_long_name = 1  // one\n    let b = 2            // two\n}\n",
    );
    // A line without a comment between doesn't end the group.
    fmt(
        "component C {\nlet a_long_name = 1  // one\nlet c = 3\nlet b = 2            // two\n}\n",
        "component C {\n    let a_long_name = 1  // one\n    let c = 3\n    let b = 2            // two\n}\n",
    );
}

#[test]
fn c3_a_blank_line_ends_a_group() {
    fmt(
        "component C {\nlet a_long_name = 1  // one\n\nlet b = 2            // two\n}\n",
        "component C {\n    let a_long_name = 1  // one\n\n    let b = 2        // two\n}\n",
    );
}

#[test]
fn c3_at_least_two_spaces_before_a_comment() {
    fmt(
        "component C {\n    let a = 1 // one\n}\n",
        "component C {\n    let a = 1  // one\n}\n",
    );
}

#[test]
fn c11_a_comment_s_words_are_kept() {
    same("//no space\n///  doc\ncomponent C {\n    let a = 1  //tight\n}\n");
    fmt(
        "// trailing spaces   \ncomponent C {}\n",
        "// trailing spaces\ncomponent C {}\n",
    );
}

// ---- R6: spacing within a line -----------------------------------------------------------

/// An asset's path takes `.name`, so a member of an asset keeps its space: touching,
/// the two would read as one longer asset (found porting a real mod).
#[test]
fn r6_a_member_of_an_asset_keeps_its_space() {
    same(
        "component A {
    fn y() -> Asset {
        return @test:horde_walker .name
    }
}
",
    );
    fmt(
        &in_handler("let n = @base:key   .name"),
        &in_handler("let n = @base:key .name"),
    );
    // A chain broken before the dot stays so.
    same(&in_handler(
        "let n = @base:key
    .name",
    ));
    same(&in_handler("let n = (@base:key).name"));
    same(&in_handler("let n = @base:key.name"));
}

#[test]
fn r6_spacing() {
    fmt(
        &in_handler("let x=a+b*-c"),
        &in_handler("let x = a + b * -c"),
    );
    fmt(&in_handler("f ( a ,b )"), &in_handler("f(a, b)"));
    fmt(&in_handler("x . y ?. z"), &in_handler("x.y?.z"));
    fmt(
        &in_handler("let l = [ 1,2 ]"),
        &in_handler("let l = [1, 2]"),
    );
    fmt(&in_handler("let m = [ : ]"), &in_handler("let m = [:]"));
    fmt(
        &in_handler("let m = [1 :\"a\", 2: \"b\"]"),
        &in_handler("let m = [1: \"a\", 2: \"b\"]"),
    );
    fmt(&in_handler("if a {return}"), &in_handler("if a { return }"));
    fmt(&in_handler("while a { }"), &in_handler("while a {}"));
    fmt(
        &in_handler("for n in 0 .. 5 { go(n) }"),
        &in_handler("for n in 0..5 { go(n) }"),
    );
    fmt(
        &in_handler("go(to : b, ! x, - y)"),
        &in_handler("go(to: b, !x, -y)"),
    );
    fmt(
        &in_handler("x = listings[ id ]"),
        &in_handler("x = listings[id]"),
    );
    fmt(&in_handler("x = a?? b"), &in_handler("x = a ?? b"));
    fmt(
        &in_handler("x = a div 2 % 3"),
        &in_handler("x = a div 2 % 3"),
    );
    fmt(
        &in_handler("x = foes.max_by(foe=>foe.y)"),
        &in_handler("x = foes.max_by(foe => foe.y)"),
    );
    fmt(
        &in_handler("x = l.sort((a,b)=>a<b)"),
        &in_handler("x = l.sort((a, b) => a < b)"),
    );
    fmt(&in_handler("set( .up )"), &in_handler("set(.up)"));
    fmt(
        &in_handler("if let t : Entity with Effects = f() { go() }"),
        &in_handler("if let t: Entity with Effects = f() { go() }"),
    );
}

#[test]
fn r6_declarations() {
    fmt(
        "component C{\n    sync ( owner ) var balance : Coins ?=none\n    needs hinge:Hinge\n    pub fn spend ( amount:int )->bool fails NotEnough=>true\n    on use ( player:Player ){ }\n    on every ~ 8min { }\n}\n",
        "component C {\n    sync(owner) var balance: Coins? = none\n    needs hinge: Hinge\n    pub fn spend(amount: int) -> bool fails NotEnough => true\n    on use(player: Player) {}\n    on every ~8min {}\n}\n",
    );
    fmt(
        "enum Phase{waiting,countdown ,too_poor( need:int )}\nstruct Pull : Motion{ toward:[int:Vec3] }\n",
        "enum Phase { waiting, countdown, too_poor(need: int) }\nstruct Pull: Motion { toward: [int: Vec3] }\n",
    );
    fmt(
        "extend beltworks . Conveyor : Freezable {\n}\n",
        "extend beltworks.Conveyor: Freezable {\n}\n",
    );
}

#[test]
fn r6_patterns() {
    // The `where` arm, 2.5 times the two above it, is a run of its own (R2).
    fmt(
        &in_handler(
            "match x {\n    . too_poor ( need ) => 1\n    kind : Item => 2\n    .item(k , count : _) where k==a => 3\n}",
        ),
        &in_handler(
            "match x {\n    .too_poor(need) => 1\n    kind: Item      => 2\n    .item(k, count: _) where k == a => 3\n}",
        ),
    );
}

// ---- R7, R8: blank lines, trailing spaces, line ends -----------------------------------

#[test]
fn r7_blank_lines() {
    fmt(
        "\n\n// head\n\n\ncomponent C {\n\n    let a = 1\n\n\n    let b = 2\n\n}\n\n\n",
        "// head\n\ncomponent C {\n    let a = 1\n\n    let b = 2\n}\n",
    );
}

#[test]
fn r8_trailing_spaces_and_the_last_line_end() {
    fmt(
        "component C {   \n    let a = 1\t\n}",
        "component C {\n    let a = 1\n}\n",
    );
}

#[test]
fn c10_line_ends_and_a_byte_order_mark_are_kept() {
    fmt(
        "component C {\r\n  let a = 1\r\n}\r\n",
        "component C {\r\n    let a = 1\r\n}\r\n",
    );
    fmt(
        "\u{feff}component C {\n  let a = 1\n}\n",
        "\u{feff}component C {\n    let a = 1\n}\n",
    );
}

#[test]
fn an_empty_file_stays_empty() {
    fmt("", "");
    fmt("\n\n", "");
    fmt("// only this\n", "// only this\n");
}

// ---- C6, C7, C8 -----------------------------------------------------------------------

#[test]
fn c6_trailing_commas_follow_the_closing_bracket() {
    fmt(&in_handler("f(a, b,)"), &in_handler("f(a, b)"));
    fmt(
        &in_handler("f(\n    a,\n    b\n)"),
        &in_handler("f(\n    a,\n    b,\n)"),
    );
    fmt(
        &in_handler("let l = [\n    1,\n    2\n]"),
        &in_handler("let l = [\n    1,\n    2,\n]"),
    );
    fmt(
        "component C {\n    fn f(\n        a: int,\n        b: int\n    ) {}\n}\n",
        "component C {\n    fn f(\n        a: int,\n        b: int,\n    ) {}\n}\n",
    );
    // A comment at the end of the last item's line stays after the comma.
    fmt(
        &in_handler("f(\n    a,\n    b   // the last\n)"),
        &in_handler("f(\n    a,\n    b,  // the last\n)"),
    );
    // Enums keep theirs.
    same("enum E { a, b, }\nenum F {\n    a\n    b\n}\n");
}

#[test]
fn c7_a_block_spanning_lines_opens_up() {
    fmt(
        &in_handler("if a { go()\n    stop() }"),
        &in_handler("if a {\n    go()\n    stop()\n}"),
    );
    fmt(
        &in_handler("match p { .a => 1\n    .b => 2 }"),
        &in_handler("match p {\n    .a => 1\n    .b => 2\n}"),
    );
}

#[test]
fn c8_semicolons_stay() {
    fmt(
        &in_handler("if a { spread() ;return }"),
        &in_handler("if a { spread(); return }"),
    );
}

#[test]
fn line_breaks_are_kept() {
    same(&in_handler("let a = 1\nlet b = 2"));
    same(&in_handler("if a { go() } else { stop() }"));
    same(&in_handler("f(a,\n    b)"));
}

// ---- The promises -------------------------------------------------------------------------

#[test]
fn malformed_input_is_left_with_its_error() {
    let e = format("component C {\n    on use() {\n        let = 5\n    }\n}\n").unwrap_err();
    match e {
        FormatError::Syntax { line, col, .. } => assert_eq!((line, col), (3, 13)),
        other => panic!("{other:?}"),
    }
    // A declaration with no name. (A word the parser doesn't know, `widget Scatter
    // { }`, is a host's declaration by its shape, and formats as one.)
    assert!(format("struct {\n}\n").is_err());
}

#[test]
fn a_setting_s_tooltip_survives() {
    let src = "component C {\n    let hill: Zone   // click the hill\n    let size = Box(w: 1, h: 2, d: 3)   // how big\n}\n";
    let out = format(src).unwrap();
    // Each comment still follows its setting's last word on that word's line.
    assert!(
        out.contains("let hill: Zone   // click the hill\n"),
        "{out}"
    );
    assert!(
        out.contains("let size = Box(w: 1, h: 2, d: 3)   // how big\n"),
        "{out}"
    );
    // A call R1 breaks one argument per line: the comment follows its `)`.
    let src = "component C {\n    let size = Box(w: 1,\n        h: 2, d: 3)   // how big\n}\n";
    let out = format(src).unwrap();
    assert!(out.contains("    )  // how big\n"), "{out}");
}

#[test]
fn the_owner_s_style_is_left_alone() {
    same(
        "// King of the hill.\n\nenum Phase { waiting, countdown, playing, results }\n\ncomponent KingOfTheHill {\n    let hill: Zone               // click the hill in the viewport to set it\n    needs score: Scoreboard      // base library: points per team, on the HUD\n    sync var phase = Phase.waiting\n    var rounds: Task? = none     // the rounds while they run\n\n    on player_joined(player: Player) {\n        match phase {\n            .waiting   => if world.players.count >= min_players { rounds = start run_rounds() }\n            .countdown => player.tell(\"A round is about to start.\")\n            .playing   => sides.balance()             // puts them on the smaller side\n            .results   => player.tell(\"The next round starts soon.\")\n        }\n    }\n\n    fn count_for(seller: Player) -> int => listings.values.count(listing => listing.seller == seller)\n}\n",
    );
}

#[test]
fn the_meaning_check_ignores_only_what_the_rules_change() {
    use patina_syntax::format::same_meaning;
    let h = |body: &str| in_handler(body);
    // What the rules change.
    assert!(same_meaning(&h("a()\nb()"), &h("a();   b()")));
    assert!(same_meaning(&h("f(a, b)"), &h("f(\n    a,\n    b,\n)")));
    assert!(same_meaning(
        &h("match p {\n    .a => go()\n}"),
        &h("match p {\n    .a => { go() }\n}")
    ));
    assert!(same_meaning(
        &h("match p {\n    .a => if c { go() }\n}"),
        &h("match p {\n    .a => { if c { go() } }\n}")
    ));
    assert!(same_meaning(&h("if a { go() }"), &h("if a {\n    go()\n}")));
    // What they must not.
    assert!(!same_meaning(&h("f(a)"), &h("f(b)")));
    assert!(!same_meaning(&h("x = a\n-b"), &h("x = a - b")));
    assert!(!same_meaning(
        &h("let n = match p {\n    .a => if c { 1 } else { 2 }\n}"),
        &h("let n = match p {\n    .a => { if c { 1 } else { 2 } }\n}"),
    ));
    assert!(!same_meaning(&h("// note\ngo()"), &h("go()  // note")));
    assert!(!same_meaning(&h("go()  // a"), &h("go()  // b")));
    assert!(!same_meaning(
        &h("go()  // a\nstop()"),
        &h("go()\nstop()  // a")
    ));
}

// ---- lang-core-1's syntax: each new form formats, and formats to itself ----------------

#[test]
fn core1_literal_patterns_line_up_and_a_negative_one_stays_whole() {
    fmt(
        &in_handler(
            "let name = match n {\n    0=>\"none\"\n    - 1   => \"below\"\n    10 => \"ten\"\n    else => \"some\"\n}",
        ),
        &in_handler(
            "let name = match n {\n    0    => \"none\"\n    -1   => \"below\"\n    10   => \"ten\"\n    else => \"some\"\n}",
        ),
    );
    same(&in_handler(
        "match dir {\n    \"north\" => go(0)\n    \"south\" => go(2)\n    else    => {}\n}",
    ));
}

#[test]
fn core1_nested_patterns_are_spaced_like_values() {
    fmt(
        &in_handler(
            "match hit {\n    .shot( .fast ,_ ) => 1\n    .shot(kind:.slow, count : 1) => 2\n    .shot(_, count: -2) => 3\n    else => 0\n}",
        ),
        &in_handler(
            "match hit {\n    .shot(.fast, _)              => 1\n    .shot(kind: .slow, count: 1) => 2\n    .shot(_, count: -2)          => 3\n    else                         => 0\n}",
        ),
    );
}

#[test]
fn core1_a_guard_sits_between_the_pattern_and_its_arrow() {
    // `else`, a fifth of the arms above it, keeps its arrow close (R2's runs).
    fmt(
        &in_handler(
            "match t {\n    .waiting(n) where n>3 => 1\n    .waiting(n)   =>n\n    found:Entity where found.alive => 2\n    else => 0\n}",
        ),
        &in_handler(
            "match t {\n    .waiting(n) where n > 3         => 1\n    .waiting(n)                     => n\n    found: Entity where found.alive => 2\n    else => 0\n}",
        ),
    );
}

#[test]
fn core1_none_and_a_type_with_its_components_are_patterns_too() {
    fmt(
        &in_handler("match found {\n    none => 0\n    Entity  with  Effects => 1\n    else=>2\n}"),
        &in_handler(
            "match found {\n    none                => 0\n    Entity with Effects => 1\n    else                => 2\n}",
        ),
    );
}

#[test]
fn core1_ranges_with_until_down_to_step_and_in() {
    fmt(
        &in_handler(
            "for i in 0   until n { f(i) }\nfor i in 10 down_to 1  step 2 { f(i) }\nfor i in 0 .. 100 step 10 { f(i) }\nif wave in 15..20 { boss() }\nlet r = 1s .. 3s\nlet d = random(in:0 until 6)",
        ),
        &in_handler(
            "for i in 0 until n { f(i) }\nfor i in 10 down_to 1 step 2 { f(i) }\nfor i in 0..100 step 10 { f(i) }\nif wave in 15..20 { boss() }\nlet r = 1s..3s\nlet d = random(in: 0 until 6)",
        ),
    );
}

#[test]
fn core1_a_parameter_of_any_number_of_values() {
    let wrap = |sig: &str| format!("component C {{\n    fn {sig} -> int => 0\n}}\n");
    fmt(&wrap("total(values:..int)"), &wrap("total(values: ..int)"));
    fmt(
        &wrap("total(base : int, values: .. int)"),
        &wrap("total(base: int, values: ..int)"),
    );
    same(&wrap("total(values: ..int)"));
    // A range after an argument's label is no such parameter.
    same(&in_handler("let n = clamp(x, in: 1..8)"));
}

#[test]
fn core1_closures_kept_in_a_let() {
    same(&in_handler(
        "let double = n => n * 2\nlet ns = values.map(double)",
    ));
}

// ---- the strings of the standard library (C02) ----------------------------------------

/// A string's operations are member reads and calls the formatter already knew: read
/// as values (`length`, `trimmed`, the cases), called with a string or a count, and
/// `split`'s label spaced as any label.
#[test]
fn c02_a_strings_operations_are_spaced_as_members_and_calls() {
    fmt(
        &in_handler(
            "let n = name . length\nlet t = s.trimmed.lowercased\nif key.ends_with( \"/seeds\" ) { f() }\nlet parts = key.split(by:\"/\")\nlet two = name.first(2)+name.last( 1 )\nif let rest = key.before(\"x\") { f() }",
        ),
        &in_handler(
            "let n = name.length\nlet t = s.trimmed.lowercased\nif key.ends_with(\"/seeds\") { f() }\nlet parts = key.split(by: \"/\")\nlet two = name.first(2) + name.last(1)\nif let rest = key.before(\"x\") { f() }",
        ),
    );
    same(&in_handler(
        "for p in key.split(by: \"/\") { n += p.length }\nlet up = key.last(5).uppercased\nif key.contains(\"harvest\") && !key.starts_with(\"x\") { f() }",
    ));
}

/// Rung 16's syntax [E1, E6]: a brush and a gizmo are spaced as a unit is; a range
/// as a setting's type touches its ends, a minus touches its number, `step` is spaced.
#[test]
fn a_brush_a_gizmo_and_range_settings_format() {
    let messy = "brush  Tilt{\n    let tilt:- 1.0 .. 1.0=0.0\n    let turn : 0deg ..360deg   step 15deg = 90deg\n    let size: 1..8 step 1 = 3\n\n\n    fn cell(at: BlockPos ,now: Block)->Block? {\n        return none\n    }\n}\n\ngizmo   for Hinge {\n    on draw( selected: bool ) {\n        draw.label(\"{open_angle}\" , at: pivot.position)\n    }\n}\n";
    let want = "brush Tilt {\n    let tilt: -1.0..1.0 = 0.0\n    let turn: 0deg..360deg step 15deg = 90deg\n    let size: 1..8 step 1 = 3\n\n    fn cell(at: BlockPos, now: Block) -> Block? {\n        return none\n    }\n}\n\ngizmo for Hinge {\n    on draw(selected: bool) {\n        draw.label(\"{open_angle}\", at: pivot.position)\n    }\n}\n";
    assert_eq!(format(messy).unwrap(), want);
    assert_eq!(format(want).unwrap(), want);
}

/// lang-core-2's values [T3, A5]: a list and a map written out, an empty one, an item
/// by its place and a change by it, a map's default, and the list changes, spaced as
/// any call and index are.
#[test]
fn lists_and_maps_written_out_format() {
    fmt(
        &in_handler(
            "var xs : [int] = [ 5,8 ,12 ]\nvar m: [string: int] = [ \"a\" :1, \"b\": 2 ]\nvar e: [int: int] = [ : ]\nvar none_yet: [int] = [ ]\nxs[ 0 ] = 3\nm[ \"a\" , or: 0 ] += 1\nxs.insert( 4 , at: 0 )\nlet y = xs.remove( at :0 )\nlet s = xs.sort_by( x => -x ).map( x => x * 2 )",
        ),
        &in_handler(
            "var xs: [int] = [5, 8, 12]\nvar m: [string: int] = [\"a\": 1, \"b\": 2]\nvar e: [int: int] = [:]\nvar none_yet: [int] = []\nxs[0] = 3\nm[\"a\", or: 0] += 1\nxs.insert(4, at: 0)\nlet y = xs.remove(at: 0)\nlet s = xs.sort_by(x => -x).map(x => x * 2)",
        ),
    );
}

/// Rung 18's gizmo as built [E5]: a direction is a leading-dot name (`.up`), and
/// `handle.arc`'s five labelled arguments stay as written, one per line or (as the
/// example writes them) on one line (R1, the owner's decision of 2026-11-21). The
/// example's own file is formatted by the Manifold host's tests, beside it.
#[test]
fn a_gizmos_handle_and_directions_format() {
    same(
        "gizmo for Hinge {\n    on draw(selected: bool) {\n        let at = pivot.position\n        handle.arc(\n            around: at,\n            axis: .up,\n            from: 0deg,\n            to: open_angle,\n            radius: 1m,\n        ).drag(sets: open_angle, snap: 15deg)\n        if selected {\n            draw.label(\"{open_angle}\", at: at + 1.2m * .up)\n        }\n    }\n}\n",
    );
}

/// blocks-1's names [B1, B3, B6, B7]: a block's events and their values, a block read
/// `as:` a type and its property, and the new world calls, spaced as any handler,
/// call and member are.
#[test]
fn a_blocks_events_and_world_calls_format() {
    fmt(
        "block Watcher{\n    on placed( by:Player? ) {\n        block.seen = 1\n    }\n\n    on neighbour_changed(at:BlockPos,was:Block ,now:Block, by: Player?) {\n        if let bloom = world.block_at( at,as:@m:bloom ) {\n            if bloom.stage==0 { block.seen = 3 }\n        }\n        if world.can_edit(at , by:by) {\n            world.break_block( at, drops:false ) ?? return\n        }\n    }\n\n    on broken {\n        world.drop( ItemStack.mint(@m:petal, count: 1, reason: \"broken\"),at:block.position )\n    }\n}\n",
        "block Watcher {\n    on placed(by: Player?) {\n        block.seen = 1\n    }\n\n    on neighbour_changed(at: BlockPos, was: Block, now: Block, by: Player?) {\n        if let bloom = world.block_at(at, as: @m:bloom) {\n            if bloom.stage == 0 { block.seen = 3 }\n        }\n        if world.can_edit(at, by: by) {\n            world.break_block(at, drops: false) ?? return\n        }\n    }\n\n    on broken {\n        world.drop(ItemStack.mint(@m:petal, count: 1, reason: \"broken\"), at: block.position)\n    }\n}\n",
    );
}

/// creatures-1's names [H6, H7]: a brain's events heard through the need, a member
/// set (`host set`, as the prelude declares one), memories of a list and a tick.
#[test]
fn a_brains_events_members_and_host_set_format() {
    fmt(
        "component Magpie {\n    needs brain:Brain\n\n    on brain.activity_changed(from:Activity? ,to: Activity?) {\n        if to==@game:steal { brain.keep_awake=true }\n    }\n\n    on brain.target_changed( from: Entity?, to: Entity? ) {\n        brain.remember(@game:flock , value:[ entity ])\n        brain.remember( @game:seen, value: 2s )\n    }\n}\n",
        "component Magpie {\n    needs brain: Brain\n\n    on brain.activity_changed(from: Activity?, to: Activity?) {\n        if to == @game:steal { brain.keep_awake = true }\n    }\n\n    on brain.target_changed(from: Entity?, to: Entity?) {\n        brain.remember(@game:flock, value: [entity])\n        brain.remember(@game:seen, value: 2s)\n    }\n}\n",
    );
    fmt(
        "host  set Brain.keep_awake : bool=\"Brain.keep_awake\"\nhost type Activity: asset( activity )\n",
        "host set Brain.keep_awake: bool = \"Brain.keep_awake\"\nhost type Activity: asset(activity)\n",
    );
}

/// Batch H's names [P5, P6, C5, A7, H6; items-screens-1, reach-1, creatures-1b]: a
/// screen opened and its close heard, an engine damage, a brain's style set, and client
/// code's words, colours, camera, particles and requests, spaced as any call, member and
/// handler are; three labels written on one line stay there within the width (R1).
#[test]
fn screens_damage_styles_and_client_looks_format() {
    fmt(
        "component Stall {\n    sync var closes = 0\n\n    on use(by:Player) {\n        by.open_screen( @m:stall,on:entity )\n        entity.damage(2.0, kind:@m:fire,by:by)\n        brain.style=none\n    }\n\n    on screen_closed( player:Player,screen:Screen ) { closes+=1 }\n\n    on release(@m:read,held:time) {\n        let p=entity.position\n        if let h=world.trace(from:p,to:p+10m * .down) { closes=0 }\n    }\n}\n",
        "component Stall {\n    sync var closes = 0\n\n    on use(by: Player) {\n        by.open_screen(@m:stall, on: entity)\n        entity.damage(2.0, kind: @m:fire, by: by)\n        brain.style = none\n    }\n\n    on screen_closed(player: Player, screen: Screen) { closes += 1 }\n\n    on release(@m:read, held: time) {\n        let p = entity.position\n        if let h = world.trace(from: p, to: p + 10m * .down) { closes = 0 }\n    }\n}\n",
    );
    fmt(
        "client component Hud{\n    on frame {\n        draw.text( \"hi\",at:camera.position,colour:.rgb(255,200 ,0, alpha:0.5),on_top:true )\n        camera.shake( strength:2deg, for:0.5s )\n        entity.play_particles(@m:sparks , at:camera.position+camera.forward*2m)\n        requests.send( Shop.buy,n:1 )\n    }\n}\n",
        "client component Hud {\n    on frame {\n        draw.text(\"hi\", at: camera.position, colour: .rgb(255, 200, 0, alpha: 0.5), on_top: true)\n        camera.shake(strength: 2deg, for: 0.5s)\n        entity.play_particles(@m:sparks, at: camera.position + camera.forward * 2m)\n        requests.send(Shop.buy, n: 1)\n    }\n}\n",
    );
}

/// Batch J's syntax [A5, A6, B4, B7; lang-core-4, blocks-1b]: a map written out with
/// entries, a `unique struct` and `destroy()`, a block timer in ticks with a chance, and
/// `Loot.roll` as a loop's list, spaced as any literal, call and handler are.
#[test]
fn map_literals_unique_structs_ticks_and_loot_rolls_format() {
    fmt(
        "unique struct Ticket{\n    seat:int\n}\n\ncomponent Booth {\n    var held : [int: Ticket] = [ : ]\n\n    on use(by:Player) {\n        let names=[ 1:\"a\" , 2 : \"b\" ]\n        let t=Ticket( seat:3 )\n        t.destroy( )\n    }\n}\n\nblock Pinata {\n    on every 20t,chance:0.5 { block.stage=1 }\n\n    on broken {\n        for stack in Loot.roll( @m:pinata ) { world.drop( stack,at:block.position ) }\n    }\n}\n",
        "unique struct Ticket {\n    seat: int\n}\n\ncomponent Booth {\n    var held: [int: Ticket] = [:]\n\n    on use(by: Player) {\n        let names = [1: \"a\", 2: \"b\"]\n        let t = Ticket(seat: 3)\n        t.destroy()\n    }\n}\n\nblock Pinata {\n    on every 20t, chance: 0.5 { block.stage = 1 }\n\n    on broken {\n        for stack in Loot.roll(@m:pinata) { world.drop(stack, at: block.position) }\n    }\n}\n",
    );
}

/// items-1: an item formats as a unit does, and its merge rule keeps the space
/// before its dot (`merge.mean` would read as a member).
#[test]
fn an_item_and_its_merge_rules_format_as_written() {
    same(
        "item Lantern: Carried {\n    sync var fuel = 100.0 merge .mean\n    var lit = 0 was flame merge .keep\n\n    on equipped(slot: Slot) {\n        lit += 1\n    }\n}\n",
    );
    fmt(
        "item Lantern {\n    sync var fuel = 100.0   merge   .mean\n}\n",
        "item Lantern {\n    sync var fuel = 100.0 merge .mean\n}\n",
    );
}

// ---- crossmod-1 I: `deprecated("…")` -------------------------------------------------

#[test]
fn x6_deprecated_keeps_its_line_and_its_place() {
    same("deprecated(\"use `Lack`\") pub enum Short { empty }\n");
    same(
        "deprecated(\"use `Stock`\")\npub component Ledger {\n    deprecated(\"use `count`\") pub fn tally() -> int => 1\n}\n",
    );
    fmt(
        "deprecated( \"why\" )   pub enum Short { empty }\n",
        "deprecated(\"why\") pub enum Short { empty }\n",
    );
}

// ---- `internal fn` (the owner, 2026-11-21) ------------------------------------------

#[test]
fn internal_fn_keeps_its_place_and_is_spaced_as_pub() {
    same("component Happenings {\n    internal fn tell(n: int) => n\n}\n");
    fmt(
        "component Happenings {\n    internal   fn tell( n:int ) => n\n}\n",
        "component Happenings {\n    internal fn tell(n: int) => n\n}\n",
    );
}

#[test]
fn x5_if_mod_formats_as_an_if() {
    same(&in_handler(
        "if mod pumps {\n    uses += 1\n} else {\n    uses = 0\n}",
    ));
    fmt(
        &in_handler("if   mod  pumps{\n    uses += 1\n}"),
        &in_handler("if mod pumps {\n    uses += 1\n}"),
    );
}

/// Batch K: an `Area`, `wait world.fill`'s count and failure handled by `match` (its
/// arms' arrows lined up, the success arm's among them) and `??`, and a function's
/// parameter defaults, spaced as any call, arm and parameter.
#[test]
fn areas_fills_and_parameter_defaults_format() {
    fmt(
        "block Mason {\n    fn pave(far:BlockPos,times:int=1,for lasting:time=2s,note:string=\"\") {\n        let a=Area.box( far,to:block.position )\n        match wait world.fill( a,with:@m:grass ) {\n            n:int=>{ block.count=n }\n            .refused( reason )=>{ block.refused=true }\n            .conflict=>{ block.refused=true }\n        }\n        let n=wait world.fill(.box(far,to:far),with:@m:stone)??0\n    }\n}\n",
        "block Mason {\n    fn pave(far: BlockPos, times: int = 1, for lasting: time = 2s, note: string = \"\") {\n        let a = Area.box(far, to: block.position)\n        match wait world.fill(a, with: @m:grass) {\n            n: int           => { block.count = n }\n            .refused(reason) => { block.refused = true }\n            .conflict        => { block.refused = true }\n        }\n        let n = wait world.fill(.box(far, to: far), with: @m:stone) ?? 0\n    }\n}\n",
    );
}

/// client-team's syntax [P1, P6, M6]: client code's `on press`, a body's input read, and
/// a team's changes with a `match` on the join, spaced as any handler, call and arm are
/// (its arrows aligned, rule R2).
#[test]
fn client_presses_input_reads_and_team_changes_format() {
    fmt(
        "client component Scope {\n    var zooms=0\n\n    on press( @m:zoom ) { zooms+=1 }\n\n    on frame {\n        if me.input.held( @m:zoom ) { zooms+=0 }\n    }\n}\n\ncomponent Party {\n    on request shuffle(player:Player) {\n        let x=entity.input.value(@m:steer).x/1m\n        if let t=player.team( Party ) {\n            t.leave( player )\n            match t.join(player) {\n                .already_member=>{ }\n                else=>{}\n            }\n            t.disband( )\n        }\n    }\n}\n",
        "client component Scope {\n    var zooms = 0\n\n    on press(@m:zoom) { zooms += 1 }\n\n    on frame {\n        if me.input.held(@m:zoom) { zooms += 0 }\n    }\n}\n\ncomponent Party {\n    on request shuffle(player: Player) {\n        let x = entity.input.value(@m:steer).x / 1m\n        if let t = player.team(Party) {\n            t.leave(player)\n            match t.join(player) {\n                .already_member => {}\n                else            => {}\n            }\n            t.disband()\n        }\n    }\n}\n",
    );
}

// ---- versioning-1: `was` on an enum's case and on a struct ----------------------------

#[test]
fn was_on_a_case_and_a_struct_is_spaced_as_a_vars() {
    fmt(
        "enum Weather { clear, rain  was drizzle, storm was[ gale ,squall ] }\n\nstruct Plate:Shape   was Square,Tile {\n    side: int = 1\n}\n",
        "enum Weather { clear, rain was drizzle, storm was [gale, squall] }\n\nstruct Plate: Shape was Square, Tile {\n    side: int = 1\n}\n",
    );
    same("enum Log {\n    seen(sky: Weather, at: int) was spotted\n    nothing\n}\n");
    same("struct Gather was Collect {\n    count: int = 1\n}\n");
}

#[test]
fn x6_deprecated_on_a_field_and_a_trait_function_keeps_its_place() {
    same(
        "pub struct Crate {\n    deprecated(\"use `items`\")\n    count: int = 0\n    deprecated(\"why\") items: int = 0\n}\n",
    );
    same(
        "pub trait Freezable {\n    deprecated(\"use `chill`\") fn freeze(length: time) acts\n}\n",
    );
}
