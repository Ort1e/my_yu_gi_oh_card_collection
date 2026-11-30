//! The Pokémon card collection: a third collection with its own tables
//! (migration 0012), nothing shared with the Yu-Gi-Oh! cards but the app.
//! Every route starts with `/pokemon`. Reads are public like the cards,
//! writes and the TCGdex lookups behind the login.
//!
//! - `mod.rs`: the collection (a grid of pictures or a table) and a copy's page;
//! - `form.rs`: add one copy (singles, gifts, graded copies), edit, sell;
//! - `booster.rs`: add a booster opening's cards at once (or more cards to one);
//! - `openings.rs`: the booster openings, one with its cards;
//! - `wishlist.rs`: the wishlists and their wishes, their price against the maximum;
//! - `api.rs`: the card finder's JSON (`static/js/pokemon_finder.js`);
//! - `rarities.rs`: the rarity and variant guide; `images.rs`: card pictures.
//!
//! Copies are never deleted (sold instead); wishes are. Card data and
//! prices: `crate::store`; the rules: `pokemon_domain`.

pub mod api;
pub mod booster;
pub mod form;
pub mod images;
pub mod openings;
pub mod rarities;
pub mod wishlist;

use std::collections::{BTreeSet, HashMap};

use askama::Template;
use axum::extract::{Path, Query, State};
use common_domain::CardStatus;
use pokemon_domain::card_text::CardText;
use pokemon_domain::price::copy_value;
use pokemon_domain::{language_label, Source, Variant};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::QueryBuilder;

use crate::store::prices::{self, VariantPrices};
use common::db::{Money, Pool};
use common::web::error::{AppResult, OrNotFound};
use common::web::filters;
use common::web::tiles::{dotted, CardShape, CardTile, View};
use common::AppState;

/// The names a card is shown with: the one of the copy's language first,
/// then another one (French under English, the species' French name under
/// a Japanese name). `(main, other)`, `other` empty when none.
pub fn card_names(
    language: &str,
    fr: Option<&str>,
    en: Option<&str>,
    ja: Option<&str>,
    manual: Option<&str>,
) -> (String, String) {
    let own = match language {
        "fr" => fr,
        "ja" => ja,
        "en" => en,
        _ => None,
    };
    let main = own
        .or(manual)
        .or(fr)
        .or(en)
        .or(ja)
        .unwrap_or("?")
        .to_string();
    let others = match language {
        "ja" => [manual, fr, en],
        "fr" => [en, manual, None],
        _ => [en, fr, manual],
    };
    let other = others
        .into_iter()
        .flatten()
        .find(|other| *other != main)
        .unwrap_or_default()
        .to_string();
    (main, other)
}

/// Whether a card has a picture to show: its own, or a borrowed one, or
/// none tried yet (the picture route borrows one: `image_from` NULL).
pub fn has_picture(
    image: &Option<String>,
    image_fr: &Option<String>,
    image_from: &Option<String>,
) -> bool {
    image.is_some() || image_fr.is_some() || image_from.is_none()
}

/// The picture of a card in a language (`/pokemon/card-image/…`).
pub fn image_src(card_id: i64, language: &str) -> String {
    format!("/pokemon/card-image/{card_id}/{language}")
}

/// One copy with its card, as the pages show it.
#[derive(Debug, sqlx::FromRow)]
pub struct CopyRow {
    pub id: i64,
    pub card_id: i64,
    pub language: String,
    pub variant: String,
    pub condition: Option<String>,
    pub full_art: bool,
    pub source: String,
    pub obtained_on: Option<String>,
    pub price: Option<Money>,
    pub grader: Option<String>,
    pub grade: Option<String>,
    pub cert_number: Option<String>,
    pub estimate: Option<Money>,
    pub sold_on: Option<String>,
    pub sold_price: Option<Money>,
    pub note: Option<String>,
    pub added_on: String,
    pub opening_id: Option<i64>,
    pub catalogue: String,
    pub tcgdex_id: String,
    pub set_id: String,
    pub set_name: String,
    pub local_id: String,
    pub name_fr: Option<String>,
    pub name_en: Option<String>,
    pub name_ja: Option<String>,
    pub name_manual: Option<String>,
    pub rarity: Option<String>,
    pub types: Option<String>,
    pub image: Option<String>,
    pub image_fr: Option<String>,
    /// The print whose picture is shown, when not the card's own.
    pub image_from: Option<String>,
    /// Today's market value (`None`: no price, or sold).
    #[sqlx(skip)]
    pub value: Option<Decimal>,
}

