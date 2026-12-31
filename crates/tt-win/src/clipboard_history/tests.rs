use super::*;

#[test]
fn a_picture_without_text_is_an_image_even_with_html() {
    assert_eq!(classify(false, true, true), ItemKind::Image);
    assert_eq!(classify(false, true, false), ItemKind::Html);
    assert_eq!(classify(true, true, true), ItemKind::Html);
    assert_eq!(classify(true, false, false), ItemKind::Text);
    assert_eq!(classify(false, false, false), ItemKind::Other);
}

#[test]
fn html_without_text_gets_its_visible_text_as_preview() {
    let block = tt_core::convert::build_cf_html("<p>Xin <b>chào</b></p>");
    let block = String::from_utf8(block).expect("utf-8");
    assert_eq!(
        html_preview(&block).as_deref().map(str::trim),
        Some("Xin chào")
    );
    assert_eq!(html_preview("<img src=x>"), None);
}

#[test]
fn a_list_where_nothing_could_be_read_is_an_error() {
    let failed = || Err(HistoryError::Denied);
    assert!(matches!(
        readable([failed()].into_iter()),
        Err(HistoryError::Denied)
    ));
    assert!(readable(std::iter::empty()).is_ok_and(|list| list.is_empty()));
}
