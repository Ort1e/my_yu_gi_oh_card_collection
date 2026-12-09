//! `export-public`: the public copy of the collections (`common::export`),
//! written into a folder to put on the web hosting: the app's own pages of
//! the Yu-Gi-Oh! cards, their statistics, decks and tournaments, the Pokémon cards and
//! wishlist, the books (and their random pick), the rarity guides. Nothing else of the app: only
//! the addresses of [`public`] are asked for, and the templates leave out
//! what is private (`common::export::public_copy`). The decks: only those
//! played in a tournament or ticked "public" (`yugioh::routes::decks`).

use std::path::Path;

use common::export::Site;
use common::web::auth::{Auth, AuthConfig};
use common::AppState;

/// The most the copy weighs by default: the OVH plan's room (2026-12-09).
pub(crate) const DEFAULT_MAX_SIZE_MB: u64 = 55;

/// The pages the copy starts from; the first one is its home page.
const START: [&str; 15] = [
    "/cards",
    "/lots",
    "/collection/stats",
    "/decks",
    "/tournaments",
    "/tournaments/stats",
    "/rarities",
    "/pokemon",
    "/pokemon/wishlist",
    "/pokemon/rarities",
    "/books",
    "/books/authors",
    "/books/series",
    "/books/standalone",
    "/books/random",
];

/// The addresses the copy may hold: the start pages, a card's, a purchase lot's, a deck's, a
/// deck version's, a deck's saved list, a tournament's, a copy's, a book's, an author's, a
/// series' page, the books' covers, and the card pictures (ygoprodeck's, the printings' own).
fn public(path: &str) -> bool {
    const NUMBERED: [&str; 11] = [
        "/cards/",
        "/lots/",
        "/decks/",
        "/deck-versions/",
        "/deck-snapshots/",
        "/tournaments/",
        "/pokemon/",
        "/pokemon/wishlists/",
        "/books/",
        "/books/authors/",
        "/books/series/",
    ];
    START.contains(&path)
        || NUMBERED.iter().any(|prefix| {
            path.strip_prefix(prefix)
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        })
        || path
            .strip_prefix("/books/")
            .and_then(|rest| rest.strip_suffix("/cover"))
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        || path.starts_with("/card-image/")
        || path.starts_with("/card-picture/")
        || path.starts_with("/pokemon/card-image/")
}

/// Write the copy into `out`, the stylesheets and scripts from
/// `static_dir` (`static`).
pub(crate) async fn export(
    state: &AppState,
    out: &Path,
    static_dir: &Path,
    max_size_mb: u64,
) -> anyhow::Result<()> {
    // the app asked here, not over the network: no login
    let mut local = state.clone();
    local.auth = Auth::load(&state.pool, AuthConfig::default()).await?;
    let site = Site {
        app: crate::app(local),
        start: &START,
        public,
        static_dir,
        budget: Some(max_size_mb * 1_000_000),
    };
    let written = common::export::write_site(site, out).await?;

    println!(
        "{}: {} pages, {} pictures ({}), {} missing, {:.1} MB of {max_size_mb}",
        out.display(),
        written.pages,
        written.pictures,
        written.step.map_or_else(String::new, |s| format!(
            "{} px, quality {}",
            s.width, s.quality
        )),
        written.missing,
        written.bytes as f64 / 1_000_000.0
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_public_addresses() {
        for path in [
            "/cards",
            "/lots",
            "/lots/1",
            "/cards/12",
            "/books/series/3",
            "/books/standalone",
            "/pokemon/7",
            "/decks/1",
            "/deck-versions/4",
            "/deck-snapshots/4",
            "/tournaments",
            "/tournaments/stats",
            "/tournaments/2",
            "/card-image/1",
            "/card-picture/Ash-RA04-EN-UR-1E.jpg",
        ] {
            assert!(public(path), "{path}");
        }
        for path in [
            "/",
            "/lots/1/edit",
            "/lots/add",
            "/cards/to-sell",
            "/sellers/1",
            "/cards/12/edit",
            "/pokemon/openings",
            "/pokemon/add",
            "/budget",
            "/decks/1/edit",
            "/decks/built",
            "/decks/shopping",
            "/deck-builder/4",
            "/tournaments/1/edit",
            "/tournaments/add",
            "/tournaments/labels",
            "/books/advent-calendar",
            "/media/shipment_files/x.pdf",
            "/cards/1/pictures/0",
        ] {
            assert!(!public(path), "{path}");
        }
    }
}
