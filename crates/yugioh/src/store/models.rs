//! Rows shared by several pages, with the display helpers the templates use.

use yugioh_domain::card::CardStatus;

use common::web::tiles::{CardShape, CardTile};

use crate::store::cards::SOLD_EXISTS;
use crate::store::db::Money;
use crate::store::valuation::{estimate, MARKET_PRICE};

/// A copy's picture: its printing's own (`card.picture`, from Yugipedia),
/// else ygoprodeck's picture of its card data; `None` without either.
/// One address per picture: the copies of a printing share it.
pub fn picture_url(picture: Option<&str>, card_data_id: Option<i64>) -> Option<String> {
    match picture {
        Some(file) => Some(format!(
            "/card-picture/{}",
            crate::store::yugipedia::file_name(file)
        )),
        None => card_data_id.map(|id| format!("/card-image/{id}")),
    }
}

/// A card as shown in lists.
#[derive(Debug, sqlx::FromRow)]
pub struct CardRow {
    pub id: i64,
    pub name: String,
    pub code: Option<String>,
    pub last_known_status: Option<String>,
    pub rarity: Option<String>,
    pub card_data_id: Option<i64>,
    /// Its printing's own picture (`card.picture`, a Yugipedia file).
    pub picture_file: Option<String>,
    /// The English name as ygoprodeck writes it ("Rainbow Bridge Bifrost").
    pub name_en: Option<String>,
    /// Its latest market price (`valuation::MARKET_PRICE`).
    pub market_price: Option<Money>,
    /// In a sale lot (`cards::SOLD_EXISTS`).
    pub is_sold: bool,
    /// Flagged "to sell" (`card.for_sale`); private: never shown in the public copy.
    pub for_sale: bool,
    /// Its card data's type ("Spell Card").
    pub card_type: Option<String>,
}

impl CardRow {
    /// The columns to select from `card` (a `format!` of `MARKET_PRICE`).
    pub fn columns() -> String {
        format!(
            "card.id, card.name, card.code, card.last_known_status, card.rarity, \
             card.card_data_id, card.picture AS picture_file, \
             (SELECT json_extract(card_data.json_data, '$.name') FROM card_data \
              WHERE card_data.id = card.card_data_id) AS name_en, \
             {MARKET_PRICE} AS market_price, {SOLD_EXISTS} AS is_sold, \
             card.for_sale, \
             (SELECT card_data.card_type FROM card_data \
              WHERE card_data.id = card.card_data_id) AS card_type"
        )
    }

    /// The 🏷 "to sell" badge: in the app only.
    pub fn shows_for_sale(&self) -> bool {
        self.for_sale && !common::export::public_copy()
    }

    /// Its picture's address ([`picture_url`]).
    pub fn picture(&self) -> Option<String> {
        picture_url(self.picture_file.as_deref(), self.card_data_id)
    }

    /// The card in a picture grid.
    pub fn tile(&self) -> CardTile {
        let mut tags = Vec::new();
        if self.is_sold {
            tags.push("Sold".to_string());
        }
        if self.shows_for_sale() {
            tags.push("🏷 To sell".to_string());
        }
        CardTile {
            href: format!("/cards/{}", self.id),
            shape: CardShape::YuGiOh,
            image: self.picture(),
            name: self.name.clone(),
            other_name: self.english_name().unwrap_or_default().to_string(),
            print: self.code.clone().unwrap_or_default(),
            details: self.rarity.clone().unwrap_or_default(),
            condition: self.status().map(|s| (s.code(), s.label())),
            tags,
            value: self.estimate().map(|e| e.to_string()).unwrap_or_default(),
            faded: self.is_sold,
            missing: false,
            ban: None,
            data: Vec::new(),
        }
    }

    /// What the card list searches and filters on (`card_filter.js`); the
    /// values are the filters' choices. "To sell" is private.
    pub fn filter_data(&self) -> Vec<(&'static str, String)> {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let mut data = vec![
            (
                "search",
                format!("{} {} {}", self.name, text(&self.name_en), text(&self.code)),
            ),
            ("status", text(&self.last_known_status)),
            ("rarity", text(&self.rarity)),
            ("card_type", text(&self.card_type)),
            ("sold", self.is_sold.to_string()),
        ];
        if self.shows_for_sale() {
            data.push(("for_sale", "1".to_string()));
        }
        data
    }

    /// Its estimated value: market price × condition and language factors.
    pub fn estimate(&self) -> Option<Money> {
        estimate(
            self.market_price,
            self.last_known_status.as_deref(),
            self.code.as_deref(),
        )
    }

    /// The English name, when it isn't the name already shown.
    pub fn english_name(&self) -> Option<&str> {
        other_name(&self.name, self.name_en.as_deref())
    }

    pub fn status(&self) -> Option<CardStatus> {
        self.last_known_status
            .as_deref()
            .and_then(CardStatus::from_code)
    }
}

