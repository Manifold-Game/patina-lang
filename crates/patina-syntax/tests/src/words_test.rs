use super::*;

#[test]
fn the_keywords_are_the_parsers_reserved_words() {
    for w in KEYWORDS {
        assert!(crate::is_reserved(w), "`{w}` is listed but not reserved");
    }
    for w in POSITIONAL.iter().chain(FUTURE) {
        assert!(
            !crate::is_reserved(w),
            "`{w}` is reserved but listed as a name"
        );
    }
}

#[test]
fn each_word_is_on_one_list_in_order() {
    for list in [CoreList::Keywords, CoreList::Positional, CoreList::Future] {
        let words = list.words();
        assert!(words.is_sorted(), "{list:?} is not in order");
        for w in words {
            assert_eq!(core_list(w), Some(list), "`{w}` is on two lists");
        }
    }
    assert_eq!(core_list("component"), None);
    assert_eq!(core_list("const"), Some(CoreList::Future));
}
