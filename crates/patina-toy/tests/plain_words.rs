//! A message and its help speak to the reader's own code, in words a beginner knows:
//! the reader's names (`name.length`, `items.remove(at: 1)`), never a made-up one or
//! an internal note. Each test is one mistake from the beginners' track
//! (`docs/learn/`) or the error catalogue, and the whole of what the toy says of it.

/// The first diagnostic the build of `script` gives: its code, message and help.
fn first(script: &str) -> (String, String, String) {
    let Err(said) = patina_toy::build::build("game", &[("scripts/a.pta".into(), script.into())])
    else {
        panic!("builds:\n{script}");
    };
    let d = said.first().expect("a diagnostic");
    (
        d.code.to_string(),
        d.message.clone(),
        d.help.clone().unwrap_or_default(),
    )
}

fn says(script: &str, code: &str, message: &str, help: &str) {
    assert_eq!(
        first(script),
        (code.to_string(), message.to_string(), help.to_string()),
        "\n{script}"
    );
}

#[test]
fn a_bool_in_text_asks_for_words() {
    says(
        "actor Door {\n    var open = false\n\n    on tick {\n        print(\"Open: {open}\")\n    }\n}\n",
        "P0328",
        "text can't show `open`, which is a bool: choose words for it",
        "an `if` picks them, `if open { \"yes\" } else { \"no\" }`, in a `let` or right inside the `{…}`",
    );
}

#[test]
fn a_list_in_text_is_shown_item_by_item() {
    says(
        "actor Backpack {\n    var items: [string] = []\n\n    on start {\n        print(\"Packed: {items}\")\n    }\n}\n",
        "P0328",
        "text can't show `items`, which is a [string]",
        "show its items one at a time: `for item in items { … }`",
    );
}

#[test]
fn a_maybe_in_text_says_what_shows_for_none() {
    says(
        "actor Lookout {\n    var best: int? = none\n\n    on start {\n        print(\"Best: {best}\")\n    }\n}\n",
        "P0328",
        "text can't show `best`, which is an int?",
        "say what to show when it is `none`: `best ?? …`",
    );
}

#[test]
fn remove_and_insert_show_the_label_on_the_readers_list() {
    let list = |line: &str| {
        format!(
            "actor Backpack {{\n    var items: [string] = [\"map\", \"rope\"]\n\n    on start {{\n        {line}\n    }}\n}}\n"
        )
    };
    says(
        &list("items.remove(1)"),
        "P0206",
        "`remove` takes the item's place, labelled `at:`: `items.remove(at: 1)`",
        "",
    );
    says(
        &list("items.insert(\"apple\", 0)"),
        "P0206",
        "`insert` takes the item, then its place labelled `at:`: `items.insert(\"apple\", at: 0)`",
        "",
    );
}

#[test]
fn a_saved_var_the_store_cant_keep_says_what_it_keeps() {
    says(
        "actor Waiter {\n    saved var job: Task? = none\n}\n",
        "P0987",
        "`Waiter.job` is marked `saved`, and this host's store can't keep a `Task?`: it keeps numbers, quantities, bools, strings and enums, and structs, optionals, lists and maps of them",
        "save a plain value that stands for it instead (a number or a name), and work `job` out from it when the script starts; or don't mark `job` `saved`",
    );
}

#[test]
fn a_starting_value_says_what_is_written_out() {
    says(
        "actor Torch {\n    let fuel = 60s\n    var left = fuel\n}\n",
        "P0409",
        "`left` must start at a value written out, such as a number, a string, `true`, `[]` or `none`",
        "start it at a plain value, and set it in `on start`: `left = fuel`",
    );
    says(
        "struct Pet {\n    name: string\n}\n\nactor Shelter {\n    var pet = Pet(name: \"Rex\")\n}\n",
        "P0409",
        "`pet` must start at a value written out, such as a number, a string, `true`, `[]` or `none`",
        "start it as `none`, `var pet: Pet? = none`, and set it in `on start`: `pet = Pet(name: \"Rex\")`",
    );
}

#[test]
fn a_list_setting_of_strings_goes_in_a_var() {
    says(
        "actor Gate {\n    let names: [string] = [\"Ada\", \"Grace\"]\n}\n",
        "P0418",
        "a list in a `let` holds only numbers, bools, enum cases and assets (`@…`), and this one holds strings",
        "keep the list in a `var` instead, which can start with strings: `var names = […]`",
    );
}

