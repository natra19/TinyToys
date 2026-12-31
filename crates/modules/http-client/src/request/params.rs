//! The Params table and the URL: the URL holds the checked rows, `params` the unchecked ones.
//! Rows are the text of the URL as written; only what is typed into a cell is encoded.

use tt_http::model::{Request, Row};

/// A URL split around its query. The query is without `?`; the fragment keeps its `#`. A
/// variable name holds none of `?#&=`, so `{{name}}` needs no care here.
fn split(url: &str) -> (&str, Option<&str>, &str) {
    let (head, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    match head.split_once('?') {
        Some((head, query)) => (head, Some(query), fragment),
        None => (head, None, fragment),
    }
}

fn segments(url: &str) -> Vec<String> {
    split(url)
        .1
        .map(|query| query.split('&').map(str::to_owned).collect())
        .unwrap_or_default()
}

fn join(url: &str, segments: &[String]) -> String {
    let (head, _, fragment) = split(url);
    if segments.is_empty() {
        format!("{head}{fragment}")
    } else {
        format!("{head}?{}{fragment}", segments.join("&"))
    }
}

fn row_of(segment: &str) -> Row {
    let (name, value) = segment.split_once('=').unwrap_or((segment, ""));
    Row {
        name: name.to_owned(),
        value: value.to_owned(),
        enabled: true,
    }
}

/// Typed `&` and `#` would end the parameter, and `=` would end a name.
fn encoded(text: &str, name: bool) -> String {
    let text = text.replace('&', "%26").replace('#', "%23");
    if name { text.replace('=', "%3D") } else { text }
}

fn segment_of(name: &str, value: &str) -> String {
    let name = encoded(name, true);
    if value.is_empty() {
        name
    } else {
        format!("{name}={}", encoded(value, false))
    }
}

/// The table: checked rows in the order of the URL, then the unchecked ones.
pub(crate) fn rows(request: &Request) -> Vec<Row> {
    let mut rows: Vec<Row> = segments(&request.url).iter().map(|s| row_of(s)).collect();
    rows.extend(request.params.iter().cloned());
    rows
}

/// Writes the name or value of the table's row `index`; an index past the end adds a row.
pub(crate) fn edit(request: &mut Request, index: usize, name: Option<&str>, value: Option<&str>) {
    let mut checked = segments(&request.url);
    let old = rows(request).get(index).cloned();
    let was = old.as_ref().map_or(("", ""), |r| (&r.name, &r.value));
    let new_name = name.unwrap_or(was.0).to_owned();
    let new_value = value.unwrap_or(was.1).to_owned();
    if index < checked.len() {
        checked[index] = segment_of(&new_name, &new_value);
    } else if let Some(row) = request.params.get_mut(index - checked.len()) {
        (row.name, row.value) = (new_name, new_value);
        return;
    } else {
        checked.push(segment_of(&new_name, &new_value));
    }
    request.url = join(&request.url, &checked);
}

pub(crate) fn toggle(request: &mut Request, index: usize) {
    let mut checked = segments(&request.url);
    if index < checked.len() {
        let mut row = row_of(&checked.remove(index));
        row.enabled = false;
        request.params.insert(0, row);
    } else if index - checked.len() < request.params.len() {
        let row = request.params.remove(index - checked.len());
        checked.push(segment_of(&row.name, &row.value));
    }
    request.url = join(&request.url, &checked);
}

pub(crate) fn remove(request: &mut Request, index: usize) {
    let mut checked = segments(&request.url);
    if index < checked.len() {
        checked.remove(index);
        request.url = join(&request.url, &checked);
    } else if index - checked.len() < request.params.len() {
        request.params.remove(index - checked.len());
    }
}