impl CopyRow {
    /// `FROM pokemon_copy pc JOIN pokemon_card c`: add `WHERE`.
    pub const SELECT: &'static str = "SELECT pc.id, pc.card_id, pc.language, pc.variant,
            pc.condition, pc.full_art, pc.source, pc.obtained_on, pc.price, pc.grader,
            pc.grade, pc.cert_number, pc.estimate, pc.sold_on, pc.sold_price, pc.note,
            pc.added_on, pc.opening_id, c.catalogue, c.tcgdex_id, c.set_id, c.set_name, c.local_id,
            c.name_fr, c.name_en, c.name_ja, c.name_manual, c.rarity, c.types, c.image,
            c.image_fr, c.image_from
         FROM pokemon_copy pc JOIN pokemon_card c ON c.id = pc.card_id";

    fn names(&self) -> (String, String) {
        card_names(
            &self.language,
            self.name_fr.as_deref(),
            self.name_en.as_deref(),
            self.name_ja.as_deref(),
            self.name_manual.as_deref(),
        )
    }

    pub fn name(&self) -> String {
        self.names().0
    }

    pub fn other_name(&self) -> String {
        self.names().1
    }

    pub fn variant_value(&self) -> Option<Variant> {
        Variant::from_code(&self.variant)
    }

    pub fn variant_label(&self) -> &str {
        match self.variant_value() {
            Some(variant) => variant.label(),
            None => &self.variant,
        }
    }

    pub fn status(&self) -> Option<CardStatus> {
        self.condition.as_deref().and_then(CardStatus::from_code)
    }

    pub fn condition_code(&self) -> &str {
        self.condition.as_deref().unwrap_or("")
    }

    pub fn condition_label(&self) -> &str {
        self.status().map_or("", CardStatus::label)
    }

    pub fn language_label(&self) -> &str {
        language_label(&self.language)
    }

    pub fn source_label(&self) -> &str {
        match Source::from_code(&self.source) {
            Some(source) => source.label(),
            None => &self.source,
        }
    }

    pub fn has_image(&self) -> bool {
        has_picture(&self.image, &self.image_fr, &self.image_from)
    }

    /// The service its picture was borrowed from, empty when it is TCGdex's.
    pub fn borrowed_from(&self) -> &'static str {
        match self
            .image_from
            .as_deref()
            .and_then(|from| from.split(':').next())
        {
            Some("limitless") => "Limitless TCG",
            Some("pokemontcg") => "the Pokémon TCG API",
            _ => "",
        }
    }

    pub fn image_src(&self) -> String {
        image_src(self.card_id, &self.language)
    }

    pub fn is_sold(&self) -> bool {
        self.sold_on.is_some()
    }

    pub fn is_graded(&self) -> bool {
        self.grader.is_some()
    }

    /// `PSA 10`.
    pub fn grading(&self) -> String {
        match (&self.grader, &self.grade) {
            (Some(grader), Some(grade)) => format!("{grader} {grade}"),
            (Some(grader), None) => grader.clone(),
            _ => String::new(),
        }
    }

    pub fn types_text(&self) -> String {
        self.types.as_deref().unwrap_or("").replace(',', ", ")
    }

    pub fn rarity_text(&self) -> &str {
        self.rarity.as_deref().unwrap_or("")
    }

    /// The rarity guide's link for this card's rarity.
    pub fn rarity_href(&self) -> String {
        rarities::href(self.rarity_text())
    }

    /// `12.50`, or empty.
    pub fn value_text(&self) -> String {
        money(self.value)
    }

    pub fn price_text(&self) -> String {
        money(self.price.map(|m| m.0))
    }

    pub fn sold_price_text(&self) -> String {
        money(self.sold_price.map(|m| m.0))
    }

    pub fn estimate_text(&self) -> String {
        money(self.estimate.map(|m| m.0))
    }

    /// The copy in a picture grid.
    pub fn tile(&self) -> CardTile {
        let (name, other_name) = self.names();
        let variant = if self.variant == "normal" {
            ""
        } else {
            self.variant_label()
        };
        let mut tags = Vec::new();
        if self.full_art {
            tags.push("Full art".to_string());
        }
        if self.is_graded() {
            tags.push(self.grading());
        }
        if self.is_sold() {
            tags.push("Sold".to_string());
        }
        CardTile {
            href: format!("/pokemon/{}", self.id),
            shape: CardShape::Pokemon,
            image: self.has_image().then(|| self.image_src()),
            name,
            other_name,
            print: dotted([
                self.set_name.as_str(),
                self.local_id.as_str(),
                &self.language.to_uppercase(),
            ]),
            details: dotted([self.rarity_text(), variant]),
            condition: self.status().map(|s| (s.code(), s.label())),
            tags,
            value: self.value_text(),
            faded: self.is_sold(),
            missing: false,
            ban: None,
            data: Vec::new(),
        }
    }

    /// What the card list searches, filters and sorts on (`card_filter.js`);
    /// the values are the filters' choices. `order`: its place by set.
    pub fn filter_data(&self, order: &usize) -> Vec<(&'static str, String)> {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let flag = |on: bool| if on { "1" } else { "" }.to_string();
        let search = [
            text(&self.name_fr),
            text(&self.name_en),
            text(&self.name_ja),
            text(&self.name_manual),
            self.set_name.clone(),
            self.local_id.clone(),
        ];
        vec![
            ("search", search.join(" ")),
            ("type", text(&self.types)),
            ("set", self.set_id.clone()),
            ("rarity", text(&self.rarity)),
            ("language", self.language.clone()),
            ("source", self.source.clone()),
            ("full_art", flag(self.full_art)),
            ("graded", flag(self.is_graded())),
            (
                "sold",
                if self.is_sold() { "sold" } else { "owned" }.to_string(),
            ),
            (
                "value",
                self.value.map(|v| v.to_string()).unwrap_or_default(),
            ),
            ("obtained", text(&self.obtained_on)),
            ("order", order.to_string()),
            ("id", self.id.to_string()),
        ]
    }

    pub(crate) fn set_value(&mut self, prices: &HashMap<i64, VariantPrices>) {
        if self.is_sold() {
            self.value = None;
            return;
        }
        let empty = VariantPrices::new();
        let prices = prices.get(&self.card_id).unwrap_or(&empty);
        self.value = self.variant_value().and_then(|variant| {
            copy_value(variant, self.status(), self.estimate.map(|m| m.0), prices)
        });
    }
}