/// `english` when it differs from `name` (ignoring case): a French card shows
/// its English name too, an English card doesn't repeat it.
pub fn other_name<'a>(name: &str, english: Option<&'a str>) -> Option<&'a str> {
    english.filter(|en| !en.eq_ignore_ascii_case(name.trim()))
}

/// A lot as shown in lists.
#[derive(Debug, sqlx::FromRow)]
pub struct LotRow {
    pub id: i64,
    pub lot_type: String,
    pub price: Money,
    /// Given back by the seller (`0.00` when nothing).
    pub refund: Money,
    pub buy_date: String,
    pub received_date: Option<String>,
    pub seller_id: Option<i64>,
    pub seller: Option<String>,
    pub shipment_file: Option<String>,
    pub card_count: i64,
    /// Estimated value of its cards still owned (purchase lots), filled by
    /// `valuation::fill_lot_estimates`.
    #[sqlx(skip)]
    pub estimate: Option<Money>,
}

impl LotRow {
    pub const SELECT: &'static str =
        "SELECT lot.id, lot.lot_type, lot.price, lot.refund, lot.buy_date,
            lot.received_date, lot.seller_id, seller.name AS seller, lot.shipment_file,
            (SELECT count(*) FROM unite WHERE unite.lot_id = lot.id) AS card_count
        FROM lot LEFT JOIN seller ON seller.id = lot.seller_id";

    pub fn seller_name(&self) -> &str {
        self.seller.as_deref().unwrap_or("No Seller")
    }

    /// The price, and the refund when there is one: `12.50 € (refunded 2.90 €)`.
    pub fn price_text(&self) -> String {
        if self.refund.0.is_zero() {
            format!("{} €", self.price)
        } else {
            format!("{} € (refunded {} €)", self.price, self.refund)
        }
    }

    /// `Lot 01/06/2025 - Seller`; the public copy leaves the seller out.
    pub fn title(&self) -> String {
        let date = crate::web::filters::french_date(&self.buy_date.to_string());
        if common::export::public_copy() {
            format!("Lot {date}")
        } else {
            format!("Lot {date} - {}", self.seller_name())
        }
    }
}

/// A deck version as shown in lists.
#[derive(Debug, sqlx::FromRow)]
pub struct DeckVersionRow {
    pub id: i64,
    pub version_name: String,
    pub deck_id: Option<i64>,
    pub deck_name: Option<String>,
    /// Holds copies (`store::lists`, `yugioh_domain::built_deck`).
    pub is_built: bool,
    pub deck_box: Option<String>,
    pub sleeves: Option<String>,
    /// Shown on the public site by hand (`deck_version.is_public`).
    pub is_public: bool,
    /// A list taken from it was played in a tournament.
    pub played: bool,
}

impl DeckVersionRow {
    pub const SELECT: &'static str = "SELECT deck_version.id, deck_version.version_name,
            deck_version.deck_id, deck.name AS deck_name, deck_version.is_built, deck_version.deck_box,
            deck_version.sleeves, deck_version.is_public,
            EXISTS (SELECT 1 FROM deck_snapshot WHERE deck_snapshot.version_id = deck_version.id
                    AND deck_snapshot.tournament_id IS NOT NULL) AS played
        FROM deck_version LEFT JOIN deck ON deck.id = deck_version.deck_id";

    pub fn on_public_site(&self) -> bool {
        self.is_public
    }

    /// "Deck - version", as Django's `DeckVersion.name`.
    pub fn full_name(&self) -> String {
        version_full_name(self.deck_name.as_deref(), &self.version_name)
    }
}

/// "Deck - version" (Django's `DeckVersion.name`), "No Deck - …" for a
/// version without a deck.
pub fn version_full_name(deck_name: Option<&str>, version_name: &str) -> String {
    format!("{} - {version_name}", deck_name.unwrap_or("No Deck"))
}

#[cfg(test)]
mod tests {
    use super::other_name;

    #[test]
    fn english_name_only_when_it_differs() {
        assert_eq!(
            other_name("Dragon à Trois Cornes", Some("Tri-Horned Dragon")),
            Some("Tri-Horned Dragon")
        );
        assert_eq!(other_name("Polymerization", Some("Polymerization")), None);
        assert_eq!(other_name("polymerization ", Some("Polymerization")), None);
        assert_eq!(other_name("Kuriboh", None), None);
    }
}