#[test]
fn a_needless_fallback_is_named_as_written() {
    let vault = |line: &str| {
        format!(
            "actor Vault {{\n    var gold = 100\n\n    fn count() -> int {{\n        return gold\n    }}\n\n    on start {{\n        {line}\n        print(\"{{left}} gold left.\")\n    }}\n}}\n"
        )
    };
    says(
        &vault("let left = count() ?? 0"),
        "P0710",
        "`count()` always has a value, so `?? 0` is never used",
        "leave out `?? 0`: `count()` is enough",
    );
    says(
        &vault("let left = count() ?? return"),
        "P0710",
        "`count()` always has a value, so `?? return` never runs",
        "leave out `?? return`: `count()` is enough",
    );
}

#[test]
fn a_structs_field_is_changed_by_building_it_again() {
    says(
        "struct Prize {\n    coins: int\n}\n\nactor Chest {\n    on start {\n        var prize = Prize(coins: 1)\n        prize.coins = 10\n    }\n}\n",
        "P0310",
        "`prize.coins` can't be changed on its own: a struct is changed whole",
        "build a new `Prize` and assign it whole: `prize = Prize(coins: 10)`",
    );
    says(
        "struct Pet {\n    name: string\n    hunger: int = 0\n}\n\nactor Shelter {\n    var pets: [Pet] = []\n\n    on tick {\n        for pet in pets {\n            pet.hunger += 1\n        }\n    }\n}\n",
        "P0310",
        "`pet.hunger` can't be changed on its own: a struct is changed whole",
        "`pet` is a copy of an item of `pets`: loop over the places instead, `for i in 0 until pets.count`, and put a new `Pet` in each, `pets[i] = Pet(name: pet.name, hunger: pet.hunger + 1)`",
    );
}

#[test]
fn a_type_name_with_a_small_letter() {
    says(
        "actor hello {\n    on start {\n        print(\"Hello, world\")\n    }\n}\n",
        "P0401",
        "actor names are Capitalized: `hello`",
        "start it with a capital letter: only values, fields and functions start with a small one",
    );
}

#[test]
fn a_bare_case_names_its_enum() {
    says(
        "enum Mood { happy, hungry, asleep }\n\nactor Shelter {\n    var mood = .happy\n}\n",
        "P0209",
        "`.happy` doesn't say which enum it comes from",
        "name the enum in a starting value, `Mood.happy`; after that, `mood = .hungry` is enough",
    );
    says(
        "enum Mood { happy, hungry, asleep }\n\nactor Shelter {\n    let mood = .happy\n}\n",
        "P0209",
        "`.happy` doesn't say which enum it comes from",
        "write the enum's name before it: `Mood.happy`",
    );
    says(
        "enum Mood { happy, hungry, asleep }\n\nactor Shelter {\n    on start {\n        let m = .happy\n    }\n}\n",
        "P0209",
        "`.happy` doesn't say which enum it comes from",
        "write the enum's name before it: `Mood.happy`",
    );
}

#[test]
fn a_strings_member_is_said_on_the_readers_string() {
    says(
        "actor Greeter {\n    var name = \"Ada\"\n\n    on start {\n        print(\"{name.length()}\")\n    }\n}\n",
        "P0224",
        "`length` is read, not called",
        "write `name.length`, without `()`",
    );
}

#[test]
fn a_parameter_with_no_type_is_shown_with_one() {
    says(
        "actor Bakery {\n    var loaves = 0\n\n    fn bake_many(count) {\n        loaves += count\n    }\n}\n",
        "P0411",
        "`count` needs a type",
        "write the type of value it takes after a colon, such as `count: int`",
    );
}

#[test]
fn a_var_that_starts_empty_is_given_its_type() {
    // Guessed from what the code puts in it.
    says(
        "actor Lookout {\n    var best = none\n\n    on start {\n        best = 3\n    }\n}\n",
        "P0412",
        "`best` starts as `none`, so say what it holds otherwise",
        "give it a type: `var best: int? = none`",
    );
    says(
        "actor Backpack {\n    var items = []\n\n    on start {\n        items.add(\"rope\")\n    }\n}\n",
        "P0412",
        "`items` starts empty, so say what it holds",
        "give it a type: `var items: [string] = []`",
    );
    // Nothing to guess from: a placeholder the reader fills in.
    says(
        "actor Lookout {\n    var best = none\n}\n",
        "P0412",
        "`best` starts as `none`, so say what it holds otherwise",
        "give it a type, `var best: Type? = none`, with `Type` what it holds when it isn't `none`, such as `int`",
    );
}

#[test]
fn print_shows_the_readers_values_in_one_string() {
    says(
        "actor Greeter {\n    var name = \"Ada\"\n\n    on start {\n        print(name, \"is here\")\n    }\n}\n",
        "P0221",
        "`print` takes one string, with the values in it: `print(\"{name} is here\")`",
        "",
    );
}