fn money(amount: Option<Decimal>) -> String {
    amount
        .map(|a| filters::money(&a).unwrap_or_default())
        .unwrap_or_default()
}

/// The list's parameters; the filters are the browser's
/// (`static/js/card_filter.js`).
#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    /// `grid` (default), `table`: [`View`].
    pub view: Option<String>,
}

/// The choices of the filter form, from the copies owned.
#[derive(Debug, Default)]
pub struct FilterOptions {
    types: Vec<String>,
    /// `(set id, name)`.
    sets: Vec<(String, String)>,
    rarities: Vec<String>,
    languages: Vec<(String, String)>,
}

async fn filter_options(pool: &Pool) -> sqlx::Result<FilterOptions> {
    let rows: Vec<(Option<String>, String, String, Option<String>)> = sqlx::query_as(
        "SELECT DISTINCT c.types, c.set_id, c.set_name, c.rarity FROM pokemon_card c
         WHERE c.id IN (SELECT card_id FROM pokemon_copy) ORDER BY c.set_id",
    )
    .fetch_all(pool)
    .await?;
    let languages: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT language FROM pokemon_copy ORDER BY language")
            .fetch_all(pool)
            .await?;

    let mut types = BTreeSet::new();
    let mut sets = Vec::new();
    let mut rarities = BTreeSet::new();
    for (row_types, set_id, set_name, rarity) in rows {
        types.extend(
            row_types
                .unwrap_or_default()
                .split(',')
                .filter(|t| !t.is_empty())
                .map(str::to_string),
        );
        if !sets.iter().any(|(id, _)| *id == set_id) {
            sets.push((set_id, set_name));
        }
        rarities.extend(rarity);
    }
    Ok(FilterOptions {
        types: types.into_iter().collect(),
        sets,
        rarities: rarities.into_iter().collect(),
        languages: languages
            .into_iter()
            .map(|l| (language_label(&l).to_string(), l))
            .collect(),
    })
}

#[derive(Template)]
#[template(path = "pokemon/list.html")]
pub struct PokemonList {
    page_title: &'static str,
    view: View,
    copies: Vec<CopyRow>,
    /// The copies on the page (the public copy: those not sold).
    total: usize,
    /// The value of the copies not sold.
    value: Decimal,
    without_price: usize,
    options: FilterOptions,
}

impl PokemonList {
    fn value_text(&self) -> String {
        money(Some(self.value))
    }

    fn tiles(&self) -> Vec<CardTile> {
        self.copies
            .iter()
            .enumerate()
            .map(|(order, copy)| CardTile {
                data: copy.filter_data(&order),
                ..copy.tile()
            })
            .collect()
    }

    fn sources(&self) -> [Source; 5] {
        Source::ALL
    }

    fn other_view_href(&self) -> String {
        self.view.other_href("/pokemon")
    }

    fn search_placeholder(&self) -> &'static str {
        "Search a name (French, English or Japanese), a set, a number…"
    }
}

