//! The card collections' display (Yu-Gi-Oh! and Pokémon): a grid of
//! pictures (`partials/card_grid.html`, `static/css/tiles.css`), or a table
//! of the same cards ([`View`]).

/// One card in a picture grid. Every tile of a page has the same size and
/// the same lines, in the same places (empty ones keep their room): the
/// picture, the name (two lines), the other name, the print, the details,
/// then the condition, the tags and the value at the bottom.
#[derive(Debug, Default, Clone)]
pub struct CardTile {
    /// Its page; empty: no link (the public export has no card pages).
    pub href: String,
    /// The card's proportions, for its picture.
    pub shape: CardShape,
    /// Its picture; `None`: its name and print in its place.
    pub image: Option<String>,
    pub name: String,
    /// Its name in another language, empty when none: the English name of
    /// a French card, the French name of a Japanese one.
    pub other_name: String,
    /// Which print: `JUSH-FR040`, `30e Anniversaire · 016`.
    pub print: String,
    /// What this print is: `Ultra Rare`, `Illustration rare · Holo`.
    pub details: String,
    /// Its condition, `(code, label)`: `("NM", "Near Mint")`, shown as a
    /// coloured badge (`.status-badge`, card.css); `None` when not noted.
    pub condition: Option<(&'static str, &'static str)>,
    /// Badges: Full art, PSA 10, Sold.
    pub tags: Vec<String>,
    /// Its value (`12.50`, shown with €), empty when unknown.
    pub value: String,
    /// Faded: sold.
    pub faded: bool,
    /// A Yu-Gi-Oh! deck's card the collection lacks: red border and "Missing"
    /// badge on the picture, as in the deck builder.
    pub missing: bool,
    /// A Yu-Gi-Oh! card's status on a deck's ban list (`Banned`, `Limited`,
    /// `Semi-Limited`): a corner badge on the picture, as in the deck
    /// builder; `None` when unlimited or not asked.
    pub ban: Option<&'static str>,
    /// What the card lists search and filter on, in the browser
    /// (`static/js/card_filter.js`): `("rarity", "Ultra Rare")` gives
    /// `data-rarity`. Empty on the other pages.
    pub data: Vec<(&'static str, String)>,
}

/// The proportions of a collection's cards (their pictures are shown
/// whole, never cropped).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CardShape {
    /// 59 × 86 mm.
    #[default]
    YuGiOh,
    /// 63 × 88 mm.
    Pokemon,
}

impl CardTile {
    /// The ban badge's text: `X`, `1` or `2` copies allowed.
    pub fn ban_mark(&self) -> &'static str {
        match self.ban {
            Some("Banned") => "X",
            Some("Limited") => "1",
            Some("Semi-Limited") => "2",
            _ => "",
        }
    }
}

impl CardShape {
    /// The class of its tiles (`static/css/tiles.css`).
    pub fn class(self) -> &'static str {
        match self {
            CardShape::YuGiOh => "yugioh",
            CardShape::Pokemon => "pokemon",
        }
    }
}

/// `parts` that aren't empty, joined by ` · `.
pub fn dotted<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// How a list shows its cards: pictures (the default) or a table
/// (`?view=table`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Grid,
    Table,
}

impl View {
    /// From the `view` parameter: `table`, else the grid.
    pub fn from_param(view: Option<&str>) -> View {
        match view.map(str::trim) {
            Some("table") => View::Table,
            _ => View::Grid,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            View::Grid => "grid",
            View::Table => "table",
        }
    }

    pub fn is_table(self) -> bool {
        self == View::Table
    }

    /// The link to the other view's name: `Pictures` or `Table`.
    pub fn other_label(self) -> &'static str {
        match self {
            View::Grid => "Table",
            View::Table => "Pictures",
        }
    }

    /// The same list in the other view (`path?view=…`; the page's script
    /// adds the filters).
    pub fn other_href(self, path: &str) -> String {
        let other = match self {
            View::Grid => View::Table,
            View::Table => View::Grid,
        };
        format!("{path}?view={}", other.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_skips_the_empty_parts() {
        assert_eq!(
            dotted(["Ultra Rare", "", " Near Mint "]),
            "Ultra Rare · Near Mint"
        );
        assert_eq!(dotted(["", ""]), "");
    }

    #[test]
    fn views() {
        assert_eq!(View::from_param(None), View::Grid);
        assert_eq!(View::from_param(Some("table")), View::Table);
        assert_eq!(View::from_param(Some("grid")), View::Grid);
        assert_eq!(View::Grid.other_href("/cards"), "/cards?view=table");
        assert_eq!(View::Table.other_href("/pokemon"), "/pokemon?view=grid");
    }
}
