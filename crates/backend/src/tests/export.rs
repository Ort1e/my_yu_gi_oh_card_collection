//! The public export (`export-public`) shows the collections and nothing
//! private (deploy/README.md, "Security").

use super::*;

#[tokio::test]
async fn the_public_copy_holds_nothing_private() {
    let t = TestApp::new().await;
    // the collections, with private things around them
    t.exec(
        "INSERT INTO seller (id, name, is_person) VALUES (1, 'Jeanne Privatename', 1);
         INSERT INTO lot (id, lot_type, price, buy_date, seller_id, no_card_price, shipment_file)
             VALUES (1, 'purchase', '123.45', '2025-06-01', 1, '0.00', 'shipment_files/shipment_1.pdf');
         -- a sale and a cancelled purchase: never in the copy
         INSERT INTO lot (id, lot_type, price, buy_date, seller_id, no_card_price)
             VALUES (2, 'sale', '77.77', '2025-06-05', 1, '0.00');
         INSERT INTO lot (id, lot_type, price, buy_date, seller_id, no_card_price, is_cancelled)
             VALUES (3, 'purchase', '66.66', '2025-06-06', 1, '0.00', 1);
         INSERT INTO card (id, name, en_name, code, rarity, last_known_status, card_data_id)
             VALUES (1, 'Magicien Sombre', 'dark magician', 'LOB-FR005', 'Ultra Rare', 'NM', 1);
         INSERT INTO unite (price, lot_id, card_id) VALUES ('98.76', 1, 1);
         INSERT INTO deck (id, name) VALUES (1, 'Secret deck');
         INSERT INTO tournament (id, name, date, conclusion, notes)
             VALUES (1, 'Rennes local', '2025-07-01', 'Fun deck', 'old tournament note');
         INSERT INTO tournament_round (tournament_id, number, result, comment)
             VALUES (1, 1, 'win', 'quick round');
         -- public: the list played in a tournament, a version shown by hand
         INSERT INTO deck (id, name) VALUES (2, 'Played deck'), (3, 'Ticked deck');
         INSERT INTO deck_version (id, deck_id, version_name, is_public) VALUES
             (10, 2, 'Played version', 0), (11, 2, 'Draft version', 0),
             (12, 3, 'Any version', 1), (14, 3, 'Hidden version', 0),
             (13, 1, 'Secret version', 0);
         UPDATE deck_version SET deck_box = 'secret box', sleeves = 'secret sleeves' WHERE id = 12;
         INSERT INTO deck_version_card (deck_version_id, zone, card_data_id, name, count, position) VALUES
             (10, 'main', 1, 'Magicien Sombre', 1, 1), (11, 'main', 2, 'Kuriboh Draft', 1, 1),
             (13, 'main', 2, 'Kuriboh Draft', 1, 1);
         INSERT INTO deck_snapshot (id, deck_id, version_id, created_at, name, tournament_id) VALUES
             (20, 2, 10, '2025-07-01 00:00:00', 'Played list', 1),
             (21, 2, 11, '2025-07-02 00:00:00', 'Draft list', NULL),
             (22, 1, 13, '2025-07-02 00:00:00', 'Secret list', NULL);
         -- a list received in a lot, shown by hand: the lot stays private
         INSERT INTO deck_snapshot (id, deck_id, version_id, created_at, name, is_public, lot_id)
             VALUES (23, 2, 10, '2025-07-03 00:00:00', 'Lot list', 1, 1);
         INSERT INTO deck_snapshot_card (snapshot_id, zone, card_data_id, name, count, position) VALUES
             (23, 'main', 1, 'Magicien Sombre', 1, 1),
             (20, 'main', 1, 'Magicien Sombre', 1, 1), (21, 'main', 2, 'Kuriboh Draft', 1, 1);
         INSERT INTO monthly_budget (id, month, amount) VALUES (1, '2025-06-01', '55.55');
         INSERT INTO pokemon_card (id, catalogue, tcgdex_id, set_id, set_name, local_id, name_fr,
                                   name_en, rarity, category, variants, json, fetched_at)
             VALUES (1, 'intl', 'sv06.5-067', 'sv06.5', 'Fable Nébuleuse', '067', 'Hypotrempe',
                     'Horsea', 'Illustration rare', 'Pokemon', 'holo', '{}', date('now')),
                    (2, 'intl', 'sv06.5-068', 'sv06.5', 'Fable Nébuleuse', '068', 'Hypocéan',
                     'Seadra', 'Common', 'Pokemon', 'normal', '{}', date('now'));
         INSERT INTO pokemon_copy (card_id, language, variant, condition, source, price, note, added_on)
             VALUES (1, 'fr', 'holo', 'NM', 'single', '44.44', 'secret note', '2025-06-01');
         INSERT INTO pokemon_wish (wishlist_id, card_id, max_price, priority, note, added_on)
             VALUES (1, 2, '33.33', 1, 'wish note', '2025-06-01');
         INSERT INTO book (id, isbn, title, notes, added_on)
             VALUES (1, '9780553573398', 'Assassin''s Apprentice', 'book note', '2025-06-01');
         -- a private book, its own author and series
         INSERT INTO book_series (id, name) VALUES (1, 'Hidden Series');
         INSERT INTO book (id, title, series_id, volume, is_private, added_on)
             VALUES (2, 'Hidden Diary', 1, 1, 1, '2025-06-01');
         INSERT INTO book_author (id, name, sort_name) VALUES (1, 'Hidden Author', 'author hidden');
         INSERT INTO book_book_author (book_id, author_id, position) VALUES (2, 1, 0);",
    )
    .await;

    // a copy flagged "to sell": private
    sqlx::query("UPDATE card SET for_sale = 1")
        .execute(&t.state.pool)
        .await
        .unwrap();

    // a picture the app has (the copy never downloads one in tests)
    std::fs::create_dir_all(t.state.media_dir.join("card_images")).unwrap();
    std::fs::write(
        t.state.media_dir.join("card_images/dark_magician.jpg"),
        common::photos::test_png(600, 870),
    )
    .unwrap();

    // a book's cover, kept by `/books/:id/cover`
    std::fs::create_dir_all(t.state.media_dir.join("book_covers")).unwrap();
    std::fs::write(
        t.state.media_dir.join("book_covers/1.jpg"),
        common::photos::test_png(180, 270),
    )
    .unwrap();

    let out = t.state.media_dir.parent().unwrap().join("site");
    let static_dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../static"));
    crate::commands::export::export(&t.state, &out, static_dir, 55)
        .await
        .unwrap();

    // the app's pages: the lists, a card's, a copy's, a book's, the statistics
    for page in [
        "index.html",
        "cards.html",
        "cards-view-table.html",
        "cards-1.html",
        "collection-stats.html",
        "rarities.html",
        "pokemon.html",
        "pokemon-1.html",
        "pokemon-wishlist.html",
        "pokemon-wishlists-1.html",
        "books.html",
        "books-1.html",
        "books-random.html",
        "lots.html",
        "lots-1.html",
        "decks.html",
        "decks-2.html",
        "deck-snapshots-20.html",
        "deck-versions-12.html",
        "tournaments.html",
        "tournaments-1.html",
        "tournaments-stats.html",
        "img/card-image-1.webp",
        "img/books-1-cover.webp",
        "static/css/style.css",
        "static/js/card_preview.js",
        "static/js/card_filter.js",
        "static/js/card_zoom.js",
        "static/js/back_link.js",
    ] {
        assert!(out.join(page).exists(), "{page} is missing");
    }
    for page in [
        "deck-versions-10.html",
        "deck-snapshots-21.html",
        "deck-snapshots-22.html",
        "books-2.html",
        "books-series-1.html",
        "books-authors-1.html",
        "lots-2.html",
        "lots-3.html",
        "tournaments-live.html",
        "tournaments-1-live.html",
    ] {
        assert!(!out.join(page).exists(), "{page}: private");
    }
    let mut pages = String::new();
    for entry in std::fs::read_dir(&out).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "html") {
            pages += &std::fs::read_to_string(&path).unwrap();
        }
    }
    // the card lists are searched in the browser, in the copy too
    for list in ["cards.html", "cards-view-table.html", "pokemon.html"] {
        let page = std::fs::read_to_string(out.join(list)).unwrap();
        for search in [
            r#"data-filter-field="q""#,
            r#"data-filter-field="rarity""#,
            "data-filter-item data-search=",
        ] {
            assert!(page.contains(search), "{list}: {search} is missing");
        }
    }
    // shown: the collections, the app's layout
    for shown in [
        "Magicien Sombre",
        "Hypotrempe",
        "Hypocéan",
        "Assassin&#x27;s Apprentice",
        "Collection statistics",
        "Played deck",
        "Played list",
        "Ticked deck",
        "Any version",
        "Rennes local",
        "Fun deck",
        "quick round",
        r#"href="collection-stats.html""#,
        r#"src="img/card-image-1.webp""#,
        r#"src="img/books-1-cover.webp""#,
        // the random pick's links to the books, made by its script
        r#""href":"books-1.html""#,
        "static/js/book_random.js",
    ] {
        assert!(pages.contains(shown), "{shown} is missing");
    }
    // the statistics keep the most valuable cards in the copy, which has no
    // Value page to send them to
    let stats = std::fs::read_to_string(out.join("collection-stats.html")).unwrap();
    assert!(stats.contains("The most valuable"), "{stats}");
    assert!(!stats.contains("/collection/value"), "{stats}");

    // a page of the copy links only to the copy's files
    for (i, _) in pages.match_indices("href=\"") {
        let link = &pages[i + 6..];
        let link = &link[..link.find('"').unwrap()];
        let inside = link == "#"
            || link.starts_with("https://")
            || out.join(link.split('#').next().unwrap()).exists();
        assert!(inside, "{link}: not in the copy");
    }
    // the lots: purchases, with their cards (no seller, price or file: below)
    let lot = std::fs::read_to_string(out.join("lots-1.html")).unwrap();
    assert!(lot.contains("Magicien Sombre"), "{lot}");
    assert!(lot.contains("Lot 01/06/2025"), "{lot}");
    // never: sellers, prices paid, sales, private decks and versions,
    // tournaments' old notes, budget, notes, wishes' maximum price, ISBNs, the
    // cards of private decks, the deck builder, links to the app
    for private in [
        "Privatename",
        "123.45",
        "98.76",
        "44.44",
        "33.33",
        "55.55",
        "Secret deck",
        "Secret version",
        "Draft version",
        "Draft list",
        "Secret list",
        "Received in",
        "📦",
        "Hidden version",
        "deck-builder",
        "old tournament note",
        "Deck labels",
        "secret note",
        "secret box",
        "secret sleeves",
        "wish note",
        "book note",
        "9780553573398",
        "Kuriboh Draft",
        "Hidden Diary",
        "Hidden Series",
        "Hidden Author",
        "🔒",
        "77.77",
        "66.66",
        "shipment_",
        "/login",
        "sellers",
        "Budget",
        "href=\"/",
        "src=\"/",
        "Edit",
        "your max",
        "wants list",
        "Show on the public site",
        "cardmarket.com",
        "name=\"version_name\"",
        "webmanifest",
        "app_install.js",
        "To sell",
        "for_sale",
        r#"data-filter-field="sold""#,
        r#"data-sold="true""#,
        r#"data-sold="sold""#,
    ] {
        assert!(!pages.contains(private), "{private} is in the public copy");
    }

    // a second export replaces the first; a folder of something else is refused
    crate::commands::export::export(&t.state, &out, static_dir, 55)
        .await
        .unwrap();
    let other = t.state.media_dir.parent().unwrap().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("keep.txt"), "mine").unwrap();
    assert!(
        crate::commands::export::export(&t.state, &other, static_dir, 55)
            .await
            .is_err()
    );
    assert!(other.join("keep.txt").exists());
}
