//! Tables. A table with one column or with tables inside is page layout, not data.

use super::Mode;
use super::blocks::{Writer, join};
use super::budget::Budget;
use super::dom::{Element, Node};
use super::inline::Marks;

const MAX_COLUMNS: usize = 64;

struct Cell<'a> {
    element: &'a Element,
    span: usize,
}

pub(super) fn table(writer: &mut Writer, element: &Element, marks: &Marks) {
    writer.flush(false);
    let mut rows = Vec::new();
    collect_rows(writer, element, marks, &mut rows);
    let width = rows
        .iter()
        .map(|row| row.iter().map(|c| c.span).sum::<usize>())
        .max()
        .unwrap_or(0)
        .min(MAX_COLUMNS);
    let nested = rows.iter().flatten().any(|c| has_table(c.element));
    if width < 2 || nested {
        for cell in rows.iter().flatten() {
            writer.nodes(&cell.element.children, &marks.apply(cell.element));
            writer.flush(false);
        }
        return;
    }
    let mut lines = Vec::new();
    for row in &rows {
        let row = cells(writer.mode, writer.budget, row, marks);
        if row.iter().all(String::is_empty) {
            continue;
        }
        // Delimiters and padding; many short rows of a wide table add up.
        let columns = match writer.mode {
            Mode::Plain => row.len(),
            Mode::Markdown => width * 3,
        };
        if !writer.budget.charge(columns) {
            break;
        }
        lines.push(row);
    }
    let text = match writer.mode {
        Mode::Plain => {
            let lines: Vec<String> = lines.iter().map(|row| row.join("\t")).collect();
            lines.join("\n")
        }
        Mode::Markdown => markdown(lines, width),
    };
    writer.push(text, true);
}

/// Rows of this table; other content, such as a caption, is written before it.
fn collect_rows<'a>(
    writer: &mut Writer,
    element: &'a Element,
    marks: &Marks,
    rows: &mut Vec<Vec<Cell<'a>>>,
) {
    for child in &element.children {
        match child {
            Node::Element(e) if e.style.hidden || matches!(e.name.as_str(), "col" | "colgroup") => {
            }
            Node::Element(e) if e.name == "tr" => {
                let mut row = Vec::new();
                for node in &e.children {
                    match cell(node) {
                        Some(cell) => row.push(cell),
                        None => stray(writer, node, marks),
                    }
                }
                rows.push(row);
            }
            Node::Element(e) if matches!(e.name.as_str(), "thead" | "tbody" | "tfoot") => {
                collect_rows(writer, e, marks, rows);
            }
            node => stray(writer, node, marks),
        }
    }
}

/// Content outside any cell is written before the table, as browsers do.
fn stray(writer: &mut Writer, node: &Node, marks: &Marks) {
    if !matches!(node, Node::Text(text) if text.trim().is_empty()) {
        writer.nodes(std::slice::from_ref(node), marks);
        writer.flush(true);
    }
}

fn cell(node: &Node) -> Option<Cell<'_>> {
    match node {
        Node::Element(element) if matches!(element.name.as_str(), "td" | "th") => Some(Cell {
            element,
            span: (element.number.unwrap_or(1) as usize).clamp(1, MAX_COLUMNS),
        }),
        _ => None,
    }
}

fn has_table(element: &Element) -> bool {
    element.children.iter().any(|child| match child {
        Node::Element(e) => e.name == "table" || (e.block && has_table(e)),
        Node::Text(_) => false,
    })
}

/// One line of text per column.
fn cells(mode: Mode, budget: &Budget, row: &[Cell<'_>], marks: &Marks) -> Vec<String> {
    let mut out = Vec::new();
    for cell in row {
        let mut content = Writer::new(mode, budget);
        content.nodes(&cell.element.children, &marks.apply(cell.element));
        let text = join(&content.finish())
            .replace("\\\n", " ")
            .split(['\n', '\t'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        out.push(match mode {
            Mode::Markdown if budget.charge(text.matches('|').count()) => text.replace('|', "\\|"),
            Mode::Markdown => String::new(),
            Mode::Plain => text,
        });
        out.resize((out.len() + cell.span - 1).min(MAX_COLUMNS), String::new());
        if out.len() >= MAX_COLUMNS {
            break;
        }
    }
    out
}

/// A GitHub table; the first row is the header.
fn markdown(rows: Vec<Vec<String>>, width: usize) -> String {
    let mut lines = Vec::new();
    for (index, mut row) in rows.into_iter().enumerate() {
        row.resize(width, String::new());
        lines.push(format!("| {} |", row.join(" | ")));
        if index == 0 {
            lines.push(format!("|{}", " --- |".repeat(width)));
        }
    }
    lines.join("\n")
}