/// `/pokemon`: every copy on one page, in the sets' order; the browser
/// searches, filters (the cards owned, unless asked) and sorts them. The
/// public copy has the cards owned only.
pub async fn list(
    State(state): State<AppState>,
    Query(params): Query<ListParams>,
) -> AppResult<PokemonList> {
    let pool = &state.pool;

    let mut select = QueryBuilder::new(CopyRow::SELECT);
    if common::export::public_copy() {
        select.push(" WHERE pc.sold_on IS NULL");
    }
    select.push(
        " ORDER BY c.catalogue, c.set_id,
             CAST(ltrim(c.local_id, 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz') AS INTEGER),
             c.local_id, pc.id",
    );
    let mut copies: Vec<CopyRow> = select.build_query_as().fetch_all(pool).await?;

    let prices = prices::latest(pool).await?;
    for copy in &mut copies {
        copy.set_value(&prices);
    }
    let value = copies
        .iter()
        .filter_map(|c| c.value)
        .sum::<Decimal>()
        .round_dp(2);
    let without_price = copies
        .iter()
        .filter(|c| !c.is_sold() && c.value.is_none())
        .count();

    Ok(PokemonList {
        page_title: "Pokémon cards",
        view: View::from_param(params.view.as_deref()),
        total: copies.len(),
        copies,
        value,
        without_price,
        options: filter_options(pool).await?,
    })
}

/// One price of a copy's history.
pub struct PricePoint {
    date: String,
    price: String,
}

#[derive(Template)]
#[template(path = "pokemon/detail.html")]
pub struct CopyDetail {
    copy: CopyRow,
    history: Vec<PricePoint>,
    /// The other copies of the same card: `(id, language label, variant label, sold)`.
    others: Vec<(i64, String, String, bool)>,
    /// The wishlists with a wish this copy fulfilled: `(id, name)`.
    wishes_got: Vec<(i64, String)>,
    /// The latest market price of its variant (before the condition factor).
    market: Option<Decimal>,
    /// The card's text, from TCGdex's JSON (public data, also in the copy).
    text: Option<CardText>,
}

impl CopyDetail {
    fn market_text(&self) -> String {
        money(self.market)
    }
}

/// `/pokemon/:id`.
pub async fn detail(State(state): State<AppState>, Path(id): Path<i64>) -> AppResult<CopyDetail> {
    let pool = &state.pool;
    let mut copy: CopyRow = sqlx::query_as(&format!("{} WHERE pc.id = ?", CopyRow::SELECT))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .or_404()?;
    let prices = prices::latest(pool).await?;
    copy.set_value(&prices);

    let variant = copy.variant_value();
    let history = prices::history(pool, copy.card_id)
        .await?
        .into_iter()
        .filter_map(|(date, prices)| {
            let price = prices.get(&variant?)?;
            Some(PricePoint {
                date,
                price: money(Some(*price)),
            })
        })
        .collect();
    let market = variant.and_then(|v| prices.get(&copy.card_id)?.get(&v).copied());

    let others: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, language, variant, sold_on FROM pokemon_copy
         WHERE card_id = ? AND id != ? ORDER BY id",
    )
    .bind(copy.card_id)
    .bind(id)
    .fetch_all(pool)
    .await?;
    let wishes_got = sqlx::query_as(
        "SELECT l.id, l.name FROM pokemon_wish w JOIN pokemon_wishlist l ON l.id = w.wishlist_id
         WHERE w.got_copy_id = ? ORDER BY l.position, l.id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;

    let json: String = sqlx::query_scalar("SELECT json FROM pokemon_card WHERE id = ?")
        .bind(copy.card_id)
        .fetch_one(pool)
        .await?;
    let text = serde_json::from_str(&json)
        .ok()
        .and_then(|json: serde_json::Value| CardText::from_tcgdex(&json));

    Ok(CopyDetail {
        copy,
        text,
        history,
        others: others
            .into_iter()
            .map(|(id, language, variant, sold_on)| {
                let variant = Variant::from_code(&variant).map_or(variant, |v| v.label().into());
                (
                    id,
                    language_label(&language).to_string(),
                    variant,
                    sold_on.is_some(),
                )
            })
            .collect(),
        wishes_got,
        market,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_copy_language() {
        let names = |language| card_names(language, Some("Hypotrempe"), Some("Horsea"), None, None);
        assert_eq!(names("fr"), ("Hypotrempe".into(), "Horsea".into()));
        assert_eq!(names("en"), ("Horsea".into(), "Hypotrempe".into()));
        assert_eq!(names("de"), ("Hypotrempe".into(), "Horsea".into()));

        let japanese = card_names(
            "ja",
            Some("Hypotrempe"),
            Some("Horsea"),
            Some("タッツー"),
            None,
        );
        assert_eq!(japanese, ("タッツー".into(), "Hypotrempe".into()));
        let trainer = card_names("ja", None, None, Some("ネモ"), Some("Nemona"));
        assert_eq!(trainer, ("ネモ".into(), "Nemona".into()));
        assert_eq!(
            card_names("fr", None, None, None, None),
            ("?".into(), String::new())
        );
    }
}
