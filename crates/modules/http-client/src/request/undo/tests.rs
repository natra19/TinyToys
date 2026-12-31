use super::*;

fn typed(history: &mut History, texts: &[&str]) {
    for text in texts {
        history.note(text, true);
    }
}

#[test]
fn typed_letters_join_into_words_and_help_stays_its_own_step() {
    let mut history = History::new("");
    typed(&mut history, &["a", "ab", "ab ", "ab c"]);
    history.note("ab c{}", false);
    assert_eq!(history.undo(), Some(("ab c".into(), 4)));
    assert_eq!(history.undo(), Some(("ab".into(), 2)));
    assert_eq!(history.undo(), Some((String::new(), 0)));
    assert_eq!(history.undo(), None);
    assert_eq!(history.redo(), Some(("ab".into(), 2)));
    typed(&mut history, &["abz"]);
    assert_eq!(history.redo(), None);
}

#[test]
fn removed_letters_join_and_wider_text_comes_back_whole() {
    let mut history = History::new("héé!");
    typed(&mut history, &["hé!", "h!"]);
    assert_eq!(history.undo(), Some(("héé!".into(), 5)));
    history.note("h-é!", false);
    assert_eq!(history.undo(), Some(("héé!".into(), 3)));
    assert_eq!(history.redo(), Some(("h-é!".into(), 2)));
}
