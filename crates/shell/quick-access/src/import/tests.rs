use super::*;

fn resolved(pins: Vec<Pin>) -> Vec<Item> {
    items(
        pins,
        |target| match target {
            ShellTarget::App(id) if id != "Gone" => Some(format!("Name of {id}")),
            ShellTarget::File(path) if path.ends_with("Ledger.lnk") => Some("Ledger".to_owned()),
            _ => None,
        },
        |name| (name == "ALLUSERSPROFILE").then(|| r"C:\ProgramData".to_owned()),
        |name| (name == "ProgramData").then(|| r"C:\ProgramData".to_owned()),
    )
}

#[test]
fn pins_get_their_shell_names_and_stored_paths_in_order() {
    let found = resolved(vec![
        Pin::Link(r"%ALLUSERSPROFILE%\Start\Ledger.lnk".into()),
        Pin::App("Contoso.Mail".into()),
    ]);
    let got: Vec<_> = found
        .iter()
        .map(|item| (item.display_name().to_owned(), item.target.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "Ledger".to_owned(),
                Target::File(r"%ProgramData%\Start\Ledger.lnk".into())
            ),
            (
                "Name of Contoso.Mail".to_owned(),
                Target::App("Contoso.Mail".into())
            ),
        ]
    );
}

#[test]
fn what_is_gone_is_left_out() {
    let found = resolved(vec![
        Pin::App("Gone".into()),
        Pin::Link(r"%NOWHERE%\a.lnk".into()),
        Pin::Link(r"C:\Removed.lnk".into()),
    ]);
    assert!(found.is_empty());
}
