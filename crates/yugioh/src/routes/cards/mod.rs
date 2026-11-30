pub mod for_sale;
pub mod form;
pub mod images;
pub mod text;

use askama::Template;
use axum::extract::{Path, Query, State};
use rust_decimal::prelude::ToPrimitive;
use serde::Deserialize;
use sqlx::{QueryBuilder, Sqlite};
use yugioh_domain::card::Language;
use yugioh_domain::valuation::copy_value;

use crate::store::cards::SOLD_EXISTS;
use crate::store::db::Money;
use crate::store::models::{CardRow, LotRow};
use crate::store::prices::history::card_history;
use crate::store::valuation::fill_lot_estimates;
use crate::web::error::{AppResult, OrNotFound};
use crate::web::filters;
use crate::AppState;
use common::web::tiles::{CardTile, View};

/// The deck builder's card search (`decks/api/reserve.rs`). The card list
/// filters in the browser (`static/js/card_filter.js`).
#[derive(Debug, Default)]
pub struct CardFilter {
    pub name: Option<String>,
    pub code: Option<String>,
    pub card_type: Option<String>,
    /// `Some(false)`: the copies not sold.
    pub sold: Option<bool>,
}

impl CardFilter {
    fn text(value: &Option<String>) -> Option<&str> {
        value.as_deref().map(str::trim).filter(|v| !v.is_empty())
    }

    /// Append `WHERE ...` (always present, possibly `WHERE 1`) to a query on `card`.
    pub fn push_where(&self, qb: &mut QueryBuilder<'_, Sqlite>) {
        qb.push(" WHERE 1");
        if let Some(name) = Self::text(&self.name) {
            let pattern = like_pattern(name);
            qb.push(" AND (card.name LIKE ")
                .push_bind(pattern.clone())
                .push(" ESCAPE '\\' OR card.en_name LIKE ")
                .push_bind(pattern)
                .push(" ESCAPE '\\')");
        }
        if let Some(code) = Self::text(&self.code) {
            qb.push(" AND card.code LIKE ")
                .push_bind(like_pattern(code))
                .push(" ESCAPE '\\'");
        }
        if let Some(card_type) = Self::text(&self.card_type) {
            qb.push(
                " AND card.card_data_id IN \
                 (SELECT id FROM card_data WHERE card_type = ",
            )
            .push_bind(card_type.to_string())
            .push(" COLLATE NOCASE)");
        }
        if let Some(sold) = self.sold {
            qb.push(if sold { " AND " } else { " AND NOT " })
                .push(SOLD_EXISTS);
        }
    }
}

pub use common::sql::like_pattern;

pub async fn card_types(pool: &crate::store::db::Pool) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT DISTINCT card_type FROM card_data WHERE card_type IS NOT NULL ORDER BY card_type",
    )
    .fetch_all(pool)
    .await
}

#[derive(Template)]
#[template(path = "cards/list.html")]
pub struct CardsList {
    page_title: &'static str,
    view: View,
    total: usize,
    cards: Vec<CardRow>,
    card_types: Vec<String>,
}

impl CardsList {
    fn tiles(&self) -> Vec<CardTile> {
        self.cards
            .iter()
            .map(|card| CardTile {
                data: card.filter_data(),
                ..card.tile()
            })
            .collect()
    }

    fn other_view_href(&self) -> String {
        self.view.other_href("/cards")
    }

    fn search_placeholder(&self) -> &'static str {
        "Search a name (French or English), a code…"
    }

    fn rarities(&self) -> [yugioh_domain::rarity::Rarity; 34] {
        yugioh_domain::rarity::Rarity::ALL
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    /// `grid` (default), `table`: [`View`].
    pub view: Option<String>,
}

/// `/cards`: every copy on one page, searched and filtered in the browser.
/// The public copy has the cards owned only.
pub async fn list(
    State(state): State<AppState>,
    Query(params): Query<ListParams>,
) -> AppResult<CardsList> {
    let pool = &state.pool;
    let filter = CardFilter {
        sold: common::export::public_copy().then_some(false),
        ..CardFilter::default()
    };

    let mut select = QueryBuilder::new(format!("SELECT {} FROM card", CardRow::columns()));
    filter.push_where(&mut select);
    select.push(" ORDER BY card.en_name, card.id");
    let cards: Vec<CardRow> = select.build_query_as().fetch_all(pool).await?;

    Ok(CardsList {
        page_title: "Cards",
        view: View::from_param(params.view.as_deref()),
        total: cards.len(),
        cards,
        card_types: card_types(pool).await?,
    })
}

#[derive(Template)]
#[template(path = "cards/detail.html")]
pub struct CardDetail {
    card: CardRow,
    /// The lot the card came from (its first unite) and its price there.
    lot: Option<LotRow>,
    price: Option<Money>,
    /// The decks with this copy in one of their versions (the versions
    /// are on the deck's page).
    decks: Vec<CardDeck>,
    /// `None` before the card's first price refresh.
    market: Option<MarketPrice>,
    /// What the card says (`None` before its card data is linked).
    text: Option<text::CardText>,
}

/// A deck using the copy.
#[derive(sqlx::FromRow)]
pub struct CardDeck {
    id: i64,
    name: String,
    /// How many of its versions list the card (or hold this copy).
    versions: i64,
    /// A built version of it holds this very copy: out of the collection
    /// for the other decks.
    built: bool,
}

