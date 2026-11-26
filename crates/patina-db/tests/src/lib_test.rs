use super::*;

#[test]
fn a_line_table_of_a_stretch_agrees_with_the_files() {
    let text = "// é first\ncomponent C {\n    on use(by: Player) {\n        let s = \"é\"; n += 1\n    }\n}\n";
    let whole = LineIndex::new(text);
    let from = text.find("on use").unwrap() as u32;
    let to = text.rfind("    }").unwrap() as u32 + 5;
    let line = whole.line_col(from).line;
    let line_start = text[..from as usize].rfind('\n').unwrap() as u32 + 1;
    let table = line_table(line, line_start, &text[line_start as usize..to as usize]);
    for at in from..=to {
        if text.is_char_boundary(at as usize) {
            assert_eq!(table.line_col(at), whole.line_col(at), "at byte {at}");
        }
    }
    // The first line of a file has no filler lines before it.
    let first = line_table(1, 0, "on use");
    assert_eq!(first.line_col(3), LineIndex::new("on use").line_col(3));
}

#[test]
fn wait_sites_that_got_one_id_are_found() {
    use patina_ir::lower::WaitSite;
    let q = "Round.run";
    let site = |site: u32, name: &str, line: u32| WaitSite {
        function: 7,
        site,
        layout: 0,
        name: name.to_string(),
        function_name: q.to_string(),
        line,
    };
    let fine = [site(1, "wait 1s", 4), site(2, "wait 2s", 5)];
    assert_eq!(site_clashes(q, &fine), Vec::<String>::new());
    // The same site listed twice is one site.
    let twice = [site(1, "wait 1s", 4), site(1, "wait 1s", 4)];
    assert_eq!(site_clashes(q, &twice), Vec::<String>::new());
    let clash = [
        site(1, "wait 1s", 4),
        site(2, "wait 2s", 5),
        site(1, "wait until done", 9),
    ];
    assert_eq!(
        site_clashes(q, &clash),
        ["`wait 1s` on line 4 and `wait until done` on line 9 of `Round.run` got one id"]
    );
    // The function's start is a site like any other.
    let start = patina_ir::suspend::start_site_id(q);
    assert_eq!(
        site_clashes(q, &[site(start, "start", 3), site(start, "wait 1s", 4)]),
        ["`start` on line 3 and `wait 1s` on line 4 of `Round.run` got one id"]
    );
}

/// D64: two functions that wait and got one id were taken; the engine's
/// resume would take the first of the two.
#[test]
fn waiting_functions_that_got_one_id_are_found() {
    use patina_ir::lower::WaitSite;
    let site = |function: u32, name: &str| WaitSite {
        function,
        site: 1,
        layout: 0,
        name: "wait 1s".into(),
        function_name: name.to_string(),
        line: 4,
    };
    let mut seen = BTreeMap::new();
    assert_eq!(function_clash(&mut seen, &[site(7, "Round.run")]), None);
    assert_eq!(function_clash(&mut seen, &[site(8, "Round.end")]), None);
    assert_eq!(
        function_clash(&mut seen, &[]),
        None,
        "no sites, no function"
    );
    assert_eq!(
        function_clash(&mut seen, &[site(7, "Lobby.wait_for")]),
        Some("`Round.run` and `Lobby.wait_for` got one id".into())
    );
    // One function met again is no clash.
    assert_eq!(function_clash(&mut seen, &[site(8, "Round.end")]), None);
}

#[test]
fn a_cache_drops_what_no_recent_build_used() {
    let mut c: Cache<u32> = Cache::new();
    c.insert(1, Arc::new(10), 1);
    c.insert(2, Arc::new(20), 1);
    for build in 2..=KEPT_BUILDS + 1 {
        assert!(c.get(1, build).is_some());
        c.sweep(build);
    }
    assert!(c.get(1, KEPT_BUILDS + 1).is_some(), "used every build");
    assert!(c.get(2, KEPT_BUILDS + 1).is_none(), "unused for eight");
}

#[test]
fn keys_are_wide_and_tell_inputs_apart() {
    assert_ne!(key("a"), key("b"));
    assert_ne!(key(&("ab", "c")), key(&("a", "bc")));
    let k = key("a");
    assert_ne!((k >> 64) as u64, k as u64, "two halves, not one hash twice");
}
