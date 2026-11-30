//! [Limitless TCG](https://limitlesstcg.com)'s card pictures, the official
//! scans in English and French, for the prints TCGdex has no picture of
//! yet (recent promos: `MEP`). Only used then, before the Pokémon TCG API
//! (`ptcgio.rs`), which has no recent set at all.
//!
//! The scans sit at `tpci/{code}/{code}_{number on 3 digits}_R_{EN|FR}_LG.png`
//! on their file server, `code` being the set's printed code (TCGdex's
//! `abbreviation.official`: `MEP`, `MEG`, `SFA`). A print that isn't there
//! answers 404: a `HEAD` tells, nothing is downloaded here.
//!
//! The Japanese scans sit apart, at `tpc/{set id}/{set id}_{number}_R_JP_LG.png`
//! (the number without leading zeros; a missing one answers 403).

use std::time::Duration;

use common::http::Throttle;

const BASE_URL: &str = "https://limitlesstcg.nyc3.digitaloceanspaces.com/tpci";
const JAPANESE_URL: &str = "https://limitlesstcg.nyc3.digitaloceanspaces.com/tpc";
const TIMEOUT: Duration = Duration::from_secs(15);
static LIMITLESS: Throttle = Throttle::new(Duration::from_millis(500));

/// What Limitless has of one print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// `MEP_057`: kept in `image_from` (`limitless:MEP_057`).
    pub id: String,
    pub en: Option<String>,
    pub fr: Option<String>,
}

/// The scan's URL: a numeric number is padded to 3 digits (`57` → `057`),
/// a lettered one (`TG05`) stays as it is. `lang` is `EN` or `FR`.
pub fn picture_url(code: &str, number: &str, lang: &str) -> String {
    format!(
        "{BASE_URL}/{code}/{code}_{}_R_{lang}_LG.png",
        padded(number)
    )
}

fn padded(number: &str) -> String {
    if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
        format!("{number:0>3}")
    } else {
        number.to_string()
    }
}

/// A Japanese scan's URL: `049` → `49`.
pub fn japanese_url(set_id: &str, number: &str) -> String {
    let number = match number.trim_start_matches('0') {
        "" => number,
        trimmed => trimmed,
    };
    format!("{JAPANESE_URL}/{set_id}/{set_id}_{number}_R_JP_LG.png")
}

/// The Japanese scan of a print, `None` when there is none.
pub async fn find_japanese(http: &reqwest::Client, set_id: &str, number: &str) -> Option<String> {
    existing(http, japanese_url(set_id, number)).await
}

/// `url` when it answers with an image (a status of success: a missing file
/// can answer with an image content type too).
pub(crate) async fn existing(http: &reqwest::Client, url: String) -> Option<String> {
    LIMITLESS.wait().await;
    let response = http.head(&url).timeout(TIMEOUT).send().await.ok()?;
    let is_image = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .is_some_and(|t| t.as_bytes().starts_with(b"image/"));
    (response.status().is_success() && is_image).then_some(url)
}

/// The English and French scans of a print; `None` when there is neither
/// (or the service can't be reached: the caller moves on).
pub async fn find(http: &reqwest::Client, code: &str, number: &str) -> Option<Found> {
    let en = existing(http, picture_url(code, number, "EN")).await;
    let fr = existing(http, picture_url(code, number, "FR")).await;
    if en.is_none() && fr.is_none() {
        return None;
    }
    Some(Found {
        id: format!("{code}_{}", padded(number)),
        en,
        fr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_urls_drop_leading_zeros() {
        // The two Japanese cards already in the collection without a
        // TCGdex picture: M1S-049 and M1S-069.
        assert_eq!(
            japanese_url("M1S", "049"),
            "https://limitlesstcg.nyc3.digitaloceanspaces.com/tpc/M1S/M1S_49_R_JP_LG.png"
        );
        assert_eq!(
            japanese_url("M1S", "069"),
            "https://limitlesstcg.nyc3.digitaloceanspaces.com/tpc/M1S/M1S_69_R_JP_LG.png"
        );
        assert!(japanese_url("SV3a", "71").ends_with("/tpc/SV3a/SV3a_71_R_JP_LG.png"));
    }

    #[test]
    fn urls_pad_numbers() {
        assert!(picture_url("MEP", "057", "EN").ends_with("/MEP/MEP_057_R_EN_LG.png"));
        assert!(picture_url("MEP", "57", "FR").ends_with("/MEP/MEP_057_R_FR_LG.png"));
        assert!(picture_url("ASR", "TG05", "EN").ends_with("/ASR/ASR_TG05_R_EN_LG.png"));
    }
}
