//! Hardware names as people say them.

/// Marks that only say who owns a name.
const MARKS: [&str; 9] = ["(R)", "(r)", "(TM)", "(tm)", "(C)", "(c)", "®", "™", "©"];
/// Company forms that add nothing to a maker's name.
const COMPANY: [&str; 9] = [
    "computer",
    "inc",
    "inc.",
    "corporation",
    "corp.",
    "co.",
    "co.,",
    "ltd",
    "ltd.",
];

/// A processor or adapter name without trademark signs and without the clock after `@`.
pub fn device(name: &str) -> String {
    let mut text = name.to_owned();
    for mark in MARKS {
        text = text.replace(mark, "");
    }
    let before_clock = text.split('@').next().unwrap_or_default();
    let mut words: Vec<&str> = before_clock.split_whitespace().collect();
    // `Core i7-9750H CPU @ 2.60GHz` ends in a word that says nothing
    if words.last() == Some(&"CPU") {
        words.pop();
    }
    words.join(" ")
}

/// The PC's maker and model as one title; `None` if neither is known.
pub fn pc(maker: Option<&str>, model: Option<&str>) -> Option<String> {
    let maker = maker.map(company).filter(|maker| !maker.is_empty());
    match (maker, model) {
        (Some(maker), Some(model)) => {
            // models often start with the maker: `ASUS TUF ...` by `ASUSTeK`
            let first = model.split_whitespace().next().unwrap_or_default();
            let named = !first.is_empty()
                && maker
                    .to_ascii_lowercase()
                    .starts_with(&first.to_ascii_lowercase());
            Some(if named {
                model.to_owned()
            } else {
                format!("{maker} {model}")
            })
        }
        (Some(maker), None) => Some(maker),
        (None, model) => model.map(str::to_owned),
    }
}

fn company(maker: &str) -> String {
    let mut words: Vec<&str> = maker.split_whitespace().collect();
    while words
        .last()
        .is_some_and(|word| COMPANY.contains(&word.to_ascii_lowercase().as_str()))
    {
        words.pop();
    }
    words.join(" ").trim_end_matches(',').to_owned()
}

#[cfg(test)]
mod tests;