/// The card's market price (`card_price`) and what this copy is worth.
pub struct MarketPrice {
    price: Money,
    date: String,
    /// From the card's Cardmarket product (its printing), else ygoprodeck's
    /// price of the card name (an estimate, the cheapest printing).
    from_cardmarket: bool,
    /// The card's Cardmarket product, `None` when not known.
    product_id: Option<i64>,
    /// The price × this copy's condition and language factors.
    copy_value: Money,
    /// SVG polyline points of the price history, `None` with one refresh.
    sparkline: Option<String>,
}

const SPARKLINE_WIDTH: f64 = 160.0;
const SPARKLINE_HEIGHT: f64 = 32.0;

/// `points` of an SVG polyline drawing `prices` (oldest first) in a
/// `SPARKLINE_WIDTH` × `SPARKLINE_HEIGHT` box; `None` for fewer than two.
fn sparkline(prices: &[f64]) -> Option<String> {
    if prices.len() < 2 {
        return None;
    }

    let min = prices.iter().copied().fold(f64::INFINITY, f64::min);
    let max = prices.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let step = SPARKLINE_WIDTH / (prices.len() - 1) as f64;
    let points: Vec<String> = prices
        .iter()
        .enumerate()
        .map(|(i, price)| {
            // a flat line in the middle when the price never moved
            let height = if max > min {
                (price - min) / (max - min)
            } else {
                0.5
            };
            format!(
                "{:.1},{:.1}",
                i as f64 * step,
                SPARKLINE_HEIGHT * (1.0 - height)
            )
        })
        .collect();
    Some(points.join(" "))
}

pub async fn detail(State(state): State<AppState>, Path(id): Path<i64>) -> AppResult<CardDetail> {
    let pool = &state.pool;
    let card: CardRow = sqlx::query_as(&format!(
        "SELECT {} FROM card WHERE card.id = ?",
        CardRow::columns()
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?
    .or_404()?;

    let unite: Option<(i64, Option<Money>)> =
        sqlx::query_as("SELECT lot_id, price FROM unite WHERE card_id = ? ORDER BY id LIMIT 1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let (lot, price) = match unite {
        Some((lot_id, price)) => {
            let mut lot: Option<LotRow> =
                sqlx::query_as(&format!("{} WHERE lot.id = ?", LotRow::SELECT))
                    .bind(lot_id)
                    .fetch_optional(pool)
                    .await?;
            if let Some(lot) = lot.as_mut() {
                fill_lot_estimates(pool, std::slice::from_mut(lot)).await?;
            }
            (lot, price)
        }
        None => (None, None),
    };

    let decks: Vec<CardDeck> = sqlx::query_as(
        "SELECT deck.id, deck.name, COUNT(*) AS versions,
                MAX(v.id IN (SELECT deck_version_id FROM deck_version_copy WHERE card_id = ?1)) AS built
         FROM deck_version v JOIN deck ON deck.id = v.deck_id
         WHERE v.id IN (SELECT deck_version_id FROM deck_version_copy WHERE card_id = ?1)
            OR v.id IN (SELECT deck_version_id FROM deck_version_card
                        WHERE card_data_id = (SELECT card_data_id FROM card WHERE id = ?1))
         GROUP BY deck.id ORDER BY deck.name COLLATE NOCASE",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;

    let market = match card.card_data_id {
        Some(card_data_id) => market_price(&state, &card, card_data_id).await?,
        None => None,
    };
    let card_data: Option<String> =
        sqlx::query_scalar("SELECT json_data FROM card_data WHERE id = ?")
            .bind(card.card_data_id)
            .fetch_optional(pool)
            .await?;
    let text = card_data
        .and_then(|json| serde_json::from_str(&json).ok())
        .and_then(|json| text::CardText::from_card_data(&json));

    Ok(CardDetail {
        card,
        lot,
        price,
        decks,
        market,
        text,
    })
}

async fn market_price(
    state: &AppState,
    card: &CardRow,
    card_data_id: i64,
) -> sqlx::Result<Option<MarketPrice>> {
    let product_id: Option<i64> =
        sqlx::query_scalar("SELECT cardmarket_product_id FROM card WHERE id = ?")
            .bind(card.id)
            .fetch_one(&state.pool)
            .await?;
    let (history, from_cardmarket) = card_history(&state.pool, card_data_id, product_id).await?;
    let Some((date, price)) = history.last().cloned() else {
        return Ok(None);
    };

    let language = card.code.as_deref().and_then(Language::of_code);
    let prices: Vec<f64> = history
        .iter()
        .map(|(_, price)| price.0.to_f64().unwrap_or_default())
        .collect();
    Ok(Some(MarketPrice {
        price,
        date,
        from_cardmarket,
        product_id,
        copy_value: Money(copy_value(price.0, card.status(), language).round_dp(2)),
        sparkline: sparkline(&prices),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkline_scales_to_the_box() {
        assert_eq!(sparkline(&[1.0]), None);
        assert_eq!(
            sparkline(&[1.0, 3.0, 2.0]).unwrap(),
            "0.0,32.0 80.0,0.0 160.0,16.0"
        );
        assert_eq!(sparkline(&[2.0, 2.0]).unwrap(), "0.0,16.0 160.0,16.0");
    }
}
